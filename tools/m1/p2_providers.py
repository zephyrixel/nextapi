"""Provider profiles use the application directory, routing and billing paths."""
import asyncio
import base64
import struct
import json
from decimal import Decimal
from datetime import datetime, timedelta, timezone

import aiohttp
from aiohttp import web

from inference import Upstream
from p1 import png
from integrations import authorize, random


PROFILES = {
    "kimi": ("payg", "coding"), "zhipu": ("payg", "coding"), "deepseek": ("payg",),
    "minimax": ("payg", "coding"), "opencode_go": ("go", "zen"),
    "ollama_cloud": ("legacy", "credits"), "bedrock": (None,), "grok": (None,),
    "antigravity": (None,),
}


OBSERVATIONS = {
    "kimi-payg": (dict(data=dict(available_balance="17.20")), "CNY", "17.20"),
    "kimi-coding": (dict(usage=dict(limit=10, remaining=7)), "percent", "70"),
    "zhipu-coding": (dict(data=dict(limits=[dict(type="TOKENS_LIMIT", percentage=65)])), "percent", "35"),
    "minimax-coding": (dict(model_remains=[dict(model_name="general", current_interval_used_percent=14)]),
                       "percent", "86"),
    "ollama_cloud-legacy": (dict(session=dict(used_percent=13)), "percent", "87"),
    "ollama_cloud-credits": (dict(credits_remaining="2.50"), "credit", "2.50"),
    "opencode_go-go": (dict(session=dict(used_percent=15), weekly=dict(used_percent=25)), "percent", "75"),
    "opencode_go-zen": (dict(rolling=dict(used_percent=7)), "percent", "93"),
    "deepseek-payg": (None, None, None),
}


def profiles():
    for platform, modes in PROFILES.items():
        for mode in modes:
            yield platform, mode, platform+("-"+mode if mode else "")


