"""Paired short runs. Keep the M0 client, simulator, limits and timing definitions."""
import argparse
import asyncio
from collections import Counter
from contextlib import ExitStack, contextmanager
from datetime import datetime, timezone
from decimal import Decimal
from itertools import product
import json
from pathlib import Path
import resource
import tempfile
from time import perf_counter as now

import aiohttp
from aiohttp import web
import psycopg
import redis

import legacy
from lab import HOST, ROOT, port, postgres, replicas
from cluster import cluster

CONFIG = legacy.CONFIG


def dataset(db, size, *, subscriptions=False):
    keys = {}
    with db.transaction():
        db.execute("select setval('entity_id',100)")
        db.execute("""insert into users(id,name,verifier)
                    select nextval('entity_id'),i::text,gen_random_uuid()::text from generate_series(1,%s) i""", (size,))
        db.execute("insert into wallets(owner_id,booked) select id,100 from users where id>100")
        db.execute("insert into capacity select 'user',id,1,600 from users where id>100")
        for pool, count in [("even", 2), ("hot", 1)]:
            groups = []
            for half in range(2):
                group, = db.execute("insert into groups(name) values(%s) returning id", (pool+str(half),)).fetchone()
                groups.append(group)
                db.execute("insert into channels values(%s,'simulated')", (group,))
                db.execute("insert into routes(group_id,model) values(%s,%s)", (group, legacy.CHAT["model"]))
                db.execute("""insert into prices values(nextval('entity_id'),%s,%s,0.000001,
                              now()-interval '1 day',now()+interval '1 day')""", (group, legacy.CHAT["model"]))
                db.execute("""insert into memberships(user_id,group_id,rpm)
                            select id,%s,100000 from users where id>100 and mod(id,2)=%s""", (group, half))
            rows = db.execute("""select nextval('entity_id'),gen_random_uuid()::text,user_id,group_id
                               from memberships where group_id=any(%s) order by user_id""", (groups,)).fetchall()
            keys[pool] = [(i, material) for i, material, *_ in rows]
            with db.cursor() as cur:
                cur.executemany("""insert into grants(id,digest,user_id,group_id,label)
                    values(%s,sha256(convert_to(%s,'UTF8')),%s,%s,'chat')""", rows)
            db.execute("""with limits as (insert into quota_windows(scope_kind,scope_id,generation,starts_at,ceiling)
                select 'invocation',id,1,now(),100 from grants where group_id=any(%s) returning id,scope_id)
                update grants set window_id=limits.id from limits where grants.id=limits.scope_id""", (groups,))
            if subscriptions:
                # Both funding paths in each pool. Every call still uses a
                # separate invocation window and three real RPM counters.
                db.execute("""with roots as (
                    insert into subscriptions(id,user_id,group_id,timezone,anchor,valid_until)
                    select nextval('entity_id'),user_id,group_id,'UTC',now(),now()+interval '1 day'
                    from memberships where group_id=any(%s) and mod(user_id,4)<2 returning id
                ) insert into quota_windows(scope_kind,scope_id,dimension,generation,starts_at,ends_at,ceiling)
                    select 'subscription',id,dimension,1,now(),now()+interval '1 day',100
                    from roots cross join unnest(array['daily','weekly','monthly']) dimension""", (groups,))
            for n in range(count):
                account, = db.execute("""insert into accounts values(nextval('entity_id'),%s,true,0.5)
                                       returning id""", (pool+str(n),)).fetchone()
                db.execute("insert into capacity values('account',%s,%s,100000)", (account, CONFIG["slots"]//count))
                for group in groups[n::count]:
                    db.execute("insert into account_groups values(%s,%s)", (account, group))
    return keys


def install_limits(db):
    db.execute("""insert into hard_limits
        select nextval('entity_id'),scope,id,period,100 from (
            select 'invocation' scope,id from grants union all
            select 'account',id from accounts union all
            select 'platform',id from platforms
        ) subjects cross join unnest(array['5h','day','week']) period""")


def reconcile(db, records):
    rows = db.execute("""select c.id,c.grant_id,a.account_id,c.amount,a.cost,c.units,e.change,q.subscription_id from calls c join quotes q on q.id=c.id
        join attempts a on a.call_id=c.id join settlements s on s.business_id=c.id and s.business_kind='call'
        left join entries e on e.settlement_id=s.id where c.state='settled' and s.amount=-c.amount
        and ((q.subscription_id is null and e.owner_id=c.user_id and s.fee_kind='usage')
          or (q.subscription_id is not null and e.owner_id is null and s.fee_kind='subscription')) and a.acceptance='accepted'""").fetchall()
    by_call = {str(k): v for k, *v in rows}
    assert len(rows) == len(by_call) == db.execute("select count(*) from calls").fetchone()[0]
    assert not db.execute("select 1 from slot union all select 1 from holds where active limit 1").fetchone()
    assert not db.execute("""select 1 from wallets w left join
        (select owner_id,sum(change) delta from entries group by owner_id) e using(owner_id)
        where w.owner_id>100 and (held<>0 or booked<>100+coalesce(e.delta,0)) limit 1""").fetchone()
    assert not db.execute("""select 1 from quota_windows w left join
        (select window_id,sum(charge) charged from window_entries group by window_id) e on e.window_id=w.id
        where w.held<>0 or w.used<>coalesce(charged,0) limit 1""").fetchone()
    # A clean ledger requires visiting every call. LIMIT 1 encouraged a
    # per-call scan of the window-first index on large settled samples.
    assert not db.execute("""select c.id from calls c join quotes q on c.id=q.id
        left join window_entries e on e.call_id=c.id and c.amount=e.charge
        left join quota_windows w on w.id=e.window_id and
            ((w.scope_kind='invocation' and w.scope_id=c.grant_id and w.dimension='charge')
            or (w.scope_kind='subscription' and w.scope_id=q.subscription_id))
        group by c.id,q.subscription_id having count(w.id)<>case when q.subscription_id is null then 1 else 4 end""").fetchone()
    assert dict(db.execute("select scope_kind,sum(used) from rpm_buckets group by scope_kind").fetchall()) == {
        kind: len(rows) for kind in ("user", "account", "membership")}
    for row in records:
        correct = Counter()
        for call, grant in row.pop("requests"):
            actual, account, amount, cost, units, change, subscription = by_call.pop(call.removeprefix("client:"))
            assert (grant, units, Decimal("0.000108"), amount/2, None if subscription else -amount) == (actual, 108, amount, cost, change)
            correct[account] += 1
        row.update(distribution=correct, reconciled=correct.total(), effective_rps=round(correct.total()/row["seconds"], 2))
    assert not by_call


@contextmanager
def baseline(model_port, size):
    with postgres() as pg, psycopg.connect(host=HOST, port=pg, user="postgres", autocommit=True) as db:
        with replicas(pg) as (nodes, cache):
            keys = legacy.dataset(db, size, model_port)
            records = []
            yield (nodes, db, redis.Redis(host=HOST, port=cache), keys, records)
        legacy.reconcile(db, records)


def network(db, cache):
    def rtt(operation):
        samples = []
        for _ in range(100):
            start = now()
            operation()
            samples.append(now()-start)
        return legacy.quantiles(samples)
    return dict(postgres=rtt(lambda: db.execute("select 1").fetchone()), redis=rtt(cache.ping))


async def run(directory, variants=None, *, serial=False):
    size = max(CONFIG["concurrency"])
    model_port, model = port(), legacy.Model()
    app = web.Application()
    app.router.add_post("/v1/chat/completions", model.chat)
    runner = web.AppRunner(app, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, model_port, backlog=4096).start()
    binaries = variants or {"nextapi": ROOT/"target/release/nextapi"}
    # Journal only aggregate timings. A killed run has diagnostic value,
    # but cannot produce a verdict before both ledgers have been checked.
    with ExitStack() as stack:
        journal = stack.enter_context((directory/"unverified.jsonl").open("w"))
        trials = {}
        for name, binary in binaries.items():
            nodes, _, db, cache = stack.enter_context(cluster(model_port, binary))
            keys = dataset(db, size, subscriptions=True)
            if name == "physical":
                db.execute(Path(__file__).with_name("slots.sql").read_text())
            trials[name] = nodes, db, redis.Redis(host=HOST, port=cache), keys, []
        old = stack.enter_context(baseline(model_port, size))
        trials["legacy"] = old
        networks = {name: network(db, cache) for name, (_, db, cache, _, _) in trials.items()}
        async with aiohttp.ClientSession(connector=aiohttp.TCPConnector(limit=0, force_close=True),
                                          timeout=aiohttp.ClientTimeout(total=CONFIG["timeout_s"])) as client:
            async def warm(server, key):
                async with client.get(f"http://{HOST}:{server}/v1/models", headers={"x-api-key": key}) as res:
                    res.raise_for_status()
                    await res.read()
            for batch in old[3].values():
                for start in range(0, len(batch), 32):
                    await asyncio.gather(*(warm(server, k) for server, _ in old[0] for _, k in batch[start:start+32]))
            # Serial diagnostics retain the 2000-identity data set, cache
            # priming and warm waves. Only the measured case list changes.
            cases = list(product(keys, (False, True), [1] if serial else CONFIG["concurrency"]))
            names = list(trials)
            for index in range(-1, CONFIG["rounds"]):
                for offset, case in enumerate(cases if index>=0 else [(pool, True, 256) for pool in keys]):
                    rotate = (index + offset) % len(names)
                    for name in names[rotate:] + names[:rotate]:
                        servers, store, wait, keys, records = trials[name]
                        header = "X-Client-Request-ID" if name == "legacy" else "X-Call-Id"
                        row = await legacy.wave(client, model, servers, store, wait, keys, case,
                                                index*len(cases)+offset, header)
                        row.update(round=index+1, rtt=networks[name], utc=datetime.now(timezone.utc).isoformat(timespec="seconds"))
                        records.append(row)
                        summary = {k: v for k, v in row.items() if k != "requests"}
                        print(json.dumps(dict(variant=name, **summary), separators=(",", ":")), file=journal, flush=True)
                        print(name, row["round"], row["group"], row["delivered"], row["errors"], flush=True)
                if index>=0:
                    cases.reverse()
        for name in binaries:
            _, db, _, _, records = trials[name]
            reconcile(db, records)
            if name == "physical":
                assert not db.execute("select 1 from physical_slot where holder is not null").fetchone()
    for name, (_, _, _, _, records) in trials.items():
        with (directory/f"{name}.jsonl").open("w") as file:
            for row in records:
                if row["round"]:
                    assert row["delivered"] == row["reconciled"] > 0
                    print(json.dumps(row, separators=(",", ":")), file=file)
    (directory/"unverified.jsonl").unlink()
    await runner.cleanup()


if __name__ == "__main__":
    _, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    resource.setrlimit(resource.RLIMIT_NOFILE, (min(hard, 65536), hard))
    output = ROOT/"target/m1"
    output.mkdir(parents=True, exist_ok=True)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial", action="store_true", help="diagnose the four concurrency-one groups")
    options = parser.parse_args()
    if options.serial:
        output = Path(tempfile.mkdtemp(prefix="serial-", dir=output))
        print("Results", output.relative_to(ROOT), flush=True)
    asyncio.run(run(output, serial=options.serial))
