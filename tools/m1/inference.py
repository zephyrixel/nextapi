"""Exercise the production binary, with disposable OAuth applications and upstream HTTP."""
import asyncio
import json

import aiohttp
from aiohttp import web

from integrations import Providers, authorize, instance, random
from lab import HOST
from verify import Console


class Upstream(Providers):
    paths = {"openai": "/v1/chat/completions", "gemini": "/v1beta/openai/chat/completions",
             "claude": "/v1/messages"}

    def config(self, origin):
        config = super().config(origin)
        for platform in self.paths:
            config["oauth"][platform]["models"] = {"public": dict(upstream="internal", context_tokens=64)}
        self.sent = []
        return config

    async def answer(self, request):
        if request.path == "/v1/messages/count_tokens":
            assert request.headers["Authorization"].split()[-1] == self.access
            data = await request.json()
            assert set(data) == {"model", "messages"} and data["model"] == "internal"
            return web.json_response(dict(input_tokens=6))
        if request.path not in self.paths.values():
            return await super().answer(request)
        self.sent.append(request.path)
        assert request.headers["Authorization"].split()[-1] == self.access
        assert all(name not in request.headers for name in ("x-api-key", "cookie", "x-simulation-account"))
        data = await request.json()
        assert data["model"] == "internal"
        prompt = data["messages"][0]["content"]
        if prompt == "limited":
            return web.Response(status=429, headers={"Retry-After": "7"}, text=self.subject)
        if prompt == "redirect":
            raise web.HTTPTemporaryRedirect(location=self.base+"/v1/messages")
        if request.path == "/v1/messages":
            assert request.headers["anthropic-version"] and data["max_tokens"] == 16
            return web.json_response(dict(id=random(), type="message", model="internal", role="assistant",
                content=[dict(type="text", text="ok")], stop_reason="end_turn",
                usage=dict(input_tokens=4, cache_read_input_tokens=2, output_tokens=2)))
        assert data["max_tokens" if request.path.startswith("/v1beta/") else "max_completion_tokens"] == 16
        base = dict(id=random(), model="internal", created=1)
        usage = dict(prompt_tokens=6, completion_tokens=2, total_tokens=8, prompt_tokens_details=dict(cached_tokens=2))
        if data["stream"]:
            assert data["stream_options"] == {"include_usage": True}
            base["object"] = "chat.completion.chunk"
            frames = [dict(base, choices=[dict(index=0, delta=dict(role="assistant", content="ok"))]),
                      dict(base, choices=[dict(index=0, delta={}, finish_reason="stop")]),
                      dict(base, choices=[], usage=usage)]
            content = "".join("data: "+json.dumps(event)+"\n\n" for event in frames)
            if prompt != "cut":
                content += "data: [DONE]\n\n"
            return web.Response(text=content, content_type="text/event-stream")
        message = dict(role="assistant", content="ok", refusal=None, annotations=[])
        if prompt == "conflict":
            base["model"] = "other"
        return web.json_response(dict(base, object="chat.completion", usage=usage,
                                      choices=[dict(index=0, message=message, finish_reason="stop")]))


