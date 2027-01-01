"""Compete for one window, renew without resetting it, reconcile a replay."""
import asyncio
from decimal import Decimal
import secrets
import aiohttp
from cluster import cluster
from verify import setup, chat


async def exercise():
    with cluster() as (nodes, users, db, _):
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            admin, member, clerk, grant, accounts = await setup(client, nodes, users)
            owner = (await member.api("me"))["id"]
            group = grant["identity"]["group_ids"][0]
            money = dict(currency="USD", amount="30")
            identity = await member.api("keys", dict(label="limited", group_ids=[group], address_policy=[], quota=money), status=201)
            plan = dict(user_id=owner, group_id=group, daily=money, weekly=money, monthly=money, days=1, timezone="America/New_York")
            await admin.api("admin/subscriptions", plan, status=201)

            async def consume():
                async with chat(client, member.origin, identity) as res:
                    await res.read()
                    return res.status
            assert sorted(await asyncio.gather(consume(), consume())) == [200, 422]
            await admin.api("admin/subscriptions", plan, status=201)
            assert await consume() == 422
            windows = (await member.api("subscriptions"))["items"][0]["windows"]
            assert {w["dimension"] for w in windows} == {"daily","weekly","monthly"}
            assert all(Decimal(w["used"]["amount"]) == 18 for w in windows)
            assert db.execute("select count(*) from subscription_periods").fetchone() == (2,)
            assert db.execute("select used,held from quota_windows where scope_kind='invocation'").fetchall() == [(18, 0)]
            assert Decimal((await member.api("wallet"))["booked"]) == 100
            await admin.api("admin/subscriptions", dict(plan, days=31), status=201)
            spans = db.execute("""select dimension,array_agg(
                extract(day from (ends_at at time zone timezone)-(starts_at at time zone timezone))::int order by starts_at)
                from quota_windows where generation=3 group by dimension""").fetchall()
            assert dict(spans)["monthly"] == [30,1] and dict(spans)["weekly"] == [7,7,7,7,3]
            db.execute("update quota_windows set held=1 where scope_kind='invocation'")
            broken = (await admin.api("admin/reconciliation/windows"))["items"][0]
            assert not broken["matched"]
            await member.api("admin/reconciliation/windows",status=403)
            await admin.api("admin/windows/"+broken["id"]+"/rebuild",{})
            assert all(w["matched"] for w in (await admin.api("admin/reconciliation/windows"))["items"])
            intent = secrets.token_hex()
            change = dict(owner_id=owner, change=dict(currency="USD", amount="-2.25"), reason="reconciliation")
            for _ in range(2):
                await admin.api("admin/adjustments", change, operation=intent, status=201)
            checks = (await admin.api("admin/reconciliation"))["items"]
            assert all(row["matched"] for row in checks)
            assert Decimal((await member.api("wallet"))["booked"]) == Decimal("97.75")
            await admin.api("admin/operations/archive?until=2100-01-01T00:00:00Z", {})
            await admin.api("admin/adjustments", change, operation=intent, status=201)
            assert (await admin.api("operations/"+intent+"?operation=adjust"))["status"] == "committed"
            db.execute("update wallets set booked=0 where owner_id=%s", (owner,))
            assert not (await admin.api("admin/reconciliation"))["items"][0]["matched"]
            await admin.api("admin/wallets/"+owner+"/rebuild", {})
            assert Decimal((await member.api("wallet"))["booked"]) == Decimal("97.75")
            await scoped_checks(admin, clerk, users[2], owner, accounts[0]["id"], db)
            await refunds(admin, member, db, owner)
            print("subscription renewal, quota, archival replay, projection repair and refund recovery passed")


async def scoped_checks(admin, clerk, login, owner, account, db):
    path = "admin/reconciliation"
    me = await clerk.api("me")
    permissions = "admin/users/"+me["id"]+"/permissions"
    rev = me["authority_revision"]
    for invalid in [dict(actions=["reconcile"]),dict(actions=[], reconciliation_owner_ids=[owner])]:
        await admin.api(permissions, invalid, method="PUT", rev=rev, status=400)
    db.execute("""insert into quota_windows(scope_kind,scope_id,dimension,generation,starts_at,ceiling)
                values('account',%s,'day',1,now(),100)""",(account,))
    windows = (await admin.api(path+"/windows"))["items"]
    assert any(w["scope"]=="account" for w in windows)
    personal = [w for w in windows if w["scope"] in ("subscription","invocation")]
    assert {w["scope"] for w in personal} == {"subscription","invocation"}
    for allowed in [owner,me["id"]]:
        rights = dict(actions=["reconcile"], reconciliation_owner_ids=[allowed])
        result = await admin.api(permissions, rights, method="PUT", rev=rev)
        rev = result["revision"]
        await clerk.api(path,status=401)
        await clerk.login(login)
        assert (await clerk.api("me"))["reconciliation_owner_ids"] == [allowed]
        assert [w["owner_id"] for w in (await clerk.api(path))["items"]] == [allowed]
        assert (await clerk.api(path+"/windows"))["items"] == (personal if allowed==owner else [])
        await clerk.api("admin/wallets/"+allowed+"/rebuild",{},status=403)


