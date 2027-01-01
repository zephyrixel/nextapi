"""Reproduce pool starvation with one controlled lock stall. No live switches."""
import asyncio
from collections import Counter
from datetime import datetime, timezone
import json
import resource

import aiohttp
from aiohttp import web
import redis

from bench import CONFIG, dataset, legacy, reconcile
from cluster import cluster
from compare import build, OUT
from lab import HOST, port


def unrestricted(directory):
    path = directory/"crates/runtime/src/invoke/wait.rs"
    text = path.read_text()
    admission_limit = ".or_insert_with(|| Arc::new(Semaphore::new(2)))"
    if text.count(admission_limit) != 1:
        raise ValueError(f"{path}: expected one account admission limit")
    path.write_text(text.replace(admission_limit, admission_limit.replace("(2)", "(2048)")))


async def trial(name, model_port, model, client):
    timeouts = Counter()

    def count(line):
        if line.strip() == b"database pool timeout":
            timeouts["pool"] += 1

    with cluster(model_port, OUT/name, on_line=count) as (nodes, _, db, cache):
        size = max(CONFIG["concurrency"])
        keys = dataset(db, size + 1)
        cache = redis.Redis(host=HOST, port=cache)
        records = []
        # Freeze one account for longer than the 8s ordinary acquisition budget.
        # Snapshot the blocking chain once, before release. Probe unrelated traffic.
        with db.transaction():
            db.execute("""select 1 from capacity c join accounts a on a.id=c.resource_id
                          where c.kind='account' and a.name='hot0' for no key update of c""")
            blocked = asyncio.create_task(legacy.wave(client, model, nodes, db, cache, keys,
                                                       ("hot", False, size), 0, "X-Call-Id"))
            await asyncio.sleep(4)
            waits, = db.execute("""select count(*) from pg_stat_activity
                                where wait_event_type='Lock' and query like '%FROM capacity%'""").fetchone()
            probe = asyncio.create_task(legacy.sample(client, nodes[0][0], model, keys["even"][-1][1],
                                                       "probe", False, "X-Call-Id"))
            await asyncio.sleep(6)
            isolated = probe.done()
        result = await probe
        if isinstance(result, tuple):
            records.append(dict(requests=[(result[0], keys["even"][-1][0])], seconds=result[1][1]))
        else:
            assert name == "unbounded" and result == "503", result
            isolated = False
        row = await blocked
        records.append(row)
        reconcile(db, records)
        row.update(variant=name, waiting_backends=waits, independent_completed=isolated,
                   independent_status=200 if isinstance(result, tuple) else int(result), pool_timeouts=timeouts["pool"], utc=datetime.now(timezone.utc).isoformat(timespec="seconds"))
        print(name, waits, isolated, row["errors"], timeouts["pool"], flush=True)
        if name == "unbounded":
            assert row["errors"] == {"503": timeouts["pool"] - int(result == "503")} and timeouts["pool"] > 0
            # The snapshot need not coincide with the peak pool occupancy.
            assert waits > 4 and not isolated
        else:
            assert 0 < waits <= 4 and isolated and not timeouts
            assert row["reconciled"] == size and not row["errors"]
        return row


async def run():
    model_port, model = port(), legacy.Model()
    app = web.Application()
    app.router.add_post("/v1/chat/completions", model.chat)
    runner = web.AppRunner(app, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, model_port, backlog=4096).start()
    async with aiohttp.ClientSession(connector=aiohttp.TCPConnector(limit=0, force_close=True),
                                      timeout=aiohttp.ClientTimeout(total=CONFIG["timeout_s"])) as client:
        with (OUT/"pressure.jsonl").open("w") as file:
            for name in ("unbounded", "ordered"):
                row = await trial(name, model_port, model, client)
                print(json.dumps(row, separators=(",", ":")), file=file, flush=True)
                print(name, row["errors"], row["waiting_backends"], row["reconciled"], flush=True)
    await runner.cleanup()


if __name__ == "__main__":
    _, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    resource.setrlimit(resource.RLIMIT_NOFILE, (min(hard, 65536), hard))
    OUT.mkdir(parents=True, exist_ok=True)
    build("unbounded", unrestricted)
    build("ordered")
    asyncio.run(run())
