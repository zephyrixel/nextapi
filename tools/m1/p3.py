"""Specialized operations on the embedded application and isolated services."""
import asyncio
import base64
import json
import subprocess
from decimal import Decimal
from pathlib import Path

import aiohttp
from aiohttp import web

from integrations import authorize, instance, random
from lab import HOST
from p1 import png
from p2_mcp import connect, register
from p2_providers import Gateway, post, price, provision
from verify import Console


class Specialist(Gateway):
    def config(self, origin):
        config = super().config(origin)
        self.claims = []
        self.bridged = 0
        self.native = []
        config["openai_bridge"] = dict(transport="primary", percent=100)
        doc = dict(id="start", title="Start", published=True, body="## First call",
                   png=base64.b64encode(png()).decode())
        config["publication"] = dict(documents=[doc, dict(doc, id="draft", published=False)])
        providers = config["oauth"]
        for name, ops in [("typesafe", ["systemone"]), ("command_code", ["chat", "messages", "responses"]),
                          ("cline", ["chat"])]:
            model = dict(context_tokens=64, upstream="internal", operations=ops)
            providers[name] = dict(platform=name, api_url=self.base, direct=True,
                                   resource_url=self.base+"/probe/"+name, models={name: model})
        for name in ("pass", "second"):
            providers["cline"]["models"][name] = dict(model, upstream="cline-pass/"+name)
        providers["command_code"]["models"]["command_code"].update(
            service_tiers=["default"], max_reasoning_effort="medium", max_thinking_tokens=32)
        providers["ollama_cloud-credits"]["models"]["ollama_cloud-credits"]["operations"].append("systemone")
        providers["setup"] = dict(providers["claude"], scope="user:inference", models={})
        return config

    async def answer(self, request):
        path = request.path
        if path.startswith("/api/oauth/") or path.startswith("/api/organizations/"):
            assert request.headers["Authorization"].split()[-1] == self.access
            if path == "/api/oauth/usage":
                assert request.query["cedar_ember"] == "1"
                grant = dict(id="current", resets_left=1, usable_now=True)
                return web.json_response(dict(cedar_ember=dict(eligible=True, at_limit=True,
                                         grants=[grant], next_grant_id=grant["id"])))
            if path == "/api/oauth/profile":
                return web.json_response(dict(organization=dict(uuid="west")))
            assert path == "/api/organizations/west/reset_rate_limits" and request.method == "POST"
            payload = await request.json()
            assert payload["program"] == "cedar_ember" and payload["grant_id"] == "current"
            self.claims.append(payload["request_id"])
            return web.json_response(dict(result="reset"))
        if path == "/v1/systemone":
            body = await request.json()
            assert body["model"] == "internal" and not body.get("stream")
            self.native.append(body)
            answers = {key: dict(type=q["type"], noul=0.25) for key, q in body["questions"].items()}
            if body["state"] == "incomplete":
                answers = {}
            return web.json_response(dict(model="internal", answers=answers, extension="native",
                                     usage=dict(input_tokens=4, output_tokens=1)))
        if path == "/provider/messages":
            if (await request.json())["messages"][0]["content"] == "busy":
                return web.Response(status=503, headers={"Retry-After": "180"})
            return web.json_response(dict(id=random(), model="internal", role="assistant", type="message",
                                     content=[dict(type="text", text="ok")], stop_reason="end_turn",
                                     usage=dict(input_tokens=3, output_tokens=2)))
        if path == "/api/v1/chat/completions" and (await request.json())["model"].startswith("cline-pass/"):
            return web.Response(status=429, headers={"Retry-After": "60"})
        if path == "/v1/chat/completions" and request.raw_path.startswith("http://"):
            self.bridged += 1
        return await super().answer(request)