async def refunds(admin, member, db, owner):
    order, = db.execute("select id from orders where owner_id=%s", (owner,)).fetchone()
    detail = await member.api(f"orders/{order}")
    listed, = (await admin.api("admin/orders"))["items"]
    assert listed["id"] == detail["id"] == str(order)
    assert listed["status"] == detail["status"] == "paid"

    async def request(minor,status=201):
        refund=await member.api(f"orders/{order}/refund-requests",
            dict(amount=dict(minor_units=str(minor),currency="USD",scale=2),reason="return"),status=status)
        if status==201:
            return dict(order_id=str(order),request_id=refund["id"],reason="verified")

    def expect(state):
        events=[n.payload for n in db.notifies(timeout=7,stop_after=1)]
        assert events==[state],(state,events)

    # Lose the simulated observations, without exposing a runtime fault switch.
    db.execute("""create function omit_result() returns trigger language plpgsql as $$
        begin return null; end $$;
        create trigger lose before insert on simulated_refund_results for each row execute function omit_result();
        create function step_event() returns trigger language plpgsql as $$
        begin perform pg_notify('refund_step',tg_argv[0]); return new; end $$;
        create trigger settled after update of settlement_id on refunds for each row execute function step_event('paid');
        create trigger declined after update of declined_at on refunds for each row execute function step_event('released');
        create trigger review after update of status on work for each row
            when (new.status='review') execute function step_event('review');
        listen refund_step""")
    first,second,last=await request(1),await request(2),await request(9997)
    await request(1,409)
    path="admin/refunds"
    await member.api(path,first,status=403)
    intent=secrets.token_hex()
    a,b=await asyncio.gather(*(admin.api(path,first,operation=intent,status=202) for _ in range(2)))
    assert a==b
    await admin.api(path,second,status=409)
    assert Decimal((await member.api("wallet"))["held"])==Decimal("0.01")
    assert all(row["matched"] for row in (await admin.api("admin/reconciliation"))["items"])
    db.execute("update work set available_at=now() where action_kind='refund'")
    db.execute("notify nextapi_due,'0'")
    expect("review")
    assert await admin.api(path,first,operation=intent,status=202)==a
    assert db.execute("select count(*) from simulated_refund_results").fetchone()==(0,)
    db.execute("drop trigger lose on simulated_refund_results")
    db.execute("insert into simulated_refund_results values(%s,true)",(a["id"],))
    expect("paid")
    await admin.api(path,first,status=409)

    # A definite decline releases the hold and the refundable share.
    db.execute("create trigger lose before insert on simulated_refund_results for each row execute function omit_result()")
    action=await admin.api(path,second,status=202)
    db.execute("drop trigger lose on simulated_refund_results")
    db.execute("insert into simulated_refund_results values(%s,false)",(action["id"],))
    expect("released")
    assert Decimal((await member.api("wallet"))["held"])==0
    await admin.api(path,await request(2),status=202)
    expect("paid")
    await admin.api(path,last,status=409)
    await admin.api("admin/adjustments",dict(owner_id=owner,change=dict(currency="USD",amount="2.25"),
                                             reason="reverse adjustment"),status=201)
    await admin.api(path,last,status=202)
    expect("paid")
    assert db.execute("select count(*),sum(amount) from settlements where business_kind='refund'").fetchone()==(3,-100)
    assert not db.execute("select 1 from work where action_kind='refund'").fetchone()
    assert db.execute("select booked,held from wallets where owner_id=%s",(owner,)).fetchone()==(0,0)
    assert all(row["matched"] for row in (await admin.api("admin/reconciliation"))["items"])


