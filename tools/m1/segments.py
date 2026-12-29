"""A paused local model may only continue after a confirmed cumulative hold."""
import asyncio
from contextlib import aclosing
import json
import os
import signal

import aiohttp
from aiohttp import web
import psycopg

from cluster import cluster
from lab import HOST, port
from streams import expire_hold
from verify import chat, setup


async def lost_pull(client, db, admin, member, grant, pulls, *, crashed=False):
    # Lose the last pull. A different replica must still see both
    # checkpoints after recovery releases the monetary hold.
    async with chat(client, member.origin, grant, True, tier="default" if crashed else None) as res:
        call = res.headers["x-call-id"]
        try:
            await res.read()
        except aiohttp.ClientPayloadError:
            pass
        else:
            raise AssertionError("a failed pull produced a complete response")
    assert pulls == [(int(call), 34), (int(call), 40)]
    pulls.clear()
    assert db.execute("select booked,held from wallets where booked>0").fetchone() == (100,40)
    assert db.execute("select evidence_no,units,input_units from observations order by evidence_no").fetchall() == [(34,14,10),(40,32,10)]
    if crashed:
        # The dead holder cannot finish the call. Leave the real lease clock
        # running and observe the other process's recovery commit.
        async with await psycopg.AsyncConnection.connect(host=HOST, port=db.info.port,
                user="postgres", autocommit=True) as observer:
            await observer.execute("listen review_ready")
            if db.execute("select from reviews where call_id=%s", (call,)).fetchone() is None:
                async with aclosing(observer.notifies()) as events:
                    assert (await asyncio.wait_for(anext(events), 38)).payload == call
        assert db.execute("select cause from attempts where call_id=%s", (call,)).fetchall() == [("lease_expired",)]
        assert db.execute("select kind from slot").fetchall() == [("account",)]
    await expire_hold(db, call)
    review, = (await admin.api("admin/reviews"))["items"]
    assert review.get("confirmed_tier") == ("flex" if crashed else None)
    assert review.get("confirmed_cached_input") == (4 if crashed else None)
    assert review["requires_input"] == crashed and review["confirmed_input"] == 10
    assert review["confirmed_units"] == 32 and review["call_id"] == call
    assert (await admin.api("admin/calls/"+call))["review"] == review
    resolve = "admin/reviews/"+call+"/resolve"
    evidence = dict(decision="complete", units=35, evidence_ids=[call], reason="late meter")
    await admin.api(resolve, dict(evidence, decision="not_accepted", units=None), status=409)
    await admin.api(resolve, dict(evidence, units=31), status=409)
    await admin.api(resolve, dict(evidence, input_units=9), status=409)
    await admin.api(resolve, dict(evidence, cached_input_tokens=8), status=400)
    await admin.api(resolve, dict(evidence, service_tier="priority" if crashed else "flex"), status=400)
    assert db.execute("select booked,held from wallets where booked>0").fetchone() == (100,0)
    for _ in range(2):
        await admin.api(resolve, evidence, operation=call)
    billed = 14.5 if crashed else 35
    assert db.execute("select booked,held from wallets where booked>0").fetchone() == (100-billed,0)
    assert db.execute("select amount,cost from calls join attempts on calls.id=call_id").fetchone() == (billed,billed/2)
    assert (await admin.api("admin/calls/"+call))["call"]["units"] == [
        dict(dimension="input_tokens",unit="token",value="10"),
        dict(dimension="output_tokens",unit="token",value="25")]
    assert db.execute("select count(*) from settlements where business_kind='call'").fetchone() == (1,)
    assert not db.execute("select 1 from slot").fetchone()
    assert not (await admin.api("admin/reviews"))["items"]
    return call