class Gateway(Upstream):
    def config(self, origin):
        cfg = super().config(origin)
        cfg["proxies"] = dict(primary=dict(url=self.base, groups=[1]))
        cfg["protocol"] = dict(minimum="1.0.0", maximum="2.0.0", recommended="1.5.0", capabilities=["json"])
        providers = cfg["oauth"]
        self.corp = "north"
        providers["openai"]["models"]["public"]["operations"] += [
            "alpha_search", "proxy_search", "videos", "seedance", "voices", "video_read"]
        cfg["detectors"] = {
            name: dict(endpoint=self.base+"/scan/"+name, credential=random(), engine=name, models=["guard"],
                       images=name == "safety", questions={"topic": "topic"})
            for name in ("safety", "typesafe", "moderation")}
        self.jobs = {}
        self.inputs = {}
        providers["gemini"]["vertex"] = dict(project="demo", location="east", bucket="images", prefix="jobs")
        for mode in ("gemini_batch", "vertex_batch"):
            providers["gemini"]["models"][mode] = dict(upstream="picture", context_tokens=1, operations=[mode])
        self.voice = random()
        self.connector = random()
        providers["openai"]["search"] = dict(url=self.base+"/lookup", authorization=self.connector,
                                             groups=list(range(1, 256)), quota=1)
        for name in ("wechat_open", "wechat_official", "wechat_mobile", "dingtalk"):
            extra = dict(organizations=[self.corp], organization_fields=["title"]) if name == "dingtalk" else {}
            providers[name] = dict(providers["github"], platform=name, token_url=self.base+"/exchange/"+name,
                                   resource_url=self.base+"/identity/"+name, **extra)
        for platform, mode, name in profiles():
            ops = ["chat"]
            extra = {}
            if platform == "bedrock":
                ops, extra = ["messages"], dict(region="us-east-1")
            elif platform == "antigravity":
                ops, extra = ["generateContent", "messages"], dict(providers["gemini"], project="local", vertex=None)
            elif platform == "deepseek":
                ops = ["messages", "chat"]
            elif platform == "grok":
                ops += ["web_search", "x_search", "tts", "stt", "video", "realtime"]
            if name in OBSERVATIONS:
                extra["quota_url"] = self.base+"/observe/"+name
            model = dict(context_tokens=64, upstream="internal", operations=ops)
            providers[name] = dict(extra, platform=platform, mode=mode, api_url=self.base,
                                   resource_url=self.base+"/probe/"+name, models={name: model},
                                   direct=platform != "antigravity")
        providers["gemini"]["models"]["conversation"] = dict(
            upstream="internal", context_tokens=64, operations=["interactions", "cachedContents", "generateContent"])
        return cfg

    async def answer(self, request):
        path = request.path
        if path.startswith("/scan/"):
            body = await request.json()
            assert body["model"] == "guard"
            if path.endswith("moderation"):
                return web.json_response({}, status=503)
            if path.endswith("typesafe"):
                assert body["questions"]["topic"]["type"] == "noul"
                return web.json_response(dict(answers=dict(topic=dict(noul=0.125))))
            hit = "flag" in body["text"] or bool(body["image"])
            return web.json_response(dict(scores=dict(topic=0.75 if hit else 0.25)))
        if path.startswith("/exchange/"):
            if path.endswith("dingtalk"):
                return web.json_response(dict(accessToken=random(), corpId=self.corp))
            return web.json_response(dict(access_token=random(), openid=self.subject))
        if path.startswith("/identity/"):
            return web.json_response(dict(openid=self.subject, unionId=self.subject, nickname="Taylor",
                                         nick="Taylor", title="editor", jobNumber="omitted"))
        if path.startswith(("/upload/", "/download/", "/storage/v1/", "/v1/projects/", "/v1beta/batches/",
                            "/v1beta/files/", "/v1beta/models/picture:")):
            return await self.batch(request)
        if path == "/v1beta/models/internal:generateContent":
            assert (await request.json())["cachedContent"] == self.cache["name"]
            candidate = dict(index=0, content=dict(role="model", parts=[dict(text="ok")]), finishReason="STOP")
            return web.json_response(dict(modelVersion="internal", candidates=[candidate],
                                     usageMetadata=dict(promptTokenCount=3, candidatesTokenCount=2, totalTokenCount=5)))
        if path == "/v1beta/interactions":
            body = await request.json()
            if "previous_interaction_id" in body:
                assert body["previous_interaction_id"] == self.previous
            if body["input"] == "pending":
                return web.json_response(dict(status="in_progress", id=random()))
            self.previous = random()
            return web.json_response(dict(id=self.previous, model="internal", status="completed",
                                     outputs=[dict(type="text", text="ok")],
                                     usage=dict(total_input_tokens=3, total_output_tokens=2)))
        if path.startswith("/v1beta/cachedContents"):
            if request.method == "POST":
                self.cache = dict(name="cachedContents/"+random(), model="models/internal",
                                  expireTime=(datetime.now(timezone.utc)+timedelta(seconds=30)).isoformat(),
                                  usageMetadata=dict(totalTokenCount=2))
            else:
                assert path == "/v1beta/"+self.cache["name"]
                if request.method == "PATCH":
                    if self.pause:
                        self.pause = False
                        self.writing.set()
                        await asyncio.wait_for(self.resume.wait(), 5)
                    self.cache["expireTime"] = (await request.json())["expireTime"]
                if request.method == "DELETE":
                    return web.json_response({})
            return web.json_response(self.cache)
        if path == "/backend-api/codex/alpha/search":
            data = await request.json()
            assert data["model"] == "internal"
            return web.json_response(dict(model="internal", output=data["query"]))
        if path == "/lookup":
            assert request.headers["Authorization"] == self.connector
            if request.method == "GET":
                return web.json_response(dict(status="ok"))
            return web.json_response(dict(results=[dict(url="https://example.org/page")]))
        if path.startswith(("/v1/videos/", "/api/v3/contents/generations/tasks", "/v1/custom-voices")):
            return await self.media(request)
        if path == "/v1/realtime":
            ws = web.WebSocketResponse()
            await ws.prepare(request)
            frame = await ws.receive_json(timeout=5)
            assert frame["type"] == "input_audio_buffer.append"
            await ws.send_json(dict(type="response.audio.delta", delta=frame["audio"]))
            for _ in range(2):
                await ws.send_json(dict(type="response.done", response=dict(status="completed")))
            return ws
        if path == "/film":
            return web.Response(body=clip(), content_type="video/mp4")
        if path == "/v1/responses":
            data = await request.json()
            if "tools" not in data:
                attachment = data["input"][0]["content"][1]
                assert base64.b64decode(attachment["file_data"].split(",")[1]) == clip()
                return web.json_response(dict(status="completed", output=[dict(type="message")],
                                         usage=dict(input_tokens=3, output_tokens=2, total_tokens=5)))
            tool = data["tools"][0]["type"]
            if data["input"] == "reject":
                return web.json_response({}, status=400)
            if data["input"] == "mismatch":
                tool = "web_search"
            item = dict(type=tool+"_call", status="completed",
                        action=dict(sources=[dict(url="https://example.org/")]*2))
            return web.json_response(dict(status="completed", model="internal", output=[item]))
        if path == "/v1/tts":
            return web.Response(body=b"ID3"+bytes(512), content_type="audio/mpeg")
        if path == "/v1/stt":
            await request.read()
            return web.json_response(dict(duration=1, text="voice"))
        if path.startswith("/probe/"):
            assert request.headers.get("Authorization")
            return web.json_response(dict(ok=True))
        if path.startswith("/observe/"):
            value, _, _ = OBSERVATIONS[path.rsplit("/", 1)[-1]]
            return web.json_response(value, status=503 if value is None else 200)
        if path.endswith("/invoke"):
            assert "X-Amz-Date" in request.headers
            if "filtered" in await request.text():
                return web.json_response(dict(error=dict(code="guardrail_intervened")), status=403)
            return web.json_response(dict(id=random(), model="internal", role="assistant", type="message",
                                     content=[dict(type="text", text="ok")], stop_reason="end_turn",
                                     usage=dict(input_tokens=3, output_tokens=2)))
        if path == "/v1internal:countTokens":
            assert (await request.json())["request"]["model"] == "models/internal"
            return web.json_response(dict(totalTokens=3))
        if path == "/v1internal:generateContent":
            data = await request.json()
            assert data["project"] == "local" and data["model"] == "internal"
            candidate = dict(index=0, content=dict(role="model", parts=[dict(text="ok")]), finishReason="STOP")
            return web.json_response(dict(response=dict(modelVersion="internal", candidates=[candidate],
                                     usageMetadata=dict(promptTokenCount=3, candidatesTokenCount=2, totalTokenCount=5))))
        if path.endswith("/chat/completions") and request.headers.get("Authorization", "").split()[-1] != self.access:
            assert (await request.json())["model"] == "internal"
            message = dict(role="assistant", content="ok")
            return web.json_response(dict(id=random(), object="chat.completion", model="internal", created=1,
                                     usage=dict(prompt_tokens=3, completion_tokens=2, total_tokens=5),
                                     choices=[dict(index=0, message=message, finish_reason="stop")]))
        if path == "/v1/chat/completions":
            self.client_name = request.headers.get("x-client-name")
        return await super().answer(request)

    async def batch(self, request):
        path = request.path
        if request.method == "DELETE":
            return web.Response(status=204)
        if path.startswith("/upload/"):
            vertex = "storage" in path
            data = await request.read() if vertex else (await request.post())["file"].file.read()
            record = json.loads(data)
            key = record["key"]
            assert record["request"]["contents"][0]["parts"][0]["text"] == "paint"
            name = "jobs/"+key+"/input.jsonl" if vertex else "files/in"+key
            if vertex:
                assert request.query["name"] == name and request.query["ifGenerationMatch"] == "0"
            self.inputs[key] = name
            return web.json_response(dict(name=name))
        if request.method == "POST":
            data = await request.json()
            if "batch" in data:
                key = data["batch"]["displayName"]
                assert data["batch"]["inputConfig"]["fileName"] == self.inputs[key]
                return web.json_response(dict(name="batches/"+key))
            key = data["displayName"].removeprefix("image-")
            assert data["inputConfig"]["gcsSource"]["uris"] == ["gs://images/"+self.inputs[key]]
            return web.json_response(dict(name=path[4:]+"/"+key))
        if path.startswith(("/v1/projects/", "/v1beta/batches/")):
            key = path.split("/")[-1]
            assert key in self.inputs
            return web.json_response(dict(name=path.split("/", 2)[2], state="JOB_STATE_SUCCEEDED",
                                          dest=dict(fileName="files/out"+key)))
        if "prefix" in request.query:
            return web.json_response(dict(items=[dict(name=request.query["prefix"]+"part.jsonl")]))
        if path.startswith("/download/"):
            key = path.split("/out")[-1].split(":")[0]
        else:
            key = path.split("/jobs/")[1].split("/")[0]
        assert key in self.inputs
        part = dict(inlineData=dict(mimeType="image/png", data=base64.b64encode(png()).decode()))
        return web.json_response(dict(key=key, response=dict(candidates=[dict(content=dict(parts=[part]))])))

    async def media(self, request):
        path = request.path
        if path.startswith("/v1/custom-voices"):
            if request.method == "POST":
                assert (await request.post())["audio"].file.read().startswith(b"RIFF")
                return web.json_response(dict(voice_id=self.voice))
            assert path.split("/")[3] == self.voice
            if path.endswith("/audio"):
                return web.Response(body=b"ID3"+bytes(512), content_type="audio/mpeg")
            if request.method == "PATCH":
                assert (await request.json())["name"] == "Beta"
            return web.Response(status=204)
        ark = path.startswith("/api/v3/")
        if request.method == "POST":
            data = await request.json()
            assert data["model"] == "internal"
            if path.endswith(("/edits", "/extensions")):
                assert base64.b64decode(data["video"]["url"].split(",")[1]) == clip()
            key = random()
            self.jobs[key] = data["content"][0]["text"] if ark else data["prompt"]
            return web.json_response(dict(id=key) if ark else dict(request_id=key))
        prompt = self.jobs[path.split("/")[-1]]
        if request.method == "DELETE":
            assert prompt == "cancel"
            return web.Response(status=204)
        if prompt == "cancel":
            return web.json_response(dict(status="running"))
        if prompt == "refused":
            return web.json_response(dict(status="failed"))
        if prompt == "grok":
            return web.json_response(dict(status="done", video=dict(url="https://example.org/film", duration=2)))
        url = self.base+"/film"
        if ark:
            return web.json_response(dict(status="succeeded", content=dict(video_url=url),
                                          usage=dict(completion_tokens=7)))
        resolution = "480p" if prompt == "mismatch" else "720p"
        return web.json_response(dict(status="done", video=dict(url=url, resolution=resolution)))


