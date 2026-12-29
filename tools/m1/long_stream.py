"""One event-driven SSE lease trace on two disposable replicas, Linux only."""
import asyncio
from contextlib import aclosing
from datetime import datetime, timezone
import json
from pathlib import Path
from time import monotonic

import aiohttp
from aiohttp import web
import psycopg

from cluster import base, cluster
from lab import HOST, port
from streams import Model
from verify import chat, setup


async def trace(model, client, nodes, db, users):
    _, member, _, grant, _ = await setup(client, nodes, users)
    db.execute("""create function lease_changed() returns trigger language plpgsql as $$
        begin perform pg_notify('renewed',new.id::text); return new; end $$;
        create trigger report_lease after update of expires_at on calls
        for each row when (new.expires_at > old.expires_at) execute function lease_changed()""")
    start = monotonic()
    wal, = db.execute("select pg_current_wal_insert_lsn()").fetchone()

    def sample(phase):
        state, generation, expires, ttl, seconds, slots, held, booked, capacity, written = db.execute("""
            select c.state,c.generation,c.expires_at,extract(epoch from c.expires_at-clock_timestamp()),
                extract(epoch from clock_timestamp()-c.created_at),
                (select count(*) from slot where holder=c.id and generation=c.generation
                  and expires_at=c.expires_at),w.held,w.booked,
                (select sum(ceiling) from capacity where kind='account'),
                pg_wal_lsn_diff(pg_current_wal_insert_lsn(),%s)
            from calls c join wallets w on w.owner_id=c.user_id where c.id=%s""",(wal,call)).fetchone()
        rss = [int(next(line for line in Path(f"/proc/{pid}/status").read_text().splitlines()
                        if line.startswith("VmRSS:")).split()[1]) for _, pid in nodes]
        if state == "running":
            assert slots == 2 and ttl > 0 and held == 30 and booked == 100 and generation == 1
        else:
            assert state == "settled" and slots == held == 0
        print(json.dumps(dict(utc=datetime.now(timezone.utc).isoformat(timespec="milliseconds"),
              elapsed_s=round(monotonic()-start,3), phase=phase, age_s=round(float(seconds),3),
              remaining_s=round(float(ttl),3) if state=="running" else None,
              state=state, generation=generation, matching_slots=slots, account_capacity=int(capacity),
              held=int(held), booked=int(booked), rss_kib=rss, wal_bytes=int(written))), flush=True)
        return expires

    async with await psycopg.AsyncConnection.connect(host=HOST, port=db.info.port, user="postgres",
                                                     autocommit=True) as observer:
        await observer.execute("listen renewed")
        model.mode = "long"
        async with aclosing(observer.notifies()) as events, chat(client,member.origin,grant,True) as res:
            assert res.status == 200
            call = res.headers["x-call-id"]
            assert "答" in (await res.content.readline()).decode()
            initial = previous = sample("bound")
            db.execute("update capacity set ceiling=0 where kind='account'")
            # Neither an existing stream nor a new one may be silently reassigned.
            async with chat(client,base(nodes[0]),grant) as blocked:
                assert blocked.status == 422, blocked.status
                await blocked.read()
            assert model.attempts.total() == 1
            for n in range(1,5):
                assert (await asyncio.wait_for(anext(events),15)).payload == call
                current = sample(f"renew-{n}")
                assert current > previous
                previous = current
            assert db.execute("select clock_timestamp() > %s",(initial,)).fetchone() == (True,)
            model.release.set()
            assert (await res.read()).count(b"[DONE]")==1
            sample("settled")
    db.execute("update capacity set ceiling=1 where kind='account'")
    model.mode = "normal"
    async with chat(client,base(nodes[0]),grant,True) as res:
        assert res.status==200 and (await res.read()).count(b"[DONE]")==1
    assert model.attempts.total() == 2
    assert db.execute("select booked,held from wallets where booked>0").fetchone()==(64,0)
    assert not db.execute("select from slot").fetchone()
    assert db.execute("""select count(*),sum(amount) from calls c join attempts a on a.id=c.output_attempt
        where c.state='settled' and a.acceptance='accepted'""").fetchone()==(2,36)
    assert db.execute("select count(*) from settlements where business_kind='call'").fetchone()==(2,)
    sample("readmitted")


async def run():
    model, endpoint = Model(), port()
    app = web.Application()
    app.router.add_post("/v1/chat/completions", model.serve)
    runner = web.AppRunner(app, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, endpoint).start()
    try:
        with cluster(endpoint) as (nodes, users, db, _):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                try:
                    await trace(model,client,nodes,db,users)
                finally:
                    model.release.set()
    finally:
        await runner.cleanup()


if __name__ == "__main__":
    asyncio.run(run())
