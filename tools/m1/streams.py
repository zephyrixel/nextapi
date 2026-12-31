"""Force the boundary between definite rejection and ambiguous execution."""
import asyncio
from collections import Counter
from decimal import Decimal
import json
import os
import signal
from contextlib import aclosing, suppress
import psycopg

import aiohttp
import redis.asyncio as redis
from aiohttp import web
from cluster import cluster, base
from lab import HOST, port, postgres_data, service
from verify import chat, setup


class Model:
    def __init__(self):
        self.mode = "retry"
        self.attempts = Counter()
        self.release = asyncio.Event()
        self.disconnected = asyncio.Event()

    async def serve(self, request):
        account = request.headers["x-simulation-account"]
        self.attempts[account] += 1
        if self.mode == "retry" and account == self.first:
            return web.Response(status=429, headers={"x-execution": "rejected"})
        if self.mode == "unknown":
            request.transport.close()
            return web.Response()
        stream = web.StreamResponse(headers={"Content-Type": "text/event-stream"})
        await stream.prepare(request)
        reply = dict(id=account, model="local", object="chat.completion.chunk", created=0)
        reply["choices"] = [dict(index=0, delta=dict(content="答"), finish_reason=None)]
        await stream.write((": hello\n\ndata: "+json.dumps(reply, ensure_ascii=False)+"\n\n").encode())
        if self.mode in ("long", "hold"):
            truncated = self.mode == "hold"
            await self.release.wait()
            if request.transport is None or request.transport.is_closing():
                self.disconnected.set()
                return stream
            if truncated:
                return stream
        reply["choices"] = [dict(index=0, delta={}, finish_reason="stop")]
        reply["usage"] = dict(prompt_tokens=10, completion_tokens=8, total_tokens=18)
        await stream.write(f"data: {json.dumps(reply)}\n\ndata: [DONE]\n\n".encode())
        return stream


async def expire_hold(db, call):
    db.execute("""create function notice_event() returns trigger language plpgsql as $$
        begin perform pg_notify('notice_event',new.kind); return new; end $$;
        create trigger notice_change after insert on notices for each row execute function notice_event()""")
    async with await psycopg.AsyncConnection.connect(host=HOST, port=db.info.port,
            user="postgres", autocommit=True) as observer:
        await observer.execute("listen notice_event")
        db.execute("update holds set release_by=now() where id=%s",(call,))
        db.execute("notify nextapi_due,'0'")
        async with aclosing(observer.notifies()) as events:
            assert (await asyncio.wait_for(anext(events),5)).payload=="hold_expired"


async def expire_and_reset(client, db, member, identity, call):
    await expire_hold(db, call)
    assert Decimal((await member.api("wallet"))["held"]) == 0
    async with chat(client,member.origin,identity) as res:
        assert res.status == 422
    path="keys/"+identity["identity"]["id"]
    await member.api(path,dict(quota=dict(mode="clear")),method="PATCH",rev="1")
    await member.api(path,dict(quota=dict(mode="set",value=dict(currency="USD",amount="40"))),
                     method="PATCH",rev="2")
    await member.api(path,method="DELETE",rev="3",status=204)


async def review_access(db, admin, clerk, login, group, call, evidence):
    subject = await clerk.api("me")
    path = "admin/users/"+subject["id"]+"/permissions"
    rev = subject["authority_revision"]
    other, = db.execute("insert into groups(name) values('unrelated') returning id").fetchone()
    resolve = "admin/reviews/"+call+"/resolve"
    diagnostic = "admin/calls/"+call
    await admin.api(path, dict(actions=["read_reviews"]), method="PUT", rev=rev, status=400)
    for scope, write in [(str(other), True), (group, False), (group, True)]:
        actions = ["read_reviews","review"] if write else ["read_reviews"]
        change = dict(actions=actions, review_group_ids=[scope])
        rev = (await admin.api(path, change, method="PUT", rev=rev))["revision"]
        await clerk.api("admin/reviews", status=401)
        await clerk.login(login)
        assert (await clerk.api("me"))["review_group_ids"] == [scope]
        rows = (await clerk.api("admin/reviews"))["items"]
        if scope != group:
            assert not rows
            await clerk.api(diagnostic, status=404)
            await clerk.api(resolve, evidence, status=404)
        else:
            assert [r["call_id"] for r in rows] == [call]
            assert (await clerk.api(diagnostic))["review"] == rows[0]
            await clerk.api(resolve, evidence, status=200 if write else 403)
        assert db.execute("select resolved_at is not null from reviews where call_id=%s",
                          (call,)).fetchone() == (scope == group and write,)