async def price(admin, group, name, dimension="total_tokens", unit="token", factors=()):
    row = dict(group_id=group, model=name, model_basis="requested", source="explicit", dimension=dimension,
               unit=unit, denominator="1000" if unit in ("millisecond", "request") else "1",
               price=dict(amount="0.01", currency="USD"), units_from="0", multipliers=factors,
               timezone="UTC", to="2100-01-01T00:00:00Z")
    row["from"] = "2020-01-01T00:00:00Z"
    await admin.api("admin/prices", row, status=201)


async def provision(mock, admin, buyer, user, platform, name):
    group = (await admin.api("admin/groups", dict(name=name, platform=platform, models=[name, "absent"],
                             member_ids=[user], mixed=False), status=201))["id"]
    direct = platform not in ("antigravity", "gemini")
    account = (await admin.api("admin/accounts", dict(name=name, platform=platform,
                               access_mode="direct" if direct else "oauth", group_ids=[group], capacity=1,
                               enabled=True, cost_multiplier="1"), status=201))["id"]
    path = "admin/accounts/"+account
    if direct:
        material = dict(access_token=random(), expires_at=(datetime.now(timezone.utc)+timedelta(hours=1)).isoformat())
        if platform == "bedrock":
            material["aws_id"] = random().upper()
        await admin.api(path+"/authorization", dict(provider=name, material=material), method="PUT", status=204)
    else:
        await authorize(mock, admin, platform, "account", account=account)
    assert (await admin.api(path+"/health", {}))["status"] == "healthy"
    await price(admin, group, name)
    if platform == "grok":
        settings = dict(media=False, team="north", free_calls=5)
        await admin.api(path+"/grok", settings, method="PUT", status=204)
        state = await admin.api(path+"/grok")
        assert state["used"] == 0 and state["team"]
    grant = await buyer.key(group)
    return group, account, {"x-api-key": grant["delivery"]}


