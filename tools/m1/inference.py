"""Exercise the production binary, with disposable OAuth applications and upstream HTTP."""
import asyncio
import gzip
import json
import os
import signal
from decimal import Decimal

import aiohttp
from aiohttp import web

from integrations import Providers, authorize, instance, random
from lab import HOST
from verify import Console


class Upstream(Providers):
    legacy_beta = None
    paths = {"openai": "/v1/chat/completions", "gemini": "/v1beta/openai/chat/completions",
             "claude": "/v1/messages"}

    def config(self, origin):
        config = super().config(origin)
        for platform in self.paths:
            config["oauth"][platform]["models"] = {"public": dict(upstream="internal", context_tokens=64)}
        config["oauth"]["openai"]["models"]["native"] = dict(
            upstream="internal", context_tokens=64, operations=["responses"], pinned=True)
        config["oauth"]["openai"]["models"]["public"]["operations"] = ["chat","responses","embeddings"]
        config["oauth"]["gemini"]["models"]["public"]["operations"] = ["chat","responses","generateContent"]
        if self.legacy_beta:
            config["oauth"]["claude"]["anthropic_beta"] = self.legacy_beta
        self.sent = []
        self.inflight = asyncio.Queue()
        self.finish = {name: asyncio.Event() for name in ("drain", "stall")}
        return config

    async def answer(self, request):
        if request.path in (*self.paths.values(), "/v1/responses", "/v1/messages/count_tokens",
                            "/v1/responses/input_tokens") or request.path.startswith("/v1beta/models/"):
            assert request.headers.getall("User-Agent") == ["NextAPI"]
            if not request.path.endswith(("count_tokens", "input_tokens", "countTokens")):
                stream = (await request.json()).get("stream") or request.query.get("alt") == "sse"
                assert request.headers["Accept"] == ("text/event-stream" if stream else "application/json")
        if request.path.startswith("/v1/messages") and self.legacy_beta:
            assert request.headers.getall("anthropic-beta") == [self.legacy_beta]
        if request.path == "/v1/embeddings":
            assert request.headers["Authorization"].split()[-1] == self.access
            assert await request.json() == dict(model="internal",input=["one","two"],encoding_format="float",dimensions=2)
            rows = [dict(object="embedding", index=i, embedding=[i, 1]) for i in (1,0)]
            return web.json_response(dict(object="list",model="internal",data=rows,usage=dict(prompt_tokens=4,total_tokens=4)))
        if request.path.startswith("/v1beta/models/internal:"):
            assert request.headers["Authorization"].split()[-1] == self.access
            assert await request.json() == dict(contents=[dict(parts=[dict(text="hello")])])
            action = request.path.split(":")[-1]
            if action=="countTokens":
                return web.json_response(dict(totalTokens=3))
            candidate = dict(index=0, content=dict(role="model",parts=[dict(text="ok")]))
            partial = json.dumps(dict(modelVersion="internal",candidates=[candidate]))
            reply = dict(modelVersion="internal", candidates=[dict(candidate,finishReason="STOP")],
                         usageMetadata=dict(promptTokenCount=3,candidatesTokenCount=2,totalTokenCount=5))
            if action=="generateContent":
                return web.json_response(reply)
            assert action=="streamGenerateContent" and request.query["alt"]=="sse"
            return web.Response(text=f"data: {partial}\n\ndata: {json.dumps(reply)}\n\n",content_type="text/event-stream")
        if request.path == "/v1/responses/input_tokens":
            assert request.headers["Authorization"].split()[-1] == self.access
            data = await request.json()
            assert data == dict(model="internal", input=[dict(role="user", content="hello")])
            return web.json_response(dict(object="response.input_tokens", input_tokens=6))
        if request.path == "/v1/messages/count_tokens":
            assert request.headers["Authorization"].split()[-1] == self.access
            data = await request.json()
            assert set(data) == {"model", "messages"} and data["model"] == "internal"
            return web.json_response(dict(input_tokens=6))
        if request.path != "/v1/responses" and request.path not in self.paths.values():
            return await super().answer(request)
        self.sent.append(request.path)
        assert request.headers["Authorization"].split()[-1] == self.access
        assert all(name not in request.headers for name in ("x-api-key", "cookie", "x-simulation-account"))
        data = await request.json()
        assert data["model"] == "internal"
        if request.path == "/v1/responses":
            return self.responses(data)
        prompt = data["messages"][0]["content"]
        if prompt in ("drain", "stall"):
            self.inflight.put_nowait(prompt)
            await asyncio.wait_for(self.finish[prompt].wait(), 25)
        if prompt == "limited":
            return web.Response(status=429, headers={"Retry-After": "7"}, text=self.subject)
        if prompt == "redirect":
            raise web.HTTPTemporaryRedirect(location=self.base+"/v1/messages")
        if request.path == "/v1/messages":
            assert request.headers["anthropic-version"] == "2023-06-01" and data["max_tokens"] == 16
            if data["stream"]:
                start = dict(id=random(), type="message", model="internal", role="assistant", content=[],
                             usage=dict(input_tokens=4, cache_read_input_tokens=2, output_tokens=0))
                events = [dict(type="message_start", message=start),
                          dict(type="content_block_start", index=0, content_block=dict(type="text", text="")),
                          dict(type="content_block_delta", index=0, delta=dict(type="text_delta", text="ok")),
                          dict(type="content_block_stop", index=0),
                          dict(type="message_delta", delta=dict(stop_reason="end_turn"), usage=dict(output_tokens=2)),
                          dict(type="message_stop")]
                text = "".join(f'event: {e["type"]}\ndata: {json.dumps(e)}\n\n' for e in events)
                return web.Response(text=text, content_type="text/event-stream")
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

    def responses(self, data):
        assert set(data) == {"model", "input", "stream", "instructions", "store", "max_output_tokens"}
        assert not data["store"] and data["max_output_tokens"] == 16 and data["instructions"] == "brief"
        prompt = data["input"][0]["content"]
        base = dict(id=random(), model="internal", object="response", created_at=1, metadata=dict(private=self.subject))
        message = dict(id=random(), role="assistant", type="message")
        part = dict(type="output_text", text="你好", annotations=[])
        item = dict(message, content=[part], status="completed")
        usage = dict(input_tokens=6, output_tokens=2, total_tokens=8,
                     input_tokens_details=dict(cached_tokens=2), output_tokens_details=dict(reasoning_tokens=1))
        final = dict(base, output=[item], usage=usage, status="completed", service_tier="default")
        if not data["stream"]:
            return web.json_response(final)
        location = dict(item_id=item["id"], output_index=0, content_index=0)
        events = [
            ("created", dict(response=dict(base, output=[], status="in_progress"))),
            ("output_item.added", dict(output_index=0, item=dict(message, content=[], status="in_progress"))),
            ("content_part.added", dict(location, part=dict(part, text=""))),
            ("output_text.delta", dict(location, delta=part["text"])),
            ("output_text.done", dict(location, text=part["text"])),
            ("content_part.done", dict(location, part=part)),
            ("output_item.done", dict(output_index=0, item=item)),
        ]
        if prompt != "cut":
            events.append(("completed", dict(response=final)))
        content = ""
        for i, (name, body) in enumerate(events):
            frame = dict(body, type="response."+name, sequence_number=i)
            content += f"event: response.{name}\ndata: {json.dumps(frame)}\n\n"
        return web.Response(text=content, content_type="text/event-stream")