async def lost_admission_reply(client, model, endpoint):
    # Only the transaction inserting an intent waits for a standby. Drop its
    # connection after the local commit and before PostgreSQL can answer.
    pg = port()
    with postgres_data() as (root, bindir, env, uid), service(
            [bindir / "postgres", "-D", "db", "-p", str(pg), "-h", HOST, "-k", root,
             "-c", "synchronous_commit=local", "-c", "synchronous_standby_names=absent"],
            root, b"ready to accept connections", env=env, **uid), cluster(endpoint, database=pg) as (nodes, users, db, _):
        _, member, _, grant, _ = await setup(client, nodes, users)
        db.execute("""CREATE FUNCTION wait_for_ack() RETURNS trigger LANGUAGE plpgsql AS $$
            BEGIN SET LOCAL synchronous_commit='on'; RETURN NEW; END $$;
            CREATE TRIGGER wait_for_ack AFTER INSERT ON attempts FOR EACH ROW EXECUTE FUNCTION wait_for_ack()""")
        before = model.attempts.total()
        pending = asyncio.ensure_future(chat(client, member.origin, grant))
        async with asyncio.timeout(8):
            while not db.execute("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE wait_event='SyncRep'").fetchone():
                await asyncio.sleep(0.02)
            async with await pending as response:
                assert response.status == 503, response.status
        assert db.execute("""SELECT c.state, a.acceptance, h.active FROM calls c JOIN holds h USING(id)
                             JOIN attempts a ON a.call_id=c.id""").fetchall() == [("running", "intent", True)]
        assert model.attempts.total() == before
        print("lost admission acknowledgement left one durable intent and no upstream request")


async def exercise(client, model, nodes, users, db, cache):
    admin, member, visitor, grant, accounts = await setup(client, nodes, users)
    model.first, second = [a["id"] for a in accounts]
    async with chat(client, member.origin, grant, True) as res:
        body = await res.text()
        assert res.status == 200 and body.count("答") == body.count("[DONE]") == 1
        call = res.headers["x-call-id"]
    assert model.attempts == {model.first: 1, second: 1}
    assert dict(db.execute("select scope_kind,sum(used) from rpm_buckets group by 1").fetchall()) == {
        "user": 1, "membership": 1, "account": 2}
    assert db.execute("select booked,held from wallets where booked>0").fetchone() == (82, 0)
    diag = await admin.api("admin/calls/"+call)
    assert [a["acceptance"] for a in diag["attempts"]] == ["rejected", "accepted"]

    model.mode = "unknown"
    limited = await member.api("keys",dict(label="late",group_ids=grant["identity"]["group_ids"],
        address_policy=[],quota=dict(amount="30",currency="USD")),status=201)
    for decision, amount in [("not_accepted", None), ("complete", 18)]:
        before = model.attempts.total()
        async with chat(client, member.origin, limited if amount else grant) as res:
            assert res.status == 502, res.status
            call = res.headers["x-call-id"]
        assert model.attempts.total() == before+1
        view = await member.api("calls/"+call)
        assert view["billing_status"] == "review" and view["amount"] is None
        assert Decimal((await member.api("wallet"))["held"]) == 30
        if amount:
            await expire_and_reset(client, db, member, limited, call)
        path = "admin/reviews/"+call+"/resolve"
        evidence = dict(decision=decision, units=amount, evidence_ids=[call], reason="simulator")
        await visitor.api(path, evidence, status=403)
        if amount:
            await review_access(db, admin, visitor, users[2], grant["identity"]["group_ids"][0], call, evidence)
        else:
            await admin.api(path, evidence)
        await admin.api(path, evidence, status=409)
        assert Decimal((await member.api("wallet"))["held"]) == 0
    assert db.execute("select booked from wallets where booked>0").fetchone() == (64,)
    assert db.execute("select used,held from quota_windows order by generation").fetchall()==[(18,0),(0,0)]
    notices = (await member.api("notices"))["items"]
    assert [n["kind"] for n in notices if n["call_id"]==call]==["settled","hold_expired","review"]
    assert not db.execute("select 1 from work where action_kind='review'").fetchone()

    # One slot across processes. Wait for the registration event, then
    # disconnect the holder. The other replica must consume its release.
    await admin.api("admin/accounts/"+second, dict(enabled=False), method="PATCH", rev="1")
    model.mode = "hold"
    stream = await chat(client, member.origin, grant, True)
    assert "答" in (await stream.content.readline()).decode()
    holder = stream.headers["x-call-id"]
    assert db.execute("""select c.state from calls c join attempts a on a.id=c.output_attempt
        where c.id=%s and c.generation=a.ordinal and a.call_id=c.id""",(holder,)).fetchone()==("running",)
    assert db.execute("select count(*) from slot").fetchone() == (2,)
    model.mode = "ok"
    async with redis.Redis(host=HOST, port=cache) as wait, wait.pubsub() as events:
        await wait.config_set("notify-keyspace-events", "Ez")
        await events.subscribe("__keyevent@0__:zadd")
        await events.get_message(timeout=2)
        pending = asyncio.ensure_future(chat(client, base(nodes[0]), grant, True))
        assert await events.get_message(timeout=5)
        assert db.execute("select count(*) from slot").fetchone() == (2,)
        stream.close()
    async with await asyncio.wait_for(pending, 5) as res:
        assert res.status == 200 and "[DONE]" in await res.text()
    model.release.set()
    record = await member.api("calls/"+holder)
    assert record["billing_status"] == "review" and record["amount"] is None
    assert not db.execute("select 1 from slot").fetchone()
    print("retry, review resolutions, cancellation and cross-replica wake passed")