async def providers(mock, admin, buyer, user, db):
    for platform, mode, name in profiles():
        if platform == "grok":
            continue
        group, account, headers = await provision(mock, admin, buyer, user, platform, name)
        unit, value = db.execute("""SELECT quota_unit,quota_value FROM probe_samples
                                    WHERE account_id=%s ORDER BY sampled_at DESC LIMIT 1""", (account,)).fetchone()
        assert (unit, value) == OBSERVATIONS.get(name, (None, None, None))[1:], name
        async with buyer.client.get(buyer.origin+"/v1/models", headers=headers) as reply:
            assert reply.status == 200 and [row["id"] for row in (await reply.json())["data"]] == [name], name
        body = dict(model=name, max_tokens=16, messages=[dict(role="user", content="hello")])
        path = "/v1/chat/completions"
        if platform == "bedrock":
            path = "/v1/messages"
            blocked = dict(body, messages=[dict(role="user", content="filtered")])
            await post(buyer, headers, path, blocked, 403)
            assert db.execute("SELECT state FROM calls WHERE group_id=%s", (group,)).fetchone() == ("released",)
        if platform == "antigravity":
            message = await post(buyer, headers, "/antigravity/v1/messages", body)
            assert message["model"] == name and message["content"][0]["text"] == "ok"
            path = "/antigravity/v1beta/models/"+name+":generateContent"
            body = dict(contents=[dict(parts=[dict(text="hello")])])
            count = await post(buyer, headers, path.replace(":generateContent", ":countTokens"), body)
            assert count == dict(totalTokens=3)
            assert await post(buyer, headers, "/antigravity/v1/usage", None, method="GET")
            listing = await post(buyer, headers, "/antigravity/v1beta/models", None, method="GET")
            assert [row["name"] for row in listing["models"]] == ["models/"+name]
        async with buyer.client.post(buyer.origin+path, headers=headers, json=body) as response:
            assert response.status == 200, (name, response.status)
            assert name in await response.text(), name
        async with buyer.client.post(buyer.origin+"/v1/embeddings", headers=headers,
                                     json=dict(model=name, input="hello")) as rejected:
            assert rejected.status in (404, 422), (name, rejected.status)