async def native(upstream, client, base, headers, db):
    url = base+"responses"
    count = db.execute("SELECT count(*) FROM calls").fetchone()
    async with client.post(url+"/input_tokens", headers=headers, json=dict(model="native", input="hello")) as response:
        assert await response.json() == dict(object="response.input_tokens", input_tokens=6)
    assert db.execute("SELECT count(*) FROM calls").fetchone() == count
    body = dict(model="native", input="hello", instructions="brief", max_output_tokens=16, store=False)
    before = len(upstream.sent)
    async with client.post(base+"chat/completions", headers=headers,
                           json=dict(model="native", messages=[dict(role="user", content="hello")])) as response:
        assert response.status == 422
    for invalid in (dict(body, store=True), dict(body, input="bad"+chr(0))):
        async with client.post(url, headers=headers, json=invalid) as response:
            assert response.status == 400
    assert len(upstream.sent) == before
    for stream in (False, True):
        async with client.post(url, headers=headers, json=dict(body, stream=stream)) as response:
            assert response.status == 200
            raw = await response.text()
            assert "internal" not in raw and upstream.subject not in raw
            if stream:
                frames = [json.loads(line[6:]) for line in raw.splitlines() if line.startswith("data: ")]
                assert [e["sequence_number"] for e in frames] == list(range(8))
                assert frames[-1]["type"] == "response.completed" and frames[3]["delta"] == "你好"
                result = frames[-1]["response"]
            else:
                result = json.loads(raw)
            assert result["model"] == "native" and result["id"] == response.headers["x-call-id"]
            assert result["output"][0]["id"] == result["id"]+".0"
    async with client.ws_connect(base.removesuffix("v1/")+"backend-api/codex/responses", headers=headers) as ws:
        await ws.send_json(dict(type="response.create", event_id=random(), response=body))
        frames = [await ws.receive_json(timeout=5) for _ in range(8)]
        assert frames[-1]["response"]["model"] == "native"
    assert db.execute("""SELECT count(*) FROM observations WHERE input_units=6 AND cached_input=2
                         AND service_tier='default'""").fetchone() == (3,)
    async with client.post(base.removesuffix("v1/")+"responses", headers=headers, json=dict(body, stream=True, input="cut")) as response:
        assert response.status == 200
        try:
            await response.read()
        except aiohttp.ClientPayloadError:
            pass
        else:
            raise AssertionError("a missing Responses terminal must not settle")
    assert upstream.sent[before:] == ["/v1/responses"]*4


