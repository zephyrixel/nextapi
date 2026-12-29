"""Fence an old holder across promotion or a one-replica PG network stall."""
import argparse
import asyncio
from contextlib import ExitStack, aclosing, contextmanager, suppress
import json
import os
import signal
from time import monotonic
from tempfile import TemporaryDirectory

import aiohttp
from aiohttp import web
import psycopg

from cluster import cluster
from lab import HOST, cold_copy, port, postgres, postgres_data, service
from streams import Model, expire_hold
from verify import chat, setup


@contextmanager
def pair():
    with postgres_data() as (root, bindir, env, uid), ExitStack() as primary, ExitStack() as standby:
        endpoint = port()
        follower = port()
        while endpoint == follower:
            follower = port()
        copy = cold_copy(root, "standby", uid)
        (copy / "standby.signal").touch()
        server = [bindir / "postgres", "-k", root, "-h", HOST, "-c", "max_connections=120",
                  "-c", "shared_buffers=64MB"]
        ready = b"ready to accept connections"
        leader = primary.enter_context(service([
            *server, "-D", "db", "-p", str(endpoint), "-c", "synchronous_standby_names=replica",
            "-c", "synchronous_commit=remote_apply"], root, ready, env=env, **uid))
        replica = standby.enter_context(service([
            *server, "-D", "standby", "-p", str(follower), "-c",
            f"primary_conninfo=host={HOST} port={endpoint} user=postgres application_name=replica"],
            root, b"started streaming WAL from primary", env=env, **uid))

        def promote():
            # Fast stop closes the pools' connections. No old primary is
            # allowed to restart. Move the promoted data to the original port.
            os.kill(leader, signal.SIGINT)
            primary.close()
            with psycopg.connect(host=HOST, port=follower, user="postgres", autocommit=True) as secondary:
                assert secondary.execute("select pg_is_in_recovery()").fetchone() == (True,)
                assert secondary.execute("select pg_promote(true, 15)").fetchone() == (True,)
            os.kill(replica, signal.SIGINT)
            standby.close()
            standby.enter_context(service([*server, "-D", "standby", "-p", str(endpoint)],
                                          root, ready, env=env, **uid))

        yield endpoint, promote


