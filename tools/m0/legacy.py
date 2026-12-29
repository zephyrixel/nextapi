"""Rehearse the legacy comparison on disposable loopback services, with synthetic data only."""
import argparse
import asyncio
from collections import Counter
from datetime import datetime, timezone
from itertools import product
import json
from math import ceil
from pathlib import Path
from decimal import Decimal
import resource
import secrets
from time import perf_counter as now

from aiohttp import web, ClientSession, ClientTimeout, TCPConnector, ClientError
import psycopg
from psycopg.types.json import Jsonb
import redis

from lab import postgres, replicas, HOST, port

HERE = Path(__file__).parent
CONFIG = json.loads((HERE / "budget.json").read_text())
CHAT = json.loads((HERE / "fixtures/chat.json").read_text())
USAGE = {"prompt_tokens": 100, "completion_tokens": 8, "total_tokens": 108}


def quantiles(values):
    values = sorted(values)
    return [round(values[ceil(len(values) * p / 100) - 1] * 1000, 3)
            for p in (50, 95, 99)] if values else None


def dataset(db, size, model_port):
    with db.transaction():
        db.execute("""insert into users (id,email,password_hash,balance,concurrency,rpm_limit)
                   select 100+i, i || '@example.invalid', '', 100, 1, 600
                   from generate_series(1,%s) i""", (size,))
        for pool, count in [("even", 2), ("hot", 1)]:
            groups = []
            for half in range(2):
                group, = db.execute("""insert into groups(name,platform,rpm_limit)
                    values(%s,'openai',100000) returning id""", (pool+str(half),)).fetchone()
                groups.append(group)
                db.execute("""insert into api_keys(user_id,group_id,name,key,quota)
                           select 100+i, %s, %s, gen_random_uuid()::text, 100
                           from generate_series(1,%s) i where mod(i,2)=%s""", (group, pool, size, half))
            for index in range(count):
                config = Jsonb({"base_url": f"http://{HOST}:{model_port}",
                                "api_key": secrets.token_urlsafe()})
                mode = Jsonb({"openai_responses_mode": "force_chat_completions",
                              "openai_responses_supported": False})
                account, = db.execute("""insert into accounts(name,platform,type,credentials,extra,concurrency)
                      values (%s,'openai','apikey',%s,%s,%s) returning id""",
                                     (f"{pool}{index}", config, mode, CONFIG["slots"] // count)).fetchone()
                for group in groups[index::count]:
                    db.execute("insert into account_groups(account_id,group_id) values (%s,%s)", (account, group))
    return {pool: db.execute("select id,key from api_keys where name=%s order by user_id",
                             (pool,)).fetchall() for pool in ("even", "hot")}


class Model:
    def __init__(self):
        self.times = {}

    async def chat(self, request):
        start = now()
        body = await request.json()
        tag = body["messages"][-1]["content"]
        response = {"id": tag, "model": CHAT["model"], "created": 1800000000}
        await asyncio.sleep(CONFIG["model_delay_ms"] / 1000)
        event = now() - start
        message = {"content": tag, "role": "assistant"}
        if not body.get("stream"):
            self.times[tag] = (event, event)
            return web.json_response(dict(response, object="chat.completion", usage=USAGE, choices=[
                dict(index=0, message=message, finish_reason="stop")]))
        stream = web.StreamResponse(headers={"Content-Type": "text/event-stream"})
        await stream.prepare(request)
        response["object"] = "chat.completion.chunk"
        await stream.write(b": heartbeat\n\n")
        for delta in [{"role": "assistant"}, {"content": tag}, {}]:
            if "content" in delta:
                self.times[tag] = (event, now() - start)
            data = dict(response, choices=[dict(index=0, delta=delta, finish_reason=None if delta else "stop")])
            if not delta:
                data["usage"] = USAGE
            await stream.write(f"data: {json.dumps(data)}\n\n".encode())
        await stream.write(b"data: [DONE]\n\n")
        return stream


async def sample(client, server, model, key, tag, stream, request_header):
    body = dict(CHAT, messages=[*CHAT["messages"], {"role": "user", "content": tag}], stream=stream)
    start = now()
    try:
        headers = {"x-api-key": key}
        if stream and request_header == "X-Call-Id":
            headers["x-nextapi-timing"] = "segments"
        async with client.post(f"http://{HOST}:{server}/v1/chat/completions",
                               headers=headers, json=body) as resp:
            if resp.status != 200:
                if resp.status == 503:
                    raw = await resp.read()
                    if b"API_KEY_AUTH_OVERLOADED" in raw:
                        return "503_auth"
                    if b"No available accounts" in raw:
                        return "503_pool"
                return str(resp.status)
            if stream:
                first = visible = None
                content = ""
                timing = None
                done = False
                async for line in resp.content:
                    if line.startswith(b": nextapi-timing "):
                        timing = {name: int(value) for name, value in (
                            item.split("=", 1) for item in line[17:].decode().split()
                        )}
                        continue
                    if not line.startswith(b"data:"):
                        continue
                    data = line[5:].strip()
                    if data == b"[DONE]":
                        done = True
                        break
                    choices = json.loads(data).get("choices")
                    if choices:
                        first = first or now() - start
                        content += choices[0]["delta"].get("content") or ""
                        if content and visible is None:
                            visible = now() - start
                if not done:
                    return "truncated"
            else:
                timing = None
                content = (await resp.json())["choices"][0]["message"]["content"]
                first = visible = now() - start
            if content != tag or tag not in model.times:
                return "mismatch"
            event, text = model.times.pop(tag)
            return "client:" + resp.headers[request_header], (first, visible, first - event, visible - text, timing)
    except TimeoutError:
        return "timeout"
    except (ClientError, OSError, KeyError, ValueError):
        return "invalid"


def resources(nodes, db, cache):
    rss = [int(Path(f"/proc/{pid}/status").read_text().split("VmRSS:")[1].split()[0]) for _, pid in nodes]
    wal, = db.execute("select pg_wal_lsn_diff(pg_current_wal_lsn(),'0/0')::bigint").fetchone()
    return dict(rss_kib=rss, wal=wal, redis_commands=cache.info("stats")["total_commands_processed"])


def reconcile(db, records):
    # Drain by shutting down both processes. Attribute late writes by logical request.
    logs = db.execute("""select request_id,api_key_id,account_id,actual_cost from usage_logs""").fetchall()
    seen = Counter(r for r, *_ in logs)
    by_id = {r: (k, account, cost) for r, k, account, cost in logs}
    expected = Decimal("0.000116")
    assert not db.execute("""select 1 from users u left join
        (select user_id,sum(actual_cost) cost from usage_logs group by user_id) l on u.id=l.user_id
        where u.id>100 and 100-u.balance<>coalesce(l.cost,0) limit 1""").fetchone(), "balance mismatch"
    assert not db.execute("""select 1 from api_keys k left join
        (select api_key_id,sum(actual_cost) cost from usage_logs group by api_key_id) l on k.id=l.api_key_id
        where k.quota_used<>coalesce(l.cost,0) limit 1""").fetchone(), "quota mismatch"
    for record in records:
        delivered = record.pop("requests")
        correct = Counter()
        for rid, identity in delivered:
            if seen[rid] == 1:
                k, account, cost = by_id.pop(rid)
                if k == identity and cost == expected:
                    correct[account] += 1
        record.update(distribution=correct, reconciled=correct.total(),
                      effective_rps=round(correct.total()/record["seconds"], 2))
    assert not by_id, f"{len(by_id)} unmatched settlements"


async def wave(client, model, endpoints, db, cache, keys, case, number, request_header="X-Client-Request-ID"):
    pool, stream, size = case
    # Distinct users even when running single-file requests.
    rows = keys[pool][:max(128, size)] if size == 1 else keys[pool][:size]
    stats = [resources(endpoints, db, cache)]
    start = now()
    tasks = [sample(client, endpoints[(i // 2 + number) % 2][0], model, key, f"m{number}-{i}", stream, request_header)
             for i, (_, key) in enumerate(rows)]
    results = [await task for task in tasks] if size == 1 else await asyncio.gather(*tasks)
    elapsed = now() - start
    stats.append(resources(endpoints, db, cache))
    await asyncio.sleep(CONFIG["drain_s"])
    stats.append(resources(endpoints, db, cache))
    ok = [r[1] for r in results if isinstance(r, tuple)]
    requests = [(result[0], row[0]) for row, result in zip(rows, results) if isinstance(result, tuple)]
    errors = Counter(r for r in results if isinstance(r, str))
    segments = [r[4] for r in ok if r[4] is not None]
    segment_quantiles = {}
    if stream and request_header == "X-Call-Id":
        assert len(segments) == len(ok)
        # Keep the historical A total and measure each inner interval on
        # the same request. The first interval includes local queuing/retries.
        timeline = ("authenticated", "planned", "admitted", "upstream_open", "upstream_frame",
                    "bind", "first_write", "upstream_end", "finish", "terminal_write")
        admission = ("requested", "connected", "begun", "validated", "locked", "counted",
                     "reserved", "staged", "committed", "admitted")
        for prefix, previous, names in (("", None, timeline), ("a_", "planned_us", admission)):
            for name in names:
                point = name + "_us"
                intervals = [row[point] - (row[previous] if previous else 0) for row in segments]
                assert all(t >= 0 for t in intervals)
                segment_quantiles[prefix + name + "_ms"] = quantiles([t / 1_000_000 for t in intervals])
                previous = point
    return dict(group=[pool, "sse" if stream else "chat", size], samples=len(rows), delivered=len(ok), errors=errors,
                requests=requests, seconds=round(elapsed, 6), resources=stats,
                segments=segment_quantiles,
                **{name: quantiles(column) for name, column in zip(
                    ("event", "visible", "extra_event", "extra_visible"), zip(*[r[:4] for r in ok]))})


async def run(out, smoke):
    sizes = [2] if smoke else CONFIG["concurrency"]
    model_port = port()
    model = Model()
    app = web.Application()
    app.router.add_post("/v1/chat/completions", model.chat)
    runner = web.AppRunner(app, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, model_port, backlog=4096).start()
    with postgres() as db_port, psycopg.connect(host=HOST, port=db_port, user="postgres", autocommit=True) as db:
        with replicas(db_port) as (nodes, redis_port):
            cache = redis.Redis(host=HOST, port=redis_port)
            records = []
            keys = dataset(db, max(sizes), model_port)
            def rtt(operation):
                samples = []
                for _ in range(100):
                    start = now()
                    operation()
                    samples.append(now() - start)
                return quantiles(samples)

            network = {"postgres": rtt(lambda: db.execute("select 1").fetchone()), "redis": rtt(cache.ping)}
            groups = list(product(keys, (False, True), sizes))
            async with ClientSession(connector=TCPConnector(limit=0, force_close=True),
                                     timeout=ClientTimeout(total=CONFIG["timeout_s"])) as client:
                if smoke:
                    invalid = json.loads((HERE / "fixtures/rejected.json").read_text())
                    async with client.post(f"http://{HOST}:{nodes[0][0]}/v1/chat/completions",
                                           headers={"x-api-key": keys["even"][0][1]}, json=invalid) as response:
                        assert response.status == 400, response.status
                        assert not model.times
                if not smoke:
                    # Warm both replica caches for every independent identity.
                    async def warm(server, key):
                        async with client.get(f"http://{HOST}:{server}/v1/models", headers={"x-api-key": key}) as resp:
                            resp.raise_for_status()
                            await resp.read()

                    for batch in keys.values():
                        for start in range(0, len(batch), 32):
                            await asyncio.gather(*(warm(server, k) for server, _ in nodes
                                                   for _, k in batch[start:start+32]))
                    for n, pool in enumerate(keys):
                        records.append(await wave(client, model, nodes, db, cache, keys, (pool, True, 256), -n-1))
                rounds = 1 if smoke else CONFIG["rounds"]
                for index in range(rounds):
                    for offset, case in enumerate(groups):
                        record = await wave(client, model, nodes, db, cache, keys, case, index*len(groups)+offset)
                        record.update(rtt=network, round=index+1, utc=datetime.now(timezone.utc).isoformat(timespec="seconds"))
                        records.append(record)
                    groups.reverse()
        reconcile(db, records)
        for record in records:
            if "round" in record:
                print(json.dumps(record, separators=(",", ":")), file=out)
                if smoke:
                    print(record["group"], record["errors"], record["reconciled"])
                assert record["delivered"] == record["reconciled"] > 0
    await runner.cleanup()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=argparse.FileType("x"))
    parser.add_argument("--smoke", action="store_true")
    args = parser.parse_args()
    soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    resource.setrlimit(resource.RLIMIT_NOFILE, (min(hard, max(soft, 16384)), hard))
    asyncio.run(run(args.out, args.smoke))
