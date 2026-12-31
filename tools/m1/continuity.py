"""Native context retention, usage and ownership through the production supervisor."""
import asyncio
from decimal import Decimal

import aiohttp
from aiohttp import web

from inference import Upstream
from integrations import authorize, instance, random
from lab import HOST
from verify import Console


class History(Upstream):
    def config(self, origin):
        cfg = super().config(origin)
        cfg["oauth"]["claude"]["models"]["public"]["context_tokens"] = 4096
        self.signature, self.sealed, self.compacted = random(), random(), random()
        return cfg

    async def answer(self, request):
        if request.path not in ("/v1/responses", "/v1/responses/compact", "/v1/messages"):
            return await super().answer(request)
        assert request.headers["Authorization"].split()[-1] == self.access
        data = await request.json()
        assert data["model"] == "internal"
        self.sent.append(request.path)
        usage = dict(input_tokens=5, output_tokens=3, total_tokens=8)
        if request.path == "/v1/messages":
            if len(data["messages"]) == 1:
                assert data["thinking"]["budget_tokens"] == 1024
                assert data["cache_control"]["ttl"] == "1h"
                if "tools" in data:
                    assert data["tools"][0]["cache_control"]["ttl"] == "5m"
            else:
                assert data["messages"][1]["content"][0] == dict(type="thinking", thinking="analysis", signature=self.signature)
            return web.json_response(dict(id=random(), type="message", model="internal", role="assistant",
                content=[dict(type="thinking", thinking="analysis", signature=self.signature), dict(type="text", text="ok")],
                stop_reason="end_turn", usage=dict(input_tokens=3, output_tokens=2, cache_read_input_tokens=1,
                                                   cache_creation_input_tokens=2)))
        if request.path.endswith("compact"):
            assert data["input"][1]["encrypted_content"] == self.sealed and "store" not in data
            return web.json_response(dict(id=random(), object="response.compaction", created_at=2,
                        output=[dict(type="compaction", encrypted_content=self.compacted)], usage=usage))
        if len(data["input"])==1:
            assert data["reasoning"]["effort"]=="high" and data["include"]==["reasoning.encrypted_content"]
        else:
            assert data["input"] == [dict(type="compaction", encrypted_content=self.compacted),
                                     dict(role="user", content="continue")]
        assert not data["store"] and "previous_response_id" not in data
        return web.json_response(dict(id=random(), object="response", created_at=1, model="internal", status="completed",
            output=[dict(type="reasoning", id=random(), encrypted_content=self.sealed,
                    summary=[dict(type="summary_text", text="summary")]),
                    dict(type="message", role="assistant", id=random(), status="completed",
                         content=[dict(type="output_text", text="ok")])], usage=usage))