async def token_rates():
    with cluster() as (nodes, users, db, _):
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            admin, member, _, grant, _ = await setup(client, nodes, users)
            group = grant["identity"]["group_ids"][0]
            price = dict(group_id=group, model="local", model_basis="requested", source="explicit",
                         dimension="total_tokens", unit="token", denominator="2", units_from="0",
                         price=dict(amount="1", currency="USD"), output_unit_price="3", multipliers=["0.5"],
                         timezone="UTC", to="2100-01-01T00:00:00Z")
            price["from"] = "2020-01-01T00:00:00Z"
            await admin.api("admin/prices", dict(price,output_unit_price="0"), status=400)
            await admin.api("admin/prices", dict(price,steps=[dict(units_from="8",unit_price="2")]), status=422)
            await admin.api("admin/prices", price, status=201)
            prompt, output = [dict(dimension=d+"_tokens",unit="token",value=str(n))
                              for d,n in [("input",10),("output",8)]]
            check = dict(group_id=group,model="local",operation="chat",transport="json",required_features=[])
            await admin.api("admin/prices/preview",dict(check,operation="unknown"),status=422)
            await admin.api("admin/prices/preview",dict(check,meter=[dict(prompt,unit="image"),output]),status=422)
            await admin.api("admin/prices/preview",dict(check,meter=[dict(prompt,value=str(2**32-1)),output]),status=400)
            for meter in [[prompt,prompt],[dict(prompt,dimension="total_tokens")]]:
                await admin.api("admin/prices/preview",dict(check,meter=meter),status=422)
            preview = await admin.api("admin/prices/preview",dict(check,meter=[output,prompt]))
            assert Decimal(preview["price"]["amount"]) == Decimal("8.5")
            for stream in (False, True):
                async with chat(client,member.origin,grant,stream) as res:
                    assert res.status == 200
                    await res.read()
                    view = await member.api("calls/"+res.headers["x-call-id"])
                    assert view["units"] == [prompt,output] and Decimal(view["amount"]) == Decimal("8.5")
            assert db.execute("""select reserved,amount,cost from quotes q join calls c using(id)
                join attempts a on a.call_id=c.id""").fetchall() == [(22.5,8.5,4.25)]*2
            assert db.execute("select booked,held from wallets where booked>0").fetchone()==(83,0)
            for factor in ("0","1.01","0.000000001"):
                await admin.api("admin/prices",dict(price,flex_multiplier=factor),status=400)
            await admin.api("admin/prices",dict(price,flex_multiplier="0.5"),status=201)
            for tier, expected in [("default","8.5"), ("priority","8.5"), ("flex","4.25")]:
                preview = await admin.api("admin/prices/preview",dict(check,meter=[prompt,output],service_tier=tier))
                assert Decimal(preview["price"]["amount"]) == Decimal(expected)
            async with chat(client,member.origin,grant,tier="priority") as res:
                assert res.status == 400 and "x-call-id" not in res.headers
            for stream in (False, True):
                async with chat(client,member.origin,grant,stream,tier="flex") as res:
                    assert res.status == 200
                    await res.read()
                    view = await member.api("calls/"+res.headers["x-call-id"])
                    assert view["service_tier"] == "flex" and Decimal(view["amount"]) == Decimal("4.25")
            assert db.execute("""select q.reserved,c.amount,a.cost from quotes q join calls c using(id)
                join attempts a on a.call_id=c.id join observations o on o.attempt_id=a.id
                where o.service_tier='flex'""").fetchall()==[(22.5,4.25,2.125)]*2
            assert db.execute("select booked,held from wallets where booked>0").fetchone()==(74.5,0)
            # Four of ten input tokens came from cache, not four extra tokens.
            for value in ("-1", "0", "1.01"):
                await admin.api("admin/prices",dict(price,cached_input_unit_price=value),status=400)
            discounted = dict(price, cached_input_unit_price="0.5", flex_multiplier="0.5")
            await admin.api("admin/prices",dict(discounted,output_unit_price=None),status=422)
            await admin.api("admin/prices",discounted,status=201)
            estimate = dict(check,meter=[prompt,output],service_tier="flex")
            await admin.api("admin/prices/preview",dict(estimate,cached_input_tokens=11),status=400)
            for cached, expected in [(0,"4.25"), (4,"4"), (10,"3.625")]:
                preview = await admin.api("admin/prices/preview",dict(estimate,cached_input_tokens=cached))
                assert Decimal(preview["price"]["amount"]) == Decimal(expected)
            for stream in (False, True):
                async with chat(client,member.origin,grant,stream,tier="flex") as res:
                    assert res.status == 200
                    await res.read()
                    view = await member.api("calls/"+res.headers["x-call-id"])
                    assert view["units"] == [prompt,output] and view["cached_input_tokens"] == 4
                    assert db.execute("""select reserved,amount,cost from quotes q join calls c using(id)
                        join attempts a on a.call_id=c.id where c.id=%s""",(view["id"],)).fetchall()==[(22.5,4,2)]
            assert db.execute("select booked,held from wallets where booked>0").fetchone()==(66.5,0)