async def exercise(model, endpoint, partition):
    with ExitStack() as stack:
        second = None
        if partition:
            pg = stack.enter_context(postgres())
            second = port()
            # A private process group covers the listener and every
            # established stream. The database and both holders stay live.
            relay = stack.enter_context(service([
                "socat", "-d", "-d", f"TCP4-LISTEN:{second},bind={HOST},reuseaddr,fork",
                f"TCP4:{HOST}:{pg}"], stack.enter_context(TemporaryDirectory()),
                b"listening on", start_new_session=True))
        else:
            pg, promote = stack.enter_context(pair())
        nodes, users, db, _ = stack.enter_context(cluster(endpoint, database=pg, second_port=second))
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            admin, member, _, grant, _ = await setup(client, nodes, users)
            if not partition:
                assert db.execute("select state,sync_state from pg_stat_replication").fetchall() == [("streaming","sync")]
            db.execute("""create function reviewed() returns trigger language plpgsql as $$
                begin perform pg_notify('review_ready',new.call_id::text); return new; end $$;
                create trigger review_watch after insert on reviews for each row execute function reviewed()""")
            await admin.api("admin/limits",dict(scope_kind="invocation",scope_id=grant["identity"]["id"],
                period="5h",ceiling=dict(currency="USD",amount="40")),status=201)
            model.mode = "long"
            async with chat(client, member.origin, grant, True) as response:
                assert response.status == 200
                call = response.headers["x-call-id"]
                assert "答" in (await response.content.readline()).decode()
                db.execute("update slot set hold_until_confirmed=true where kind='account' and holder=%s",(call,))
                first = db.execute("select output_attempt,expires_at from calls where id=%s",(call,)).fetchone()
                assert first[0] is not None
                kill, target = (os.killpg, relay) if partition else (os.kill, nodes[1][1])
                start = monotonic()
                kill(target, signal.SIGSTOP)
                try:
                    if not partition:
                        promote()
                    elapsed = monotonic()-start
                    async with await psycopg.AsyncConnection.connect(host=HOST,port=pg,user="postgres",
                            autocommit=True) as observer, aclosing(observer.notifies()) as events:
                        await observer.execute("listen review_ready")
                        with psycopg.connect(host=HOST,port=pg,user="postgres",autocommit=True) as new:
                            assert new.execute("select pg_is_in_recovery()").fetchone() == (False,)
                            assert new.execute("select output_attempt,expires_at from calls where id=%s",(call,)).fetchone() == first
                            assert new.execute("select used,held from quota_windows where dimension='5h'").fetchall()==[(0,30)]
                            if partition:
                                async with client.get(member.origin+"/health/ready", timeout=5) as ready:
                                    assert ready.status == 503
                                async with client.get(admin.origin+"/health/ready", timeout=5) as healthy:
                                    assert healthy.status == 200
                            assert (await asyncio.wait_for(anext(events),40)).payload == call
                            review_delay = monotonic()-start
                            if partition:
                                async with client.get(member.origin+"/health/live",timeout=3) as live:
                                    assert live.status == 200
                                assert new.execute("select expires_at from calls").fetchone() == first[1:]
                                model.release.set()
                                await asyncio.wait_for(model.disconnected.wait(), 3)
                            assert new.execute("select kind from slot").fetchall()==[("account",)]
                            assert new.execute("select cause from attempts").fetchall()==[("lease_expired",)]
                finally:
                    kill(target, signal.SIGCONT)
                    model.release.set()
                tail = bytearray()
                with suppress(aiohttp.ClientPayloadError):
                    async for chunk in response.content.iter_any():
                        tail.extend(chunk)
                assert b"[DONE]" not in tail and model.attempts.total()==1
            with psycopg.connect(host=HOST,port=pg,user="postgres",autocommit=True) as new:
                assert new.execute("select state,ended,output_attempt from calls").fetchall()==[("review",False,first[0])]
                assert new.execute("select count(*) from settlements where business_kind='call'").fetchone()==(0,)
                await expire_hold(new, call)
                # Move the synthetic policy clock across one window while
                # the original liability is still unresolved.
                new.execute("""update hard_limits set anchor=anchor-interval '5 hours';
                    update quota_windows set starts_at=starts_at-interval '5 hours',
                    ends_at=ends_at-interval '5 hours',anchor=anchor-interval '5 hours' where dimension='5h'""")
                model.mode = "normal"
                # Expiry releases money but not the unconfirmed liability.
                async with chat(client, admin.origin, grant, True) as blocked:
                    assert blocked.status==422, blocked.status
                assert model.attempts.total()==1
                path = "admin/reviews/"+call+"/resolve"
                evidence = dict(decision="complete",units=18,input_units=10,evidence_ids=[call],reason="late meter")
                for _ in range(2):
                    await admin.api(path,evidence,operation=call)
                async with chat(client, member.origin if partition else admin.origin, grant, True) as other:
                    assert other.status==200 and (await other.read()).count(b"[DONE]")==1, other.status
                assert new.execute("""select w.used,w.held,e.call_id=%s from quota_windows w
                    join window_entries e on w.id=e.window_id where dimension='5h' order by starts_at""",
                    (call,)).fetchall()==[(18,0,True),(18,0,False)]
                assert new.execute("select booked,held from wallets where booked>0").fetchall()==[(64,0)]
                assert new.execute("select count(*) from settlements where business_kind='call'").fetchone()==(2,)
                assert new.execute("select count(*) from slot").fetchone()==(0,)
                assert model.attempts.total()==2
                fault = dict(stalled_replica_db=True,holder_live=True,readiness=[200,503],upstream_closed=True) if partition else dict(
                    replication="remote_apply", promotion_restart_s=round(elapsed,3))
                print(json.dumps(dict(**fault,
                    review_s=round(review_delay,3), exercise_s=round(monotonic()-start,3), calls=2, settlements=2, windows=[18,18],
                    booked=64, held=0, slots=0)))


async def run(partition):
    model, endpoint = Model(), port()
    app = web.Application()
    app.router.add_post("/v1/chat/completions",model.serve)
    runner = web.AppRunner(app, access_log=None)
    await runner.setup()
    await web.TCPSite(runner,HOST,endpoint).start()
    try:
        await exercise(model, endpoint, partition)
    finally:
        model.release.set()
        await runner.cleanup()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--partition",action="store_true",help="stall only the holder's PostgreSQL path using socat")
    asyncio.run(run(parser.parse_args().partition))