async def inference(mock, admin, buyer, user, db):
    chat = "/v1/chat/completions"
    prompt = dict(max_tokens=16, messages=[dict(role="user", content="hello")])
    action = "/v1/systemone"
    for platform, name in (("typesafe", "typesafe"), ("ollama_cloud", "ollama_cloud-credits")):
        group, _, headers = await provision(mock, admin, buyer, user, platform, name)
        ask = dict(model=name, state=[dict(content="sample")], extension={"x": 1},
                   questions=dict(check=dict(type="noul", instructions="classify")))
        count = len(mock.native)
        await post(buyer, headers, action, dict(ask, stream=True), 400)
        await post(buyer, headers, action, dict(ask, questions={}), 400)
        if platform == "typesafe":
            await post(buyer, headers, chat, dict(prompt, model=name), 422)
        assert len(mock.native) == count
        result = await post(buyer, headers, action, ask)
        assert result["model"] == name and result["extension"] == "native"
        assert mock.native[-1] == dict(ask, model="internal")
        assert db.execute("SELECT units,amount FROM calls WHERE group_id=%s", (group,)).fetchall() == [(5, Decimal("0.05"))]
        await post(buyer, headers, action, dict(ask, state="incomplete"), 502)
    _, command, headers = await provision(mock, admin, buyer, user, "command_code", "command_code")
    cmd = dict(prompt, model="command_code")
    before = len(mock.requests)
    await post(buyer, headers, chat, dict(cmd, service_tier="flex"), 422)
    await post(buyer, headers, "/v1/responses", dict(model="command_code", input="test",
               reasoning=dict(effort="high"), max_output_tokens=16), 422)
    assert len(mock.requests) == before
    await post(buyer, headers, chat, cmd)
    assert mock.requests[-1] == "/provider/v1/chat/completions"
    await post(buyer, headers, "/v1/messages", cmd)
    await post(buyer, headers, action, dict(ask, model="command_code"), 422)
    await post(buyer, headers, "/v1/messages", dict(cmd, messages=[dict(role="user", content="busy")]), 503)
    assert db.execute("""SELECT reason, retry_at BETWEEN now()+interval '2 minutes' AND now()+interval '3 minutes'
                         FROM model_pauses WHERE account_id=%s AND model='command_code'""",
                      (command,)).fetchone() == ("unavailable", True)
    group, account, headers = await provision(mock, admin, buyer, user, "cline", "cline", extra_models=["pass","second"])
    await price(admin, group, "pass")
    await price(admin, group, "second")
    await post(buyer, headers, chat, dict(prompt, model="pass"), 429)
    await post(buyer, headers, chat, dict(prompt, model="cline"))
    assert mock.requests[-1] == "/api/v1/chat/completions"
    assert db.execute("SELECT model FROM model_pauses WHERE account_id=%s ORDER BY model", (account,)).fetchall() == [("pass",), ("second",)]
    await post(buyer, headers, "/v1/messages", dict(prompt, model="cline"), 422)


async def authorization(mock, admin, buyer, user, db):
    group, account, headers = await provision(mock, admin, buyer, user, "claude", "public")
    path = "admin/accounts/"+account
    reset = path+"/reset-credit"
    await buyer.api(reset, status=403)
    offer = await admin.api(reset)
    assert set(offer) == {"remaining", "ticket"} and offer["remaining"] == 1
    choice = dict(ticket=offer["ticket"], confirm=True)
    await admin.api(reset, dict(choice, confirm=False), status=400)
    assert not mock.claims
    intent = random()
    assert await admin.api(reset, choice, operation=intent) == dict(outcome="reset")
    assert await admin.api(reset, choice, operation=intent) == dict(outcome="reset")
    # A probe rotates the lease, but cannot mint another redemption for the same entitlement.
    await admin.api(path+"/health", {})
    assert await admin.api(reset) == offer
    await admin.api(reset, choice, status=409)
    assert mock.claims == [offer["ticket"]]
    await authorize(mock, admin, "setup", "account", account=account)
    assert db.execute("SELECT provider FROM account_authorizations WHERE account_id=%s", (account,)).fetchone() == ("setup",)
    await admin.api(reset, status=403)
    await admin.api(path+"/authorization", method="DELETE", status=204)
    assert not (await admin.api(path))["configured"]
    group = (await admin.api("admin/groups", dict(name="bridge", platform="openai",
                        models=["public"], member_ids=[user], mixed=False), status=201))["id"]
    target = await admin.api("admin/accounts", dict(name="bridge", platform="openai", access_mode="oauth",
                       group_ids=[group], capacity=1, enabled=True, cost_multiplier="1"), status=201)
    await authorize(mock, admin, "openai", "account", account=target["id"])
    await admin.api("admin/accounts/"+target["id"]+"/health", {})
    await price(admin, group, "public")
    headers = {"x-api-key": (await buyer.key(group))["delivery"]}
    for _ in range(2):
        await post(buyer, headers, "/v1/chat/completions",
                   dict(model="public", max_tokens=16, messages=[dict(role="user", content="hello")]))
    assert mock.bridged == 2
    limit_path = "admin/accounts/"+target["id"]+"/limits"
    item = await admin.api("admin/limits", dict(scope_kind="account", scope_id=target["id"], period="day",
                           ceiling=dict(amount="1", currency="USD")), status=201)
    await buyer.api(limit_path, status=403)
    limit, = await admin.api(limit_path)
    assert limit["id"] == item["id"] and limit["period"] == "day"
    reset = limit_path+"/"+limit["id"]+"/reset"
    op = random()
    replacement = await admin.api(reset, {}, operation=op)
    assert await admin.api(reset, {}, operation=op) == replacement
    await admin.api(reset, {}, status=412)
    assert (await admin.api(limit_path))[0]["id"] == replacement["id"]
    activity, = await admin.api("admin/accounts/activity?ids="+target["id"])
    assert activity["id"] == target["id"] and activity["attempts"] == 2
    return group