async def post(buyer, headers, path, payload, expected=200, method="POST"):
    async with buyer.client.request(method, buyer.origin+path, headers=headers, json=payload) as res:
        assert res.status == expected, (res.status, expected)
        if res.status in (200, 202) and res.content_type == "application/json":
            return await res.json()


async def search(admin, buyer, group, grant, db):
    await price(admin, group, "public", "search_success", "request")
    headers = {"x-api-key": grant["delivery"]}
    query = dict(model="public", query="topic")
    path = "admin/search/openai/"+group
    await buyer.api(path, status=403)
    await admin.api("admin/search/openai/1000", status=403)
    assert (await admin.api(path, {}))["used"] == 0
    for prefix in ("", "/v1", "/backend-api/codex"):
        result = await post(buyer, headers, prefix+"/alpha/search", query)
        assert result == dict(model="public", output="topic")
    await post(buyer, headers, "/alpha/search", dict(query, query=" "), 502)
    await post(buyer, headers, "/v1/x_search", query, 422)
    await post(buyer, headers, "/antigravity/v1/messages", dict(model="public", max_tokens=16,
               messages=[dict(role="user", content="hello")]), 422)
    proxy = dict(query, connector=True)
    data = await post(buyer, headers, "/v1/web_search", proxy)
    assert data["provider"] == "connector" and len(data["results"]) == 1
    await post(buyer, headers, "/v1/web_search", proxy, 429)
    assert (await admin.api(path))["used"] == 1
    operation = random()
    assert (await admin.api(path, method="DELETE", operation=operation))["used"] == 0
    await post(buyer, headers, "/v1/web_search", proxy)
    assert (await admin.api(path, method="DELETE", operation=operation))["used"] == 1
    assert db.execute("""SELECT count(*),sum(units),sum(amount) FROM calls
                         WHERE group_id=%s AND dimension='search_success' AND state='settled'""",
                      (group,)).fetchone() == (5, 5, Decimal("0.00005"))


async def batches(mock, admin, buyer, user, db):
    for name in ("gemini_batch", "vertex_batch"):
        group, account, headers = await provision(mock, admin, buyer, user, "gemini", name)
        await price(admin, group, name, "images", "image")
        headers["idempotency-key"] = random()
        path = "/v1/images/generations"
        body = dict(model=name, prompt="paint")
        async with asyncio.timeout(18):
            job = await post(buyer, headers, path, body)
        assert base64.b64decode(job["data"][0]["b64_json"]).startswith(b"\x89PNG")
        assert db.execute("""SELECT c.state,c.units,f.input_name,j.account_id,j.protocol
                             FROM calls c JOIN batch_files f ON f.call_id=c.id JOIN image_jobs j USING(call_id)
                             WHERE c.id=%s""", (job["id"],)).fetchone() == (
                                 "settled", 1, mock.inputs[job["id"]], int(account), name)
        other = {"x-api-key": (await buyer.key(group))["delivery"]}
        await post(buyer, other, "/v1/images/tasks/"+job["id"]+"/content", None, 404, "GET")