async def takeover(client, model, nodes, users, db):
    admin, member, _, grant, accounts = await setup(client, nodes, users)
    db.execute("""create function relay_state() returns trigger language plpgsql as $$
        begin perform pg_notify('transition',new.state); return new; end $$;
        create trigger watch after update of state,expires_at on calls
        for each row execute function relay_state()""")
    async with await psycopg.AsyncConnection.connect(host=HOST, port=db.info.port, user="postgres",
                                                     autocommit=True) as observer:
        await observer.execute("listen transition")
        async with aclosing(observer.notifies()) as events:
            async def expect(state, budget):
                event = await asyncio.wait_for(anext(events), budget)
                assert event.payload == state, event.payload

            model.mode = "hold"
            model.release.clear()
            holder = await chat(client, member.origin, grant, True)
            assert holder.status == 200
            call = holder.headers["x-call-id"]
            model.first = accounts[1]["id"]
            model.mode = "retry"
            pending = asyncio.ensure_future(chat(client, admin.origin, grant, True))
            await expect("waiting", 5)
            assert db.execute("select count(*) from slot where kind='account'").fetchone() == (1,)
            pending.cancel()
            with suppress(asyncio.CancelledError):
                await pending
            await expect("released", 5)
            assert db.execute("select held from wallets where booked>0").fetchone() == (30,)

            db.execute("update slot set hold_until_confirmed=true where kind='account'")
            await expect("running", 15)
            await expect("running", 15)
            before = model.attempts.total()
            os.kill(nodes[1][1], signal.SIGKILL)  # Only this fixture's holder process.
            await expect("review", 38)
            holder.close()
            model.release.set()
            assert model.attempts.total() == before
            assert db.execute("select kind from slot").fetchall() == [("account",)]
            await admin.api("admin/reviews/"+call+"/resolve",
                            dict(decision="complete", units=18, reason="simulator", evidence_ids=[call]))
            await expect("settled", 5)
            assert db.execute("select booked,held from wallets where booked>0").fetchone() == (82, 0)
            assert not db.execute("select 1 from slot").fetchone()
        print("retry wait cancellation, two renewals, holder exit and strict isolation passed")


async def run():
    model = Model()
    endpoint = port()
    app = web.Application()
    app.router.add_post("/v1/chat/completions", model.serve)
    runner = web.AppRunner(app, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, endpoint).start()
    try:
        with cluster(endpoint) as (nodes, users, db, cache):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                await exercise(client, model, nodes, users, db, cache)
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            await lost_admission_reply(client, model, endpoint)
        with cluster(endpoint) as (nodes, users, db, _):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                await takeover(client, model, nodes, users, db)
    finally:
        model.release.set()
        await runner.cleanup()


if __name__ == "__main__":
    asyncio.run(run())