async def retention(admin, buyer, db, group, cli):
    args = await register(admin)
    for _ in range(2):
        await connect(buyer, *args, ["user_get_profile"])
    old, active = (await buyer.api("me/mcp"))["connections"]
    path = "me/mcp/revoked"
    await buyer.api("me/mcp/"+old["id"], method="DELETE", status=204)
    assert await buyer.api(path, method="DELETE") == dict(removed=0)
    db.execute("UPDATE mcp_grants SET revoked_at=now()-interval '2 years' WHERE id=%s", (old["id"],))
    assert await admin.api(path, method="DELETE") == dict(removed=0)
    assert await buyer.api(path, method="DELETE") == dict(removed=1)
    assert (await buyer.api("me/mcp"))["connections"] == [active]
    assert db.execute("SELECT action FROM audit WHERE subject=%s AND action IN ('mcp_revoke','mcp_purge') ORDER BY id",
                      (old["id"],)).fetchall() == [("mcp_revoke",), ("mcp_purge",)]
    db.execute("INSERT INTO ingress_minutes VALUES(now()-interval '2 years',2,0,0,0),(now(),1,0,0,0)")
    assert cli("cleanup-ingress") == dict(applied=False, buckets=1)
    assert cli("cleanup-ingress", "--apply") == dict(applied=True, buckets=1)
    assert cli("cleanup-ingress") == dict(applied=False, buckets=0)
    assert db.execute("SELECT count(*) FROM ingress_minutes").fetchone()[0] >= 1
    assert cli("profit-preview", group) == await admin.api("admin/groups/"+group+"/costs")


async def main():
    mock = Specialist()
    server = web.Application()
    server.router.add_route("*", "/{path:.*}", mock.answer)
    runner = web.AppRunner(server, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, mock.port).start()
    tools = {}

    def prepare(binary, env, db):
        tools["cli"] = lambda *args: json.loads(subprocess.check_output([binary, *args], env=env, timeout=15))
        path = Path(env["NEXTAPI_INTEGRATIONS"])
        source = path.read_text()
        config = json.loads(source)
        config["openai_bridge"]["executable"] = "unexpected"
        path.write_text(json.dumps(config))
        result = subprocess.run([binary, "serve"], env=env, capture_output=True, timeout=10)
        assert result.returncode and b"invalid integration configuration" in result.stderr
        path.write_text(source)
        return binary

    try:
        with instance(mock, before_serve=prepare) as (origin, users, db, _):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin, buyer = Console(client, origin), Console(client, origin)
                content = await buyer.api("public/content")
                doc, = content["documents"]
                assert doc["id"] == "start" and doc["has_image"] and "png" not in doc
                for name, status in (("start", 200), ("draft", 404), ("missing", 404)):
                    async with client.get(origin+"/api/v2/public/documents/"+name+"/image") as res:
                        assert res.status == status
                        if status == 200:
                            assert res.content_type == "image/png" and (await res.read())[:33] == png()[:33]
                assert not db.execute("SELECT FROM calls").fetchall()
                await admin.login(users[0])
                user = await buyer.login(users[1])
                await admin.api("admin/adjustments", dict(owner_id=user, reason="specialists",
                                change=dict(currency="USD", amount="5")), status=201)
                await inference(mock, admin, buyer, user, db)
                group = await authorization(mock, admin, buyer, user, db)
                await retention(admin, buyer, db, group, tools["cli"])
    finally:
        await runner.cleanup()


if __name__ == "__main__":
    asyncio.run(main())