async def objects(mock, admin, buyer, user, db):
    name = "conversation"
    group, account, headers = await provision(mock, admin, buyer, user, "gemini", name)
    await price(admin, group, name, "cache_storage", "token_second")
    other = {"x-api-key": (await buyer.key(group))["delivery"]}
    interact = "/v1beta/interactions"
    body = dict(model=name, input="hello")
    first = await post(buyer, headers, interact, body)
    assert first["id"] != mock.previous
    follow = dict(body, previous_interaction_id=first["id"])
    await post(buyer, other, interact, follow, 404)
    await post(buyer, headers, interact, dict(follow, model="absent"), 422)
    second = await post(buyer, headers, interact, follow)
    assert second["previous_interaction_id"] == first["id"]
    await post(buyer, headers, interact, dict(body, input="pending"), 502)
    assert db.execute("""SELECT count(*) FROM calls WHERE group_id=%s AND state='settled'""",
                      (group,)).fetchone() == (2,)
    cache = "/v1beta/cachedContents"
    payload = dict(model="models/"+name, contents=[dict(parts=[dict(text="memo")])], ttl="30s")
    created = await post(buyer, headers, cache, payload)
    assert created["name"] != mock.cache["name"]
    path = "/v1beta/"+created["name"]
    page = await post(buyer, headers, cache, None, method="GET")
    assert page["cachedContents"][0]["name"] == created["name"]
    await post(buyer, other, path, None, 404, "GET")
    assert (await post(buyer, headers, path, None, method="GET"))["name"] == created["name"]
    expiry = datetime.fromisoformat(created["expireTime"])+timedelta(seconds=30)
    model_path = "/v1beta/models/"+name+":generateContent"
    generate = dict(contents=payload["contents"], cachedContent=created["name"])
    await post(buyer, other, model_path, generate, 404)
    await post(buyer, headers, model_path, generate)
    mock.pause, mock.writing, mock.resume = True, asyncio.Event(), asyncio.Event()
    async with asyncio.TaskGroup() as tasks:
        tasks.create_task(post(buyer, headers, path, dict(expireTime=expiry.isoformat()), method="PATCH"))
        await asyncio.wait_for(mock.writing.wait(), 5)
        await post(buyer, headers, path, dict(ttl="40s"), 404, "PATCH")
        mock.resume.set()
    await post(buyer, headers, path, dict(ttl="20s"), method="PATCH")
    await post(buyer, headers, path, None, method="DELETE")
    await post(buyer, headers, path, None, 404, "GET")
    rows = db.execute("SELECT units FROM calls WHERE group_id=%s AND dimension='cache_storage' ORDER BY id", (group,))
    units = [row[0] for row in rows]
    assert units == [60, 0, 60, 0, 0]
    one, two = [await post(buyer, headers, cache, payload) for _ in range(2)]
    first_page = await post(buyer, headers, cache+"?pageSize=1", None, method="GET")
    assert first_page["cachedContents"][0]["name"] == two["name"]
    last_page = await post(buyer, headers, cache+"?pageToken="+first_page["nextPageToken"], None, method="GET")
    assert [r["name"] for r in last_page["cachedContents"]] == [one["name"]]
    await authorize(mock, admin, "gemini", "account", account=account)
    await post(buyer, headers, interact, dict(follow, previous_interaction_id=second["id"]), 404)
    await post(buyer, headers, "/v1beta/"+two["name"], None, 404, "GET")


def clip():
    def atom(kind, payload):
        return (8+len(payload)).to_bytes(4, "big")+kind+payload

    track = atom(b"trak", atom(b"mdia", atom(b"hdlr", bytes(8)+b"vide")))
    duration = atom(b"mvhd", bytes(12)+struct.pack(">II", 1000, 1400))
    return atom(b"ftyp", b"isom0000")+atom(b"moov", duration+track)+atom(b"mdat", b"frame")


async def staging(buyer, group, grant):
    data = clip()
    headers = {"x-api-key": grant["delivery"]}
    other = {"x-api-key": (await buyer.key(group))["delivery"]}
    for purpose, data, status in (("batch", data, 400), ("user_data", data[:-1], 400), ("user_data", data, 200)):
        form = aiohttp.FormData()
        form.add_field("purpose", purpose)
        form.add_field("file", data, filename="clip.mp4", content_type="video/mp4")
        async with buyer.client.post(buyer.origin+"/v1/files", data=form, headers={**headers, "idempotency-key": random()}) as res:
            assert res.status == status, (res.status, status)
            result = await res.json()
    path = "/files/"+result["id"]
    await post(buyer, other, path, None, 404, "GET")
    async with buyer.client.get(buyer.origin+path, headers=headers) as res:
        assert res.status == 200 and await res.read() == data
        assert "no-store" in res.headers["Cache-Control"]
    await post(buyer, other, path, None, 404, "DELETE")
    return result["id"], headers, other


