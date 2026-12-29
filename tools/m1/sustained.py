"""Continuous loopback resource trace. Report only fully reconciled intervals."""
import asyncio
from datetime import datetime, timezone
import json
from time import monotonic

import aiohttp
from aiohttp import web
import redis

from bench import CONFIG, dataset, install_limits, reconcile
from cluster import cluster
from lab import HOST, ROOT, port
from legacy import Model, quantiles, resources, sample


def snapshot(nodes, db, cache):
    stats = resources(nodes, db, cache)
    stats["redis_bytes"] = cache.info("memory")["used_memory"]
    stats["multixact"] = {name: [hits, reads, writes] for name, hits, reads, writes in db.execute(
        "select name,blks_hit,blks_read,blks_written from pg_stat_slru where name like 'MultiXact%'")}
    stats["dead_estimate"], stats["autovacuums"] = db.execute(
        "select sum(n_dead_tup)::bigint,sum(autovacuum_count)::bigint from pg_stat_user_tables").fetchone()
    stats["unresolved"], stats["oldest_ms"] = db.execute("""select count(*),
        (extract(epoch from clock_timestamp()-min(created_at))*1000)::bigint
        from calls where state in ('running','waiting','review')""").fetchone()
    stats["utc"] = datetime.now(timezone.utc).isoformat(timespec="milliseconds")
    return stats


async def trace(client, model, nodes, db, cache):
    # Eight independent callers per wave. Rotate all 64 owners across both
    # methods and replicas. Include the same nine hard limits on every call.
    grants = dataset(db, 64, subscriptions=True)["hot"]
    install_limits(db)
    records = []
    initial = snapshot(nodes, db, cache)
    wave = 0
    begin = monotonic()
    for interval in range(24):
        requests, first, visible = [], [], []
        start = monotonic()
        while monotonic() < begin + 30*(interval+1):
            offset = wave % 8 * 8
            batch = grants[offset:offset+8]
            stream = (wave // 8) % 2 == 1
            results = await asyncio.gather(*(sample(client, nodes[(i+wave//16) % 2][0], model,
                material, f"r{wave}-{i}", stream, "X-Call-Id") for i, (_, material) in enumerate(batch)))
            for (grant, _), result in zip(batch, results):
                if isinstance(result, str):
                    raise ValueError(f"undelivered at wave {wave}: {result}")
                call, timing = result
                requests.append((call, grant))
                first.append(timing[2])
                visible.append(timing[3])
            wave += 1
        records.append(dict(phase="warm" if interval < 4 else "measure", requests=requests,
                            seconds=round(monotonic()-start, 3), extra_event_ms=quantiles(first),
                            extra_text_ms=quantiles(visible), resources=snapshot(nodes, db, cache)))
    reconcile(db, records)
    # In addition to the standard invocation, wallet/subscription and RPM
    # checks, match each hard charge to its own policy, subject and window.
    assert not db.execute("""select c.id from calls c
        join attempts a on a.id=c.output_attempt join channels ch on ch.group_id=c.group_id
        join platforms p on p.name=ch.platform
        left join window_entries e on e.call_id=c.id
        left join quota_windows w on w.id=e.window_id and e.charge=c.amount
        left join hard_limits l on (l.id,l.scope_kind,l.scope_id,l.dimension)=
            (w.generation,w.scope_kind,w.scope_id,w.dimension)
            and l.scope_id=case l.scope_kind when 'invocation' then c.grant_id
                when 'account' then a.account_id else p.id end
        group by c.id having count(distinct l.id)<>9""").fetchone()
    assert not model.times
    print(json.dumps(dict(phase="start", resources=initial)))
    for record in records:
        print(json.dumps(record))


async def run():
    endpoint, model = port(), Model()
    app = web.Application()
    app.router.add_post("/v1/chat/completions", model.chat)
    runner = web.AppRunner(app, access_log=None)
    await runner.setup()
    try:
        await web.TCPSite(runner, HOST, endpoint).start()
        with cluster(endpoint, ROOT/"target/release/nextapi") as (nodes, _, db, wait), \
                redis.Redis(host=HOST, port=wait) as cache:
            async with aiohttp.ClientSession(timeout=aiohttp.ClientTimeout(total=CONFIG["timeout_s"])) as client:
                await trace(client, model, nodes, db, cache)
    finally:
        await runner.cleanup()


if __name__ == "__main__":
    asyncio.run(run())