async def exercise(provider, platform, db, admin, buyer, user):
    group = (await admin.api("admin/groups", dict(name=platform, platform=platform, models=["public"],
                member_ids=[user], mixed=False),status=201))["id"]
    account = (await admin.api("admin/accounts",dict(name=platform, platform=platform,access_mode="oauth",
               group_ids=[group],capacity=2,enabled=True,cost_multiplier="1"),status=201))["id"]
    await authorize(provider,admin,platform,"account",account=account)
    await admin.api("admin/accounts/"+account+"/health",{})
    basis = "response" if platform == "claude" else "channel"
    price = dict(group_id=group,model="public",model_basis=basis,source="explicit",dimension="total_tokens",
        unit="token",denominator="1",price=dict(amount="1",currency="USD"),units_from="0",multipliers=[],
        timezone="UTC",to="2100-01-01T00:00:00Z")
    price["from"]="2020-01-01T00:00:00Z"
    await admin.api("admin/prices",price,status=201)
    key = await buyer.key(group)
    other = await buyer.key(group)

    async def send(path, data, status=200, grant=key):
        async with buyer.client.post(buyer.origin+"/v1/"+path,json=data,headers={"x-api-key":grant["delivery"]}) as r:
            assert r.status==status,(path,r.status,status)
            return await r.json() if status==200 else None

    if platform=="openai":
        body=dict(model="public",input="start",retain_history=True,reasoning=dict(effort="high",summary="auto"))
        await send("responses", dict(body, stream=True), 400)
        first=await send("responses",body)
        assert first["output"][0]["summary"][0]["text"]=="summary"
        compact=dict(model="public",previous_response_id=first["id"])
        await send("responses/compact",compact,422,other)
        await send("responses/compact",dict(compact,previous_response_id="1"),422)
        result=await send("responses/compact",compact)
        assert result["output"][0]["encrypted_content"]==provider.compacted
        last=await send("responses",dict(model="public",input="continue",previous_response_id=result["id"]))
        assert Decimal(last["usage"]["total_tokens"])==8
        await send("responses/compact",dict(compact,previous_response_id=last["id"]),422)
        assert provider.sent==["/v1/responses","/v1/responses/compact","/v1/responses"]
    else:
        body=dict(model="public",messages=[dict(role="user",content="one")],max_tokens=2048,retain_history=True,
                  thinking=dict(type="enabled",budget_tokens=1024),cache_control=dict(type="ephemeral",ttl="1h"))
        await send("messages",dict(body,max_tokens=1024),400)
        await send("messages", dict(body, cache_control=dict(type="ephemeral", ttl="1d")), 400)
        tool = dict(name="read", cache_control=dict(type="ephemeral", ttl="5m"),
                    input_schema=dict(type="object", properties={}, required=[], additionalProperties=False))
        await send("messages", dict(body, tools=[tool]), 400)
        await send("messages", dict(body, tools=[tool], retain_history=False))
        first=await send("messages",body)
        assert first["content"][0]["signature"]==provider.signature
        later=dict(body,previous_message_id=first["id"],messages=[dict(role="user",content="two")])
        await send("messages",later,422,other)
        await send("messages",later)
        assert db.execute("""SELECT units,input_units,cached_input,cache_written FROM observations
          WHERE cache_written>0""").fetchall()==[(8,6,1,2)]*3
    assert db.execute("""SELECT DISTINCT p.basis,p.basis_name FROM quotes q JOIN prices p ON p.id=q.price_id
                         WHERE p.group_id=%s""",(group,)).fetchall() == [(basis,"internal")]
    sealed,=db.execute("SELECT sealed FROM conversation_history WHERE call_id=%s",(first["id"],)).fetchone()
    assert provider.signature.encode() not in sealed and provider.sealed.encode() not in sealed
    # A probe renews the lease, while a new grant changes the upstream owner.
    def identity():
        return db.execute("SELECT binding_id,generation FROM account_authorizations WHERE account_id=%s",
                          (account,)).fetchone()

    path, continuation = ("responses/compact", compact) if platform == "openai" else ("messages", later)
    binding, generation = identity()
    await admin.api("admin/accounts/"+account+"/health", {})
    current, renewed = identity()
    assert current == binding and renewed != generation
    await send(path, continuation)
    count = len(provider.sent)
    db.execute("UPDATE conversation_history SET expires_at=now() WHERE call_id=%s", (first["id"],))
    await send(path, continuation, 422)
    db.execute("UPDATE conversation_history SET expires_at=now()+interval '5 minutes' WHERE call_id=%s",
               (first["id"],))
    await authorize(provider, admin, platform, "account", account=account)
    await admin.api("admin/accounts/"+account+"/health", {})
    assert identity()[0] != binding
    await send(path, continuation, 422)
    assert len(provider.sent) == count


async def main():
    provider=History()
    app=web.Application()
    app.router.add_route("*","/{path:.*}",provider.answer)
    runner=web.AppRunner(app,access_log=None)
    await runner.setup()
    await web.TCPSite(runner,HOST,provider.port).start()
    try:
        with instance(provider) as (origin,users,db,_):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin,buyer=Console(client,origin),Console(client,origin)
                await admin.login(users[0])
                user=await buyer.login(users[1])
                await admin.api("admin/adjustments",dict(owner_id=user,change=dict(currency="USD",amount="10000"),
                                reason="context"),status=201)
                for platform in ("openai","claude"):
                    await exercise(provider,platform,db,admin,buyer,user)
                assert db.execute("SELECT count(*),sum(units) FROM calls WHERE state='settled'").fetchone()==(8,64)
                assert Decimal((await buyer.api("wallet"))["booked"])==9936
                print("Context ownership across probes and reauthorization, native compact, signed thinking, cache accounting and expiry passed")
    finally:
        await runner.cleanup()


if __name__=="__main__":
    asyncio.run(main())