async def check(upstream, admin, buyer, db, platform):
    user = (await buyer.api("me"))["id"]
    group = (await admin.api("admin/groups", dict(name=platform, platform=platform, models=["public", "absent"],
                             member_ids=[user], mixed=False), status=201))["id"]
    account = (await admin.api("admin/accounts", dict(name=platform, platform=platform, access_mode="oauth",
                           group_ids=[group], capacity=1, enabled=True, cost_multiplier="1"), status=201))["id"]
    price = dict(group_id=group, model="public", model_basis="requested", source="explicit", dimension="total_tokens",
                 unit="token", denominator="1", price=dict(amount="1", currency="USD"), units_from="0",
                 multipliers=[], timezone="UTC", to="2100-01-01T00:00:00Z")
    price["from"] = "2020-01-01T00:00:00Z"
    await admin.api("admin/prices", price, status=201)
    grant = await buyer.key(group)
    headers = {"x-api-key": grant["delivery"]}
    base = buyer.origin + "/v1/"
    endpoint = base+("messages" if platform == "claude" else "chat/completions")
    client = buyer.client
    path = "admin/accounts/"+account
    body = dict(model="public", max_tokens=16, messages=[dict(role="user", content="hello")])
    before = len(upstream.sent)
    async with client.get(base+"models", headers=headers) as response:
        assert (await response.json())["data"] == []
    await authorize(upstream, admin, platform, "account", account=account)
    assert (await admin.api(path+"/health", {}))["status"] == "healthy"
    async with client.get(base+"models", headers=headers) as response:
        assert [item["id"] for item in (await response.json())["data"]] == ["public"]
        etag = response.headers["ETag"]
    async with client.get(base+"models", headers={**headers, "If-None-Match": etag}) as response:
        assert response.status == 304
    async with client.get(base+"models/public", headers=headers) as response:
        assert (await response.json())["id"] == "public"
    async with client.post(endpoint, headers=list(headers.items())*2, json=body) as response:
        assert response.status == 401
    async with client.post(endpoint, headers=headers, json=dict(body, model="absent")) as response:
        assert response.status == 422
    if platform == "claude":
        count = db.execute("SELECT count(*) FROM calls").fetchone()
        async with client.post(endpoint+"/count_tokens", headers=headers,
                               json=dict(model="public", messages=body["messages"])) as response:
            assert response.status == 200 and await response.json() == {"input_tokens": 6}, response.status
        assert db.execute("SELECT count(*) FROM calls").fetchone() == count
    if platform == "openai":
        for extra, modified, expected in [
            ({"Origin": "https://other.invalid"}, body, 403),
            ({"Content-Encoding": "gzip"}, body, 415),
            ({"anthropic-beta": "unknown"}, body, 422),
            ({}, dict(body, max_completion_tokens=16), 400),
            ({}, dict(body, max_tokens=65), 422),
            ({}, dict(body, messages=[dict(role="user", content="x"*262144)]), 413),
            ({}, body, 422),
        ]:
            async with client.post(endpoint, headers={**headers, **extra}, json=modified) as response:
                assert response.status == expected, (expected, response.status)
                assert response.headers["x-request-id"]
        assert db.execute("SELECT count(*) FROM calls").fetchone() == (0,)
        await admin.api("admin/adjustments", dict(owner_id=user, change=dict(currency="USD", amount="500"),
                                                  reason="inference"), status=201)
    assert len(upstream.sent) == before
    async with client.post(endpoint, headers=headers, json=body) as response:
        assert response.status == 200, (platform, response.status)
        assert (await response.json())["model"] == "public"
        assert upstream.sent[-1] == upstream.paths[platform]
    if platform == "openai":
        async with client.post(endpoint, headers=headers, json=dict(body, stream=True)) as response:
            content = await response.text()
            assert "internal" not in content and content.endswith("data: [DONE]\n\n")
        for prompt, status in [("limited", 429), ("redirect", 502), ("conflict", 502), ("cut", 200)]:
            body["messages"][0]["content"] = prompt
            async with client.post(endpoint, headers=headers, json=dict(body, stream=prompt == "cut")) as response:
                assert response.status == status, (prompt, response.status)
                if status == 429:
                    assert response.headers["Retry-After"] == "7"
                    assert (await response.json())["error"]["retry_after_ms"] == 7000
                elif prompt == "cut":
                    try:
                        await response.read()
                    except aiohttp.ClientPayloadError:
                        pass
                    else:
                        raise AssertionError("truncation became a successful stream")
        assert len(upstream.sent) == before + 6
    previous = db.execute("SELECT generation FROM account_authorizations WHERE account_id=%s", (account,)).fetchone()
    db.execute("UPDATE accounts SET enabled=false WHERE id=%s", (account,))
    assert db.execute("SELECT generation FROM account_authorizations WHERE account_id=%s", (account,)).fetchone() != previous
    async with client.get(base+"models/public", headers=headers) as response:
        assert response.status == 404
    await admin.api(path+"/authorization", method="DELETE", status=204)
    async with client.get(base+"models", headers={**headers,"If-None-Match":etag}) as response:
        assert response.status == 200 and (await response.json())["data"] == []
    async with client.post(endpoint, headers=headers, json=body) as response:
        assert response.status == 422


async def exercise():
    upstream = Upstream()
    server = web.Application()
    server.router.add_route("*", "/{path:.*}", upstream.answer)
    runner = web.AppRunner(server, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, upstream.port).start()
    try:
        with instance(upstream) as (origin, users, db):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin, buyer = Console(client, origin), Console(client, origin)
                await admin.login(users[0])
                await buyer.login(users[1])
                for platform in upstream.paths:
                    await check(upstream, admin, buyer, db, platform)
                assert db.execute("SELECT count(*),sum(amount) FROM calls WHERE state='settled'").fetchone() == (4,32)
                assert db.execute("SELECT count(*) FROM calls WHERE state='review'").fetchone() == (3,)
                for _ in range(31):
                    async with client.get(origin+"/v1/models", headers={"x-real-ip": random()}) as response:
                        if response.status == 429:
                            break
                        assert response.status == 401
                else:
                    raise AssertionError("invalid grants were not rate limited")
    finally:
        await runner.cleanup()


if __name__ == "__main__":
    asyncio.run(exercise())
    print("Inference, discovery, stream and settlement checks passed")