async def limits():
    with cluster() as (nodes, users, db, _):
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            admin, member, _, grant, accounts = await setup(client, nodes, users)
            group = grant["identity"]["group_ids"][0]
            step = dict(units_from="18", unit_price="0.5")
            price = dict(group_id=group, model="local", model_basis="requested", source="explicit",
                         dimension="total_tokens", unit="token", denominator="1", units_from="0",
                         price=dict(amount="1", currency="USD"), multipliers=[], steps=[step],
                         timezone="UTC", to="2100-01-01T00:00:00Z")
            price["from"] = "2020-01-01T00:00:00Z"
            await admin.api("admin/prices",dict(price,steps=[step,step]),status=400)
            await admin.api("admin/prices",price,status=201)
            for n, expected in [(17,17),(18,9),(30,15)]:
                preview = await admin.api("admin/prices/preview",dict(group_id=group,model="local",
                    operation="chat",transport="sse",required_features=[],
                    meter=[dict(dimension="total_tokens",unit="token",value=str(n))]))
                assert Decimal(preview["price"]["amount"]) == expected
            for kind, scope in [("invocation",grant["identity"]["id"]),("platform","1"),
                                ("account",accounts[0]["id"])]:
                for period in ["5h","day","week"]:
                    data = dict(scope_kind=kind,scope_id=scope,period=period,ceiling=dict(currency="USD",amount="25"))
                    await admin.api("admin/limits",data,status=201)
            for expected in [200,422]:
                async with chat(client,member.origin,grant) as res:
                    assert res.status==expected
                    await res.read()
            # The 17-unit exposure at the previous step prevents readmission
            # with 16 left, even though 30 units would cost only 15.
            assert db.execute("select reserved,amount,cost from quotes q join calls c using(id) join attempts a on a.call_id=c.id").fetchone()==(17,9,Decimal("4.5"))
            assert db.execute("select count(*),sum(used),sum(held) from quota_windows").fetchone()==(9,81,0)
            assert all(row["matched"] for row in (await admin.api("admin/reconciliation/windows"))["items"])
            # Age the existing windows and their anchors by one interval
            # to exercise the next exclusive boundary without a wall-clock wait.
            db.execute("""with elapsed as (
                    select id,case dimension when '5h' then interval '6 hours'
                        when 'day' then interval '25 hours' else interval '169 hours' end span
                        from hard_limits
                ), shifted as (
                    update hard_limits h set anchor=anchor-e.span from elapsed e
                        where h.id=e.id returning h.id,h.anchor,e.span
                ) update quota_windows w set starts_at=starts_at-s.span, ends_at=ends_at-s.span,
                    anchor=s.anchor from shifted s where w.generation=s.id""")
            async with chat(client,member.origin,grant) as res:
                assert res.status==200
                await res.read()
            assert db.execute("select count(*),sum(used),sum(held) from quota_windows").fetchone()==(18,162,0)
            assert db.execute("select count(*) from window_entries").fetchone()==(18,)
            # A fresh identity and the original identity contend across
            # replicas for the last shared platform units.
            other = await member.key(group)
            db.execute("""update quota_windows set ceiling=26 where scope_kind='platform'
                    and starts_at<=now() and now()<ends_at;
                update quota_windows set ceiling=100 where scope_kind<>'platform';
                update hard_limits set ceiling=100 where scope_kind<>'platform'""")
            async def spend(origin, identity):
                async with chat(client,origin,identity) as res:
                    await res.read()
                    return res.status
            assert sorted(await asyncio.gather(spend(member.origin,grant),spend(admin.origin,other)))==[200,422]
            assert db.execute("""select count(*),sum(held),sum(used) from quota_windows
                where scope_kind='platform' and starts_at<=now() and now()<ends_at""").fetchone()==(3,0,54)
            print("Price boundary, maximum, nine hard windows, rollover and cross-replica contention passed")


if __name__ == "__main__":
    asyncio.run(exercise())
    asyncio.run(token_rates())
    asyncio.run(limits())