async def multimedia(mock, admin, buyer, user, db):
    group, account, headers = await provision(mock, admin, buyer, user, "grok", "grok")
    for dim, unit in [("search_success", "request"), ("speech", "character"), ("audio", "millisecond"),
                      ("video", "millisecond"), ("realtime_audio", "millisecond")]:
        await price(admin, group, "grok", dim, unit)
    policy = "admin/accounts/"+account+"/grok"
    await buyer.api(policy, status=403)
    for kind in ("web_search", "x_search"):
        data = await post(buyer, headers, "/v1/"+kind, dict(model="grok", query="topic"))
        assert data["type"] == kind and len(data["results"]) == 1
    native = "/v1/responses"
    for kind in ("web_search", "x_search"):
        body = dict(model="grok", input="topic", tools=[dict(type=kind)])
        result = await post(buyer, headers, native, body)
        assert result["model"] == "grok" and result["output"][0]["type"] == kind+"_call"
    await post(buyer, headers, "/v1/x_search", dict(model="grok", query="topic", connector=True), 400)
    tts = dict(model="grok", voice_id="ara", text="one字")
    await post(buyer, headers, "/v1/tts", tts, 422)
    await admin.api(policy, dict(team="north", media=True, free_calls=6), method="PUT", status=204)
    async with buyer.client.post(buyer.origin+"/v1/tts", headers=headers, json=tts) as res:
        assert res.status == 200 and (await res.read()).startswith(b"ID3"), res.status
    form = aiohttp.FormData()
    form.add_field("model", "grok")
    form.add_field("file", b"voice", filename="clip.wav", content_type="audio/wav")
    async with buyer.client.post(buyer.origin+"/stt", headers=headers, data=form) as res:
        assert res.status == 200, (res.status,)
        assert (await res.json())["text"] == "voice"
    assert (await admin.api(policy))["used"] == 6
    await post(buyer, headers, native, body, 429)
    await admin.api(policy, dict(team="north", media=True, free_calls=5, reset=True), method="PUT", status=204)
    assert (await admin.api(policy))["used"] == 0
    async with buyer.client.ws_connect(buyer.origin+"/v1/realtime?model=grok", headers=headers) as ws:
        await ws.send_json(dict(type="input_audio_buffer.append", audio=base64.b64encode(bytes(26)).decode()))
        assert (await ws.receive_json(timeout=5))["type"] == "response.audio.delta"
        assert (await ws.receive_json(timeout=5))["type"] == "response.done"
    movie = dict(model="grok", prompt="grok", duration=2)
    assert (await post(buyer, headers, "/v1/videos/generations", movie))["video"]["duration"] == 2
    await post(buyer, headers, "/v1/videos/generations", dict(movie, prompt="refused"), 502)
    assert db.execute("""SELECT state FROM calls WHERE group_id=%s AND dimension='video'
                         ORDER BY id""", (group,)).fetchall() == [("settled",), ("released",)]
    await post(buyer, headers, "/v1/web_search", dict(model="grok", query="reject"), 502)
    await post(buyer, headers, native, dict(body, input="mismatch"), 502)
    assert db.execute("""SELECT dimension,sum(units) FROM calls WHERE group_id=%s AND state='settled'
                         GROUP BY dimension ORDER BY dimension""", (group,)).fetchall() == [
                             ("audio", 1000), ("realtime_audio", 2), ("search_success", 4),
                             ("speech", 4), ("video", 2000)]
    return account


async def voices(mock, buyer, group, grant):
    headers = {"x-api-key": grant["delivery"], "idempotency-key": random()}
    other = {"x-api-key": (await buyer.key(group))["delivery"]}
    path = "/v1/custom-voices"
    form = aiohttp.FormData()
    form.add_field("model", "public")
    form.add_field("name", "Alpha")
    wav = struct.pack("<4sI4s4sIHHIIHH4sI", b"RIFF", 16036, b"WAVE", b"fmt ", 16, 1, 1,
                      8000, 16000, 2, 16, b"data", 16000)+bytes(16000)
    form.add_field("file", wav, filename="voice.wav", content_type="audio/wav")
    async with buyer.client.post(buyer.origin+path, headers=headers, data=form) as res:
        assert res.status == 200, (res.status,)
        row = await res.json()
    assert row["state"] == "ready" and mock.voice not in str(row)
    assert await post(buyer, headers, path, None, method="GET") == [row]
    item = path+"/"+row["id"]
    await post(buyer, other, item, None, 404, "GET")
    assert await post(buyer, headers, item, None, method="GET") == row
    async with buyer.client.get(buyer.origin+item+"/audio", headers=headers) as res:
        assert res.status == 200 and (await res.read()).startswith(b"ID3")
    headers["idempotency-key"] = random()
    changed = await post(buyer, headers, item, dict(name="Beta"), method="PATCH")
    assert changed["name"] == "Beta" and int(changed["revision"]) > int(row["revision"])
    headers["idempotency-key"] = random()
    await post(buyer, headers, item, None, 204, "DELETE")
    assert await post(buyer, headers, path, None, method="GET") == []