async def provision(admin, buyer, platform):
    user = (await buyer.api("me"))["id"]
    models = ["native", "public"] if platform == "openai" else ["public"]
    group = (await admin.api("admin/groups", dict(name=platform, platform=platform, models=models+["absent"],
                             member_ids=[user], mixed=False), status=201))["id"]
    account = (await admin.api("admin/accounts", dict(name=platform, platform=platform, access_mode="oauth",
                           group_ids=[group], capacity=1, enabled=True, cost_multiplier="1"), status=201))["id"]
    price = dict(group_id=group, model="public", model_basis="requested", source="explicit", dimension="total_tokens",
                 unit="token", denominator="1", price=dict(amount="1", currency="USD"), units_from="0",
                 multipliers=[], timezone="UTC", to="2100-01-01T00:00:00Z")
    price["from"] = "2020-01-01T00:00:00Z"
    for model in models:
        await admin.api("admin/prices", dict(price, model=model), status=201)
    return user, group, account, models, await buyer.key(group)


async def check(upstream, admin, buyer, db, platform):
    user, group, account, models, grant = await provision(admin, buyer, platform)
    headers = {"x-api-key": grant["delivery"]}
    base = buyer.origin + "/v1/"
    endpoint = base+("messages" if platform == "claude" else "chat/completions")
    client = buyer.client
    if platform == "gemini":
        await admin.api("admin/limits", dict(scope_kind="invocation", scope_id=grant["identity"]["id"],
                        period="day", ceiling=dict(amount="500", currency="USD")), status=201)
        prior = db.execute("SELECT count(*) FROM quota_windows").fetchone()
        async with client.get(base+"usage", headers=headers) as response:
            assert response.status == 200, response.status
            data = await response.json()
            limit, = data["limits"]
            assert data["settled_calls"] == 0 and Decimal(limit["remaining"]) == 500 and limit["ends_at"]
        assert db.execute("SELECT count(*) FROM quota_windows").fetchone() == prior
    path = "admin/accounts/"+account
    body = dict(model="public", max_tokens=16, messages=[dict(role="user", content="hello")])
    before = len(upstream.sent)
    async with client.get(base+"models", headers=headers) as response:
        assert (await response.json())["data"] == []
    await authorize(upstream, admin, platform, "account", account=account)
    assert (await admin.api(path+"/health", {}))["status"] == "healthy"
    async with client.get(base+"models", headers=headers) as response:
        assert [item["id"] for item in (await response.json())["data"]] == models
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
        before_count=len(upstream.sent)
        async with client.post(endpoint+"/count_tokens",headers={**headers,"x-nextapi-count":"local"},
                               json=dict(model="public",messages=body["messages"])) as response:
            estimate=await response.json()
            assert estimate["estimated"] and estimate["input_tokens"]>0
        assert len(upstream.sent)==before_count
        async with client.post(endpoint+"/count_tokens", headers=headers,
                               json=dict(model="public", messages=body["messages"])) as response:
            assert response.status == 200 and await response.json() == {"input_tokens": 6}, response.status
        async with client.post(endpoint+"/count_tokens", headers=headers, json=dict(model="public", messages=[])) as response:
            assert response.status == 400
        assert db.execute("SELECT count(*) FROM calls").fetchone() == count
    if platform == "openai":
        key = "keys/" + grant["identity"]["id"]
        await buyer.api(key, dict(address_policy=["127.0.0.1/8"]), rev="1", method="PATCH", status=400)
        async with client.ws_connect(base+"responses",headers=headers) as socket:
            locked = await buyer.api(key, dict(address_policy=["192.0.2.0/24"]), rev="1", method="PATCH")
            await socket.send_json(dict(type="response.create",event_id=random(),response=dict(model="native",input="hello")))
            assert (await socket.receive_json(timeout=5))["error"]["code"]=="unauthenticated"
        for suffix in ("models", "usage", "models/public"):
            async with client.get(base+suffix, headers={**headers, "If-None-Match": etag,
                                                      "X-Real-IP": "192.0.2.1"}) as res:
                assert res.status == 401
        async with client.post(endpoint, headers=headers, json=body) as res:
            assert res.status == 401
        opened = await buyer.api(key, dict(address_policy=[HOST, "::1"]), rev=locked["revision"], method="PATCH")
        assert opened["address_policy"] == [HOST+"/32", "::1/128"]
        async with client.get(base+"models", headers=headers) as res:
            assert res.status == 200
        compressed = {**headers, "Content-Encoding": "gzip", "Content-Type": "application/json"}
        async with client.post(endpoint, headers=compressed, data=gzip.compress(b" " * 262145)) as res:
            assert res.status == 413
        packed = gzip.compress(json.dumps(dict(body, model="absent")).encode())
        async def fragments():
            for offset in range(0, len(packed), 7):
                yield packed[offset:offset+7]
        async with client.post(endpoint, headers=compressed, data=fragments()) as res:
            assert res.status == 422
        for extra, modified, expected in [
            ({"Origin": "https://other.invalid"}, body, 403),
            ({"Content-Encoding": "gzip"}, body, 400),
            ({"Content-Encoding": "br"}, body, 415),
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
        async with client.post(base+"embeddings", headers=headers, json=dict(model="public",input=[])) as response:
            assert response.status==400
        async with client.post(base+"embeddings",headers=headers,json=dict(model="public",input=["one","two"],dimensions=2)) as response:
            assert response.status==200, response.status
            result=await response.json()
            assert result["model"]=="public" and [r["embedding"][0] for r in result["data"]]==[0,1]
        for prompt, status in [("redirect", 502), ("conflict", 502), ("cut", 200), ("limited", 429)]:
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
        state = await admin.api(path+"/authorization")
        assert [(p["model"], p["reason"]) for p in state["pauses"]] == [("public", "limited")]
        async with client.get(buyer.origin+"/models/public", headers=headers) as response:
            assert response.status == 404
        async with client.get(buyer.origin+"/backend-api/codex/models", headers=headers) as response:
            catalog=await response.json()
            assert [item["id"] for item in catalog["data"]] == catalog["pinned"] == ["native"]
            assert catalog["version"]==1
        async with client.get(buyer.origin+"/backend-api/codex/models", headers={**headers,"x-codex-catalog-version":"unknown"}) as response:
            assert response.status==400
        async with client.post(endpoint, headers=headers, json=body) as response:
            assert response.status == 422
        assert len(upstream.sent) == before + 6
        await native(upstream, client, base, headers, db)
    if platform == "gemini":
        gemini = buyer.origin+"/v1beta/models"
        native_headers = {"x-goog-api-key":grant["delivery"]}
        async with client.get(gemini,headers=native_headers) as r:
            assert [m["name"] for m in (await r.json())["models"]]==["models/public"]
        async with client.get(gemini+"/public", headers=native_headers) as r:
            assert (await r.json())["name"] == "models/public"
        async with client.get(gemini+"/absent", headers=native_headers) as r:
            assert r.status == 404
        data = dict(contents=[dict(parts=[dict(text="hello")])])
        for action, expected in [("wrong",404),("countTokens",200),("generateContent",200),("streamGenerateContent?alt=sse",200)]:
            async with client.post(gemini+"/public:"+action,headers=native_headers,json=data) as r:
                assert r.status==expected, (action,r.status)
                if action=="countTokens":
                    assert await r.json()=={"totalTokens":3}
                if "GenerateContent" in action:
                    raw=await r.text()
                    assert raw.count("data: ")==2 and "internal" not in raw and "STOP" in raw
                if action=="generateContent":
                    assert (await r.json())["modelVersion"]=="public"
        other = await buyer.api("keys", dict(label="budget", group_ids=[group], address_policy=[],
                                quota=dict(amount="50", currency="USD")), status=201)
        other_headers = {"x-api-key": other["delivery"]}
        async with client.get(base+"usage", headers=other_headers) as response:
            usage = await response.json()
            limit, = usage["limits"]
            assert usage["settled_calls"] == 0 and limit["period"] == "charge"
            assert Decimal(limit["remaining"]) == 50 and limit["ends_at"] is None
        async with client.get(base+"usage", params={"grant_id": grant["identity"]["id"]}, headers=other_headers) as response:
            assert response.status == 400
        await buyer.api("keys/"+other["identity"]["id"], method="DELETE", rev="1", status=204)
        async with client.get(base+"usage", headers=other_headers) as response:
            assert response.status == 401
    if platform in ("gemini", "claude"):
        async with client.post(endpoint, headers=headers, json=dict(body, stream=True)) as response:
            text = await response.text()
            assert response.status == 200 and ("message_stop" if platform == "claude" else "[DONE]") in text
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
    return account, headers


async def shutdown(upstream, admin, buyer, db, pid, credentials):
    client, origin = admin.client, admin.origin
    pending = []
    for (platform, (account, headers)), prompt in zip(credentials.items(), upstream.finish, strict=True):
        db.execute("UPDATE accounts SET enabled=true WHERE id=%s", (account,))
        await authorize(upstream, admin, platform, "account", account=account)
        assert (await admin.api("admin/accounts/"+account+"/health", {}))["status"] == "healthy"
        body = dict(model="public", max_tokens=16, messages=[dict(role="user", content=prompt)])
        pending.append(asyncio.create_task(client.post(origin+"/v1/chat/completions", headers=headers, json=body)))
        assert await asyncio.wait_for(upstream.inflight.get(), 5) == prompt

    async with client.get(origin+"/v1/usage", headers=credentials["gemini"][1]) as response:
        data = await response.json()
        limit, = data["limits"]
        assert data["settled_calls"] == 4 and Decimal(data["amount"]) == 26
        assert [Decimal(limit[field]) for field in ("used", "held", "remaining")] == [26, 64, 410]
    async with client.ws_connect(origin+"/v1/responses", headers=headers) as socket:
        # Revocation stops new calls. Both the delivered call and the interrupted call keep their ledger.
        active = db.execute("""SELECT c.id,g.id,g.revision FROM calls c JOIN grants g ON g.id=c.grant_id
                             WHERE c.state='running'""").fetchall()
        assert len(active) == 2
        for account, _ in credentials.values():
            path = "admin/accounts/"+account
            current = await admin.api(path)
            disabled = await admin.api(path, dict(enabled=False), method="PATCH", rev=current["revision"])
            assert not disabled["enabled"]
            await admin.api(path+"/authorization", method="DELETE", status=204)
        for _, grant, revision in active:
            await buyer.api("keys/"+str(grant), method="DELETE", rev=str(revision), status=204)
        async with client.get(origin+"/v1/usage", headers=headers) as response:
            assert response.status == 401
        for _ in range(31):
            async with client.get(origin+"/v1/models", headers={"x-real-ip": random()}) as response:
                if response.status == 429:
                    break
                assert response.status == 401
        else:
            raise AssertionError("invalid grants were not rate limited")
        try:
            os.kill(pid, signal.SIGTERM)
            close = await socket.receive(timeout=5)
            assert close.type == aiohttp.WSMsgType.CLOSE and close.data == 1001
            try:
                async with client.get(origin+"/health/ready") as response:
                    assert response.status == 503
            except aiohttp.ClientConnectionError:
                pass  # The listener can already be closed.
            upstream.finish["drain"].set()
            async with await asyncio.wait_for(pending[0], 5) as done:
                assert done.status == 200 and (await done.json())["model"] == "public"
            async with await asyncio.wait_for(pending[1], 20) as stalled:
                assert stalled.status == 502
            assert db.execute("SELECT count(*),sum(amount) FROM calls WHERE state='settled'").fetchone() == (13,94)
            assert db.execute("""SELECT c.state,g.revoked FROM calls c JOIN grants g ON g.id=c.grant_id
                                WHERE c.id=ANY(%s) ORDER BY c.state""", ([x[0] for x in active],)).fetchall() == [
                                    ("review", True), ("settled", True)]
            assert db.execute("SELECT count(*) FROM calls c JOIN attempts a ON a.call_id=c.id "
                              "WHERE c.state='review' AND a.cause='shutdown'").fetchone() == (1,)
        finally:
            for event in upstream.finish.values():
                event.set()


async def exercise():
    upstream = Upstream()
    upstream.legacy_beta = "history"
    server = web.Application()
    server.router.add_route("*", "/{path:.*}", upstream.answer)
    runner = web.AppRunner(server, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, upstream.port).start()
    try:
        with instance(upstream) as (origin, users, db, pid):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin, buyer = Console(client, origin), Console(client, origin)
                await admin.login(users[0])
                await buyer.login(users[1])
                credentials = {}
                for platform in upstream.paths:
                    result = await check(upstream, admin, buyer, db, platform)
                    if platform != "claude":
                        credentials[platform] = result
                assert db.execute("SELECT count(*),sum(amount) FROM calls WHERE state='settled'").fetchone() == (12,86)
                assert db.execute("SELECT count(*) FROM calls WHERE state='review'").fetchone() == (4,)
                for console,expected in ((admin,0),(buyer,12)):
                    data=await console.api("me/overview")
                    total, = (row for row in data["usage"] if not row.get("day") and not row.get("model"))
                    assert total["settled"]==expected
                stats = await admin.api("admin/overview")
                assert sum(int(row["tokens"]) for row in stats["accounts"])==86
                await shutdown(upstream, admin, buyer, db, pid, credentials)
    finally:
        await runner.cleanup()


if __name__ == "__main__":
    asyncio.run(exercise())
    print("Inference, discovery, stream and settlement checks passed")