async def run():
    pulls = []
    mode = "lost"

    async def segment(request):
        call = int(request.headers["x-simulation-call"])
        account = int(request.headers["x-simulation-account"])
        bound = int(request.headers.get("x-simulation-bound", 30))
        if mode == "missing":
            return web.Response(content_type="text/event-stream", text="data: [DONE]\n\n")
        if request.path.endswith("/continue"):
            pulls.append((call, bound))
            assert db.execute("""select h.extended_to,a.account_id from holds h join attempts a
                on a.call_id=h.id where h.id=%s and h.active""", (call,)).fetchone() == (bound, account)
            if mode == "exit" and bound == 40:
                # Only the process serving this fixture, after the last
                # confirmed hold and before any response for the next pull.
                db.execute("update slot set hold_until_confirmed=true where kind='account' and holder=%s", (call,))
                os.kill(nodes[1][1], signal.SIGKILL)
            if mode == "lost" and bound == 40:
                return web.Response(status=503)
        elif mode == "rollover":
            # The source is still running in its original five-hour window.
            db.execute("""update hard_limits set anchor=anchor-interval '5 hours';
                update quota_windows set starts_at=starts_at-interval '5 hours',
                    ends_at=ends_at-interval '5 hours',anchor=anchor-interval '5 hours'""")
        elif mode == "late_limit":
            await admin.api("admin/limits", dict(scope_kind="account", scope_id=str(account),
                period="day", ceiling=dict(currency="USD", amount="31")), status=201)
        used, following = {30: (14, 34), 34: (32, 40), 40: (35, None)}[bound]
        headers = {"x-simulation-next-bound": str(following)} if following else {}
        reply = dict(id=str(call), model="local", object="chat.completion.chunk", created=0)
        if mode == "exit":
            reply["service_tier"] = "flex"
        elif mode == "complete":
            reply["service_tier"] = "priority"
        start = dict(reply, choices=[dict(index=0, delta=dict(content=str(bound)), finish_reason=None)])
        end = dict(reply, choices=[dict(index=0, delta={}, finish_reason="length" if following else "stop")],
                   usage=dict(prompt_tokens=10, completion_tokens=used-10, total_tokens=used))
        if mode == "exit":
            end["usage"]["prompt_tokens_details"] = dict(cached_tokens=4)
        return web.Response(headers=headers, content_type="text/event-stream",
                            text=f"data: {json.dumps(start)}\n\ndata: {json.dumps(end)}\n\ndata: [DONE]\n\n")

    endpoint = port()
    app = web.Application()
    for suffix in ("", "/continue"):
        app.router.add_post("/v1/chat/completions"+suffix, segment)
    runner = web.AppRunner(app, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, endpoint).start()
    try:
        with cluster(endpoint) as (nodes, users, db, _):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin, member, _, grant, _ = await setup(client, nodes, users)
                lost = await lost_pull(client, db, admin, member, grant, pulls)
                await admin.api("admin/adjustments", dict(owner_id=(await member.api("me"))["id"],
                    change=dict(currency="USD", amount="35"), reason="fund subsequent calls"), status=201)
                await admin.api("admin/limits", dict(scope_kind="invocation", scope_id=grant["identity"]["id"],
                    period="5h", ceiling=dict(currency="USD", amount="66")), status=201)
                for mode in ("rollover", "complete", "insufficient", "late_limit"):
                    if mode == "late_limit":
                        grant = await member.key(grant["identity"]["group_ids"][0])
                    async with chat(client, member.origin, grant, True, tier="flex" if mode=="complete" else None) as res:
                        call = int(res.headers["x-call-id"])
                        raw = await res.text()
                    assert res.status == 200 and raw.count("[DONE]") == 1
                    frames = [json.loads(line[6:]) for line in raw.splitlines() if line.startswith("data: {")]
                    full = mode == "complete"
                    assert [f["choices"][0]["delta"]["content"] for f in frames[:-1]] == (["30","34","40"] if full else ["30"])
                    assert frames[-1]["choices"][0]["finish_reason"] == ("stop" if full else "length")
                    if full:
                        assert (await member.api("calls/"+str(call)))["service_tier"] == "priority"
                    units = 35 if full else 14
                    assert frames[-1]["usage"]["total_tokens"] == units
                    assert db.execute("select units,amount from calls where id=%s and state='settled'", (call,)).fetchone() == (units, units)
                    assert pulls == ([(call, 34), (call, 40)] if full else [])
                    pulls.clear()
                assert db.execute("select previous_amount,new_amount from hold_extensions where hold_id<>%s order by new_amount", (lost,)).fetchall() == [(30,34),(34,40)]
                assert db.execute("select used,held from quota_windows where dimension='5h' order by starts_at").fetchall() == [(14,0),(49,0)]
                assert db.execute("select booked,held from wallets where booked>0").fetchone() == (23,0)
                assert not db.execute("select 1 from slot").fetchone()
        mode = "exit"
        with cluster(endpoint) as (nodes, users, db, _):
            db.execute("""create function reviewed() returns trigger language plpgsql as $$
                begin perform pg_notify('review_ready',new.call_id::text); return new; end $$;
                create trigger review_watch after insert on reviews for each row execute function reviewed()""")
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin, member, _, grant, _ = await setup(client, nodes, users)
                # A split tariff must survive both process loss and release of the hold.
                price = dict(group_id=grant["identity"]["group_ids"][0],model="local",model_basis="requested",
                    source="explicit",dimension="total_tokens",unit="token",denominator="2",units_from="0",
                    price=dict(amount="1",currency="USD"),output_unit_price="2",cached_input_unit_price="0.5",flex_multiplier="0.5",multipliers=[],
                    timezone="UTC",to="2100-01-01T00:00:00Z")
                price["from"]="2020-01-01T00:00:00Z"
                await admin.api("admin/prices",price,status=201)
                await lost_pull(client, db, admin, member, grant, pulls, crashed=True)
                # No checkpoint can supply this missing input. A newer tariff
                # must not change either the evidence requirement or the charge.
                mode = "missing"
                async with chat(client, admin.origin, grant, True, tier="flex") as res:
                    assert res.status == 502
                    call = res.headers["x-call-id"]
                path = "admin/reviews/"+call+"/resolve"
                await admin.api("admin/prices",dict(price,output_unit_price=None,cached_input_unit_price=None,denominator="1"),status=201)
                evidence=dict(decision="complete",units=18,evidence_ids=[call],reason="late usage")
                await admin.api(path,evidence,status=409)
                await admin.api(path,dict(evidence,input_units=19),status=400)
                await admin.api(path,dict(evidence,input_units=10))
                assert db.execute("select amount from calls where id=%s",(call,)).fetchone()==(13,)
                assert db.execute("select booked,held from wallets where booked>0").fetchone()==(72.5,0)
    finally:
        await runner.cleanup()
    print("cumulative pulls, lost pull and process exit recovery, partial settlement, rollover and new limit passed")


if __name__ == "__main__":
    asyncio.run(run())