async def videos(mock, admin, buyer, group, grant, db):
    file_id, headers, other = await staging(buyer, group, grant)
    await price(admin, group, "public", "video_720p", "second", ["1.5"])
    await price(admin, group, "public", "video_tokens", "token")
    parts = [dict(type="input_text", text="describe"), dict(type="input_video", file_id=file_id)]
    body = dict(model="public", input=[dict(role="user", content=parts)])
    read = "/backend-api/codex/responses"
    await post(buyer, other, read, body, 404)
    hdr = {**headers, "idempotency-key": random()}
    result = await post(buyer, hdr, read, body)
    assert result["model"] == "public" and result == await post(buyer, hdr, read, body)
    # Reserve the full context, then charge only the five tokens reported upstream.
    assert db.execute("""SELECT q.reserved,c.units,c.amount FROM calls c JOIN quotes q USING(id)
                         WHERE c.id=%s""", (result["id"],)).fetchone() == (Decimal("0.64"), 5, Decimal("0.05"))
    path = "/v1/videos"
    movie = dict(model="public", prompt="make", duration=2)
    await post(buyer, headers, path, dict(movie, duration=16), 400)
    ark = "/contents/generations/tasks"
    seed = dict(model="public", content=[dict(type="text", text="make")])
    await post(buyer, headers, ark, movie, 400)
    for endpoint, payload in [(path, movie), (path+"/edits", dict(movie, file_id=file_id)),
                              ("/videos/extensions", dict(movie, file_id=file_id)), (ark, seed)]:
        hdr = {**headers, "idempotency-key": random()}
        before = len(mock.jobs)
        job = await post(buyer, hdr, endpoint, payload, 202)
        key = job["id"]
        assert job["status"] == "running"
        assert (await post(buyer, hdr, endpoint, payload, 202))["id"] == key
        assert len(mock.jobs) == before+1
        status = ("/v3"+ark if endpoint == ark else "/videos/generations")+"/"+key
        await post(buyer, other, status, None, 404, "GET")
        async with asyncio.timeout(15):
            while (row := await post(buyer, headers, status, None, method="GET"))["status"] == "running":
                await asyncio.sleep(0.25)
        assert row["status"] == ("succeeded" if endpoint == ark else "done"), row["status"]
        url = row["content"]["video_url"] if endpoint == ark else row["video"]["url"]
        await post(buyer, other, url, None, 404, "GET")
        async with buyer.client.get(buyer.origin+url, headers=headers) as res:
            assert res.status == 200 and await res.read() == clip()
        assert db.execute("SELECT units,amount FROM calls WHERE id=%s", (key,)).fetchone() == (
            (7, Decimal("0.07")) if endpoint == ark else (2, Decimal("0.03")))
    seed["content"][0]["text"] = "cancel"
    hdr = {**headers, "idempotency-key": random()}
    key = (await post(buyer, hdr, "/v1"+ark, seed, 202))["id"]
    target = "/api/v3"+ark+"/"+key
    await post(buyer, headers, target+"/content", None, 409, "GET")
    for _ in range(2):
        await post(buyer, headers, target, None, 204, "DELETE")
    assert db.execute("SELECT state FROM calls WHERE id=%s", (key,)).fetchone() == ("released",)
    await post(buyer, headers, "/v1/files/"+file_id, None, method="DELETE")
    await post(buyer, headers, read, body, 404)
    hdr = {**headers, "idempotency-key": random()}
    job = await post(buyer, hdr, path, dict(movie, prompt="mismatch"), 202)
    target = path+"/"+job["id"]
    async with asyncio.timeout(10):
        while (row := await post(buyer, headers, target, None, method="GET"))["status"] == "running":
            await asyncio.sleep(0.25)
    assert row["status"] == "review" and "video" not in row
    await post(buyer, headers, target+"/content", None, 409, "GET")
