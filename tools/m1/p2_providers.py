"""Provider profiles use the application directory, routing and billing paths."""
import asyncio
import base64
import struct
import zlib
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


def refusal_frame():
    return dict(type="message_delta", delta=dict(stop_reason="refusal"), usage=dict(output_tokens=0))


def bedrock_frame(event):
    fields = bytearray()
    for name, value in ((b":message-type", b"event"), (b":event-type", b"chunk")):
        fields.extend(bytes([len(name)])+name+struct.pack(">BH", 7, len(value))+value)
    body = json.dumps(dict(bytes=base64.b64encode(json.dumps(event).encode()).decode())).encode()
    prelude = struct.pack(">II", len(fields)+len(body)+16, len(fields))
    frame = prelude+struct.pack(">I", zlib.crc32(prelude))+fields+body
    return frame+struct.pack(">I", zlib.crc32(frame))


class Gateway(Upstream):
    def config(self, origin):
        cfg = super().config(origin)
        cfg["proxies"] = dict(primary=dict(url=self.base, groups=list(range(1, 256))))
        cfg["protocol"] = dict(minimum="1.0.0", maximum="2.0.0", recommended="1.5.0", capabilities=["json"])
        providers = cfg["oauth"]
        self.corp = "north"
        self.deliveries = {}
        self.observations = {name: values[0] for name, values in OBSERVATIONS.items()}
        self.offline = set()
        self.requests = []
        self.lookup_started, self.lookup_done = asyncio.Event(), asyncio.Event()
        self.lookup_done.set()
        self.switch = None
        self.incomplete_lookup = False
        self.reject_once = False
        self.scanning = asyncio.Event()
        self.scanning.set()
        providers["openai"]["models"]["public"]["operations"] += [
            "alpha_search", "proxy_search", "videos", "seedance", "voices", "video_read"]
        cfg["detectors"] = {
            name: dict(endpoint=self.base+"/scan/"+name, credential=random(), engine=name, models=["guard"],
                       images=name == "safety", questions={"topic": "topic"})
            for name in ("safety", "typesafe", "moderation")}
        self.jobs = {}
        self.polls = 0
        self.claimed = asyncio.Queue()
        self.poll_ready = asyncio.Event()
        self.inputs = {}
        providers["gemini"]["vertex"] = dict(project="demo", location="east", bucket="images", prefix="jobs")
        for mode in ("gemini_batch", "vertex_batch"):
            providers["gemini"]["models"][mode] = dict(upstream="picture", context_tokens=1, operations=[mode])
        self.voice = random()
        self.connector = random()
        providers["openai"]["search"] = dict(url=self.base+"/lookup", authorization=self.connector,
                                             groups=list(range(1, 256)), quota=1)
        for name in ("wechat_open", "wechat_official", "wechat_mobile", "dingtalk"):
            extra = dict(allow_registration=True, organizations=[self.corp], organization_fields=["title"]) if name == "dingtalk" else {}
            providers[name] = dict(providers["github"], platform=name, token_url=self.base+"/exchange/"+name,
                                   resource_url=self.base+"/identity/"+name, **extra)
        providers["direct"] = dict(platform="openai", direct=True, resource_url=self.base+"/probe/direct",
                                   api_url=self.base, models={"direct": dict(upstream="internal", context_tokens=64,
                                                                            operations=["alpha_search", "chat"])})
        for platform, mode, name in profiles():
            ops = ["chat"]
            extra = {}
            if platform == "bedrock":
                ops, extra = ["messages"], dict(region="us-east-1")
            elif platform == "antigravity":
                ops, extra = ["generateContent", "messages"], dict(providers["gemini"], project="local", vertex=None)
            elif platform in ("deepseek", "ollama_cloud", "zhipu"):
                ops = ["messages", "chat"]
            elif platform == "grok":
                ops += ["images", "web_search", "x_search", "tts", "stt", "video", "realtime"]
            if name in OBSERVATIONS:
                extra["quota_url"] = self.base+"/observe/"+name
            model = dict(context_tokens=64, upstream="internal", operations=ops)
            if platform == "antigravity":
                model["allow_ai_credits"] = True
            providers[name] = dict(extra, platform=platform, mode=mode, api_url=self.base,
                                   resource_url=self.base+"/probe/"+name, models={name: model},
                                   direct=platform != "antigravity")
        for name in ("zhipu-payg", "deepseek-payg", "ollama_cloud-credits"):
            models = providers[name]["models"]
            models["unpriced-"+name] = models[name]
            if name != "ollama_cloud-credits":
                models["shared"] = models[name]
        providers["zhipu-payg"]["models"]["alternate"] = dict(
            upstream="alternate-target", context_tokens=64, operations=["chat"])
        providers["grok-direct"] = providers.pop("grok")
        providers["grok"] = dict(providers["openai"], platform="grok", search=None,
                                 resource_url=self.base+"/probe/grok-login",
                                 models={"grok-login": dict(upstream="internal", context_tokens=64, operations=["chat"])})
        providers["gemini"]["models"]["conversation"] = dict(
            upstream="internal", context_tokens=64, operations=["interactions", "cachedContents", "generateContent"])
        return cfg

    async def answer(self, request):
        path = request.path
        if path == "/emails" and request.headers["Idempotency-Key"].startswith("notice/"):
            message = await request.json()
            attempts = self.deliveries.setdefault(request.headers["Idempotency-Key"], [])
            attempts.append(message)
            if message["subject"].endswith("test") and len(attempts) == 1:
                return web.Response(status=503)
            return web.Response(status=204)
        if path.startswith("/scan/"):
            await self.scanning.wait()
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
        if path in ("/backend-api/codex/alpha/search", "/v1/alpha/search"):
            self.requests.append(path)
            data = await request.json()
            assert data["model"] == "internal"
            return web.json_response(dict(model="internal", output=data["query"]))
        if path == "/lookup":
            assert request.headers["Authorization"] == self.connector
            if request.method == "GET":
                return web.json_response(dict(status="ok"))
            if self.incomplete_lookup:
                return web.Response(body=b"{", content_type="application/json")
            self.lookup_started.set()
            await asyncio.wait_for(self.lookup_done.wait(), 8)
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
        if path == "/no-duration":
            return web.Response(body=clip().replace(b"mvhd", b"free"), content_type="video/mp4")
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
            return web.json_response(dict(ok=True), status=503 if path.split("/")[-1] in self.offline else 200)
        if path.startswith("/observe/"):
            value = self.observations[path.rsplit("/", 1)[-1]]
            return web.json_response(value, status=503 if value is None else 200)
        if path.endswith("/invoke-with-response-stream"):
            assert "X-Amz-Date" in request.headers and "filtered" in await request.text()
            return web.Response(body=bedrock_frame(refusal_frame()), content_type="application/vnd.amazon.eventstream")
        if path == "/v1/messages" and "filtered" in await request.text():
            if (await request.json()).get("stream"):
                return web.Response(text="event: message_delta\ndata: "+json.dumps(refusal_frame())+"\n\n",
                                    content_type="text/event-stream")
            return web.json_response(dict(error=dict(type="content_policy_violation")), status=400)
        if path == "/v1/images/generations":
            assert (await request.json())["model"] == "internal"
            return web.json_response(dict(data=[dict(b64_json=base64.b64encode(png()).decode())]))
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
        if path in ("/v1internal:generateContent", "/v1internal:streamGenerateContent"):
            data = await request.json()
            assert data["project"] == "local" and data["model"] == "internal"
            candidate = dict(index=0, content=dict(role="model", parts=[dict(text="ok")]), finishReason="STOP")
            assert data["enabledCreditTypes"] == ["GOOGLE_ONE_AI"]
            reply = dict(creditsConsumed=3, response=dict(modelVersion="internal", candidates=[candidate],
                         usageMetadata=dict(promptTokenCount=3, candidatesTokenCount=2, totalTokenCount=5)))
            if request.query.get("alt") == "sse":
                return web.Response(text="data: "+json.dumps(reply)+"\n\n", content_type="text/event-stream")
            return web.json_response(reply)
        if path.endswith("/messages") and request.headers.get("Authorization", "").split()[-1:] != [self.access]:
            self.requests.append(path)
            body = await request.json()
            content = [dict(type="text", text="ok")]
            if path == "/anthropic/v1/messages":
                content.insert(0, dict(type="thinking", thinking="plan", signature=random()))
            return web.json_response(dict(id=random(), model="internal", role="assistant", type="message",
                                     content=content, stop_reason="end_turn", usage=dict(input_tokens=3, output_tokens=2)))
        if path.endswith("/chat/completions") and request.headers.get("Authorization", "").split()[-1] != self.access:
            payload = await request.json()
            model = payload["model"]
            assert model in ("internal", "alternate-target")
            self.last_model = model
            self.requests.append(path)
            if payload["messages"][-1]["content"] == "limited":
                return web.Response(status=429, headers={"Retry-After": "60"})
            if self.switch:
                switch, self.switch = self.switch, None
                await switch()
                return web.Response(status=429, headers={"Retry-After": "3"})
            message = dict(role="assistant", content="ok")
            return web.json_response(dict(id=random(), object="chat.completion", model=model, created=1,
                                     usage=dict(prompt_tokens=3, completion_tokens=2, total_tokens=5),
                                     choices=[dict(index=0, message=message, finish_reason="stop")]))
        if path == "/v1/chat/completions":
            self.client_name = request.headers.get("x-client-name")
            if self.reject_once:
                self.reject_once = False
                return web.Response(status=429, headers={"Retry-After": "60"})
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
            if data.get("prompt") == "immediate":
                return web.json_response(dict(video=dict(url="https://example.org/film", duration=2)))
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
        if prompt == "takeover":
            self.polls += 1
            self.claimed.put_nowait(self.polls)
            if self.polls < 3:
                await asyncio.wait_for(self.poll_ready.wait(), 35)
                return web.json_response(dict(status="failed"))
        if prompt == "unmetered":
            return web.json_response(dict(status="completed", video=dict(url="https://example.org/film")))
        if prompt in ("grok", "takeover"):
            return web.json_response(dict(status="done", video=dict(url="https://example.org/film", duration=2)))
        url = self.base+("/no-duration" if prompt == "missing" else "/film")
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


async def provision(mock, admin, buyer, user, platform, name, *, label=None, extra_models=()):
    group = (await admin.api("admin/groups", dict(name=label or name, platform=platform, models=[name, "unpriced-"+name, *extra_models],
                             member_ids=[user], mixed=False), status=201))["id"]
    direct = platform not in ("antigravity", "gemini", "claude") and name != "grok-login"
    account = (await admin.api("admin/accounts", dict(name=label or name, platform=platform,
                               access_mode="direct" if direct else "oauth", group_ids=[group], capacity=1,
                               enabled=True, cost_multiplier="1"), status=201))["id"]
    path = "admin/accounts/"+account
    if direct:
        material = dict(access_token=random(), expires_at=(datetime.now(timezone.utc)+timedelta(hours=1)).isoformat())
        if platform == "bedrock":
            material["aws_id"] = random().upper()
        binding = dict(provider="grok-direct" if platform == "grok" else name, material=material)
        if platform == "minimax":
            expired = dict(material, expires_at=(datetime.now(timezone.utc)-timedelta(minutes=1)).isoformat())
            await admin.api(path+"/authorization", dict(binding, material=expired), method="PUT", status=400)
            assert not (await admin.api(path))["configured"]
        await admin.api(path+"/authorization", binding, method="PUT", status=204)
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


async def observations(mock, admin, db, accounts):
    async def latest(name):
        return (await admin.api("admin/accounts/"+accounts[name]+"/monitor"))["samples"][0]

    async def refresh(name):
        return await admin.api("admin/accounts/"+accounts[name]+"/health", {})

    for name in ("zhipu-payg", "minimax-payg", "deepseek-payg"):
        row = await latest(name)
        assert not row["fresh"] and row.get("quota_value") is None
    mock.observations["deepseek-payg"] = dict(balance_infos=[dict(currency="CNY", total_balance="0")])
    await refresh("deepseek-payg")
    zero = await latest("deepseek-payg")
    assert zero["fresh"] and zero["quota_unit"] == "CNY" and Decimal(zero["quota_value"]) == 0
    reset = datetime.now(timezone.utc)+timedelta(hours=1)
    window = dict(type="TOKENS_LIMIT", percentage=0, nextResetTime=reset.isoformat())
    mock.observations["zhipu-coding"] = dict(data=dict(limits=[window]))
    await refresh("zhipu-coding")
    renewed = await latest("zhipu-coding")
    assert renewed["fresh"] and renewed["remaining_percent"] == 100
    assert datetime.fromisoformat(renewed["resets_at"]) == reset
    mock.observations["minimax-coding"] = dict(model_remains=[dict(model_name="general",
                                         current_interval_used_percent=1, end_time=1)])
    await refresh("minimax-coding")
    assert not (await latest("minimax-coding"))["fresh"]
    scheduled = ["ollama_cloud-legacy", "ollama_cloud-credits", "opencode_go-go", "opencode_go-zen"]
    mock.offline.add("opencode_go-go")
    ids = [int(accounts[n]) for n in scheduled]
    db.execute("UPDATE probe_samples SET sampled_at=now()-interval '11 minutes' WHERE account_id=ANY(%s)", (ids,))
    for name in scheduled:
        assert not (await latest(name))["fresh"]
    db.execute("UPDATE account_authorizations SET next_check=now() WHERE account_id=ANY(%s)", (ids,))
    async with asyncio.timeout(45):
        while db.execute("""SELECT count(DISTINCT account_id) FROM probe_samples WHERE account_id=ANY(%s)
                            AND origin='scheduled' AND sampled_at>now()-interval '1 minute'""", (ids,)).fetchone()[0] < len(ids):
            await asyncio.sleep(0.5)
    for name in scheduled:
        row = await latest(name)
        assert row["origin"] == "scheduled"
        if name in mock.offline:
            assert row["status"] == "unavailable" and not row["fresh"]
            assert db.execute("""SELECT next_check-checked_at BETWEEN interval '115 seconds' AND interval '125 seconds'
                                 FROM account_authorizations WHERE account_id=%s""", (accounts[name],)).fetchone()[0]
            mock.offline.remove(name)
            await refresh(name)
            row = await latest(name)
        assert row["fresh"] and (row["quota_unit"], row["quota_value"]) == OBSERVATIONS[name][1:]


async def refusals(buyer, db, headers, group, body):
    for stream in (False, True):
        blocked = dict(body, stream=stream, messages=[dict(role="user", content="filtered")])
        await post(buyer, headers, "/v1/messages", blocked, 403)
    assert db.execute("""SELECT a.cause,c.state FROM calls c JOIN attempts a ON a.call_id=c.id
                         WHERE c.group_id=%s""", (group,)).fetchall() == [("content", "released")]*2


async def claude(mock, admin, buyer, user, db):
    group, _, headers = await provision(mock, admin, buyer, user, "claude", "public", label="safety")
    body = dict(model="public", max_tokens=16, messages=[dict(role="user", content="hello")])
    await refusals(buyer, db, headers, group, body)
    assert (await post(buyer, headers, "/v1/messages", body))["model"] == "public"


async def providers(mock, admin, buyer, user, db):
    accounts = {}
    primary = mock.access
    for platform, mode, name in profiles():
        if platform == "grok":
            name = "grok-login"
        group, account, headers = await provision(mock, admin, buyer, user, platform, name)
        accounts[name] = account
        if name == "zhipu-coding":
            coding = headers
        unit, value = db.execute("""SELECT quota_unit,quota_value FROM probe_samples
                                    WHERE account_id=%s ORDER BY sampled_at DESC LIMIT 1""", (account,)).fetchone()
        assert (unit, value) == OBSERVATIONS.get(name, (None, None, None))[1:], name
        async with buyer.client.get(buyer.origin+"/v1/models", headers=headers) as reply:
            assert reply.status == 200 and [row["id"] for row in (await reply.json())["data"]] == [name], name
        body = dict(model=name, max_tokens=16, messages=[dict(role="user", content="hello")])
        path = "/v1/chat/completions"
        if platform in ("zhipu", "deepseek", "ollama_cloud"):
            reply = await post(buyer, headers, "/v1/messages", body)
            assert reply["model"] == name and reply["content"][-1]["text"] == "ok"
            if platform == "deepseek":
                thinking = reply["content"][0]
                assert thinking["type"] == "thinking" and thinking["thinking"] == "plan" and thinking["signature"]
            await post(buyer, headers, path, dict(body, model="unpriced-"+name), 422)
        if platform in ("antigravity", "grok"):
            previous = mock.refreshes
            mock.release.set()
            assert (await admin.api("admin/accounts/"+account+"/refresh", {}))["status"] == "healthy"
            assert mock.refreshes == previous+1
            if platform == "grok":
                await admin.api("admin/accounts/"+account+"/grok", dict(team="south", free_calls=1, media=False),
                                method="PUT", status=204)
                # The upstream recognizes the new grant while prior OpenAI accounts retain their material.
                mock.access = primary
        if platform == "bedrock":
            path = "/v1/messages"
            await refusals(buyer, db, headers, group, body)
        if platform == "antigravity":
            message = await post(buyer, headers, "/antigravity/v1/messages", body)
            assert message["model"] == name and message["content"][0]["text"] == "ok"
            async with buyer.client.post(buyer.origin+"/antigravity/v1/messages", headers=headers,
                                         json=dict(body, stream=True)) as res:
                raw = await res.text()
                assert res.status == 200 and "message_stop" in raw and "internal" not in raw
            assert db.execute("""SELECT consumed FROM ai_credit_permissions p JOIN attempts a ON a.id=p.attempt_id
                                 WHERE a.account_id=%s""", (account,)).fetchall() == [(3,), (3,)]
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


    assert (await admin.api("admin/accounts/"+accounts["grok-login"]+"/grok"))["used"] == 1
    mock.access = primary
    await claude(mock, admin, buyer, user, db)
    await observations(mock, admin, db, accounts)
    renewed = dict(model="zhipu-coding", max_tokens=16, messages=[dict(role="user", content="hello")])
    assert (await post(buyer, coding, "/v1/messages", renewed))["model"] == renewed["model"]
    await adapters(mock, admin, buyer, user, db, accounts)


async def adapters(mock, admin, buyer, user, db, accounts):
    spec = dict(name="adapters", platform="claude", models=["bedrock", "antigravity"], member_ids=[user],
                mixed=True, adapters={"bedrock": "bedrock", "antigravity": "antigravity"})
    await admin.api("admin/groups", dict(spec, adapters={"bedrock": "antigravity"}), status=422)
    group = (await admin.api("admin/groups", spec, status=201))["id"]
    headers = {"x-api-key": (await buyer.key(group))["delivery"]}
    for name in spec["models"]:
        path = "admin/accounts/"+accounts[name]
        account = await admin.api(path)
        await admin.api(path, dict(group_ids=account["group_ids"]+[group]), method="PATCH", rev=account["revision"])
        await price(admin, group, name)
    policy = "admin/groups/"+group+"/policy"
    initial = await admin.api(policy)
    change = dict(mixed=False, sort_order=0, rules=[], display_upstream=["bedrock"])
    await admin.api(policy, dict(change, mixed=True), method="PUT", rev=initial["revision"], status=412)
    chat = "/v1/messages"
    data = dict(model="bedrock", max_tokens=16, messages=[dict(role="user", content="hello")])
    assert (await post(buyer, headers, chat, data))["model"] == "bedrock"
    await admin.api(policy, change, method="PUT", rev=initial["revision"], status=204)
    assert (await admin.api(policy))["display_upstream"] == ["bedrock"]
    assert (await post(buyer, headers, chat, data))["model"] == "internal"
    assert db.execute("SELECT model,amount FROM calls WHERE group_id=%s", (group,)).fetchall() == [
        ("bedrock", Decimal("0.05"))]*2
    async with buyer.client.post(buyer.origin+chat, headers=headers, json=dict(data, model="antigravity", stream=True)) as res:
        assert res.status == 200 and "message_stop" in await res.text()


async def post(buyer, headers, path, payload, expected=200, method="POST"):
    async with buyer.client.request(method, buyer.origin+path, headers=headers, json=payload) as res:
        assert res.status == expected, (res.status, expected)
        if res.status in (200, 202) and res.content_type == "application/json":
            return await res.json()


async def search(mock, admin, buyer, group, account, grant, db):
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
    resource = "admin/accounts/"+account
    rev = (await admin.api(resource))["revision"]
    await admin.api(resource, dict(capacity=2), method="PATCH", rev=rev)
    mock.lookup_done.clear()
    async with asyncio.TaskGroup() as tasks:
        first = tasks.create_task(post(buyer, headers, "/v1/web_search", proxy))
        await asyncio.wait_for(mock.lookup_started.wait(), 5)
        try:
            assert (await admin.api(path))["used"] == 0
            await post(buyer, headers, "/v1/web_search", proxy, 429)
        finally:
            mock.lookup_done.set()
    data = first.result()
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
    await admin.api(path, method="DELETE")
    mock.incomplete_lookup = True
    await post(buyer, headers, "/v1/web_search", proxy, 502)
    assert db.execute("""SELECT c.state FROM calls c JOIN search_calls s ON s.call_id=c.id
                         WHERE c.group_id=%s ORDER BY c.id DESC LIMIT 1""", (group,)).fetchone() == ("review",)
    await post(buyer, headers, "/v1/web_search", proxy, 429)
    assert (await admin.api(path))["used"] == 0
    mock.incomplete_lookup = False
    rev = (await admin.api(resource))["revision"]
    await admin.api(resource, dict(capacity=1), method="PATCH", rev=rev)


async def batches(mock, admin, buyer, user, db):
    for name in ("gemini_batch", "vertex_batch"):
        group, account, headers = await provision(mock, admin, buyer, user, "gemini", name)
        await price(admin, group, name, "images", "image")
        headers["idempotency-key"] = random()
        path = "/v1/images/generations"
        body = dict(model=name, prompt="paint")
        if name == "gemini_batch":
            # Reject only the second item. Neither admission may survive.
            db.execute("ALTER TABLE image_jobs ADD CONSTRAINT first_only CHECK(call_id=batch_id) NOT VALID")
            await post(buyer, headers, path+"/async", dict(body, n=2), 400)
            assert not db.execute("SELECT 1 FROM calls WHERE group_id=%s", (group,)).fetchone()
            db.execute("ALTER TABLE image_jobs DROP CONSTRAINT first_only")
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
    assert db.execute("SELECT state FROM calls WHERE group_id=%s ORDER BY id", (group,)).fetchall() == [
        ("settled",), ("settled",), ("review",)]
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
    metrics = "admin/metrics?group_id="+group
    assert (await admin.api(metrics))["current"]["live_capacity"] == 0
    await admin.api(policy, dict(team="north", media=True, free_calls=6), method="PUT", status=204)
    assert (await admin.api(metrics))["current"]["live_capacity"] == 1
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
    # The same persisted quantities must survive the user-facing read path.
    for call_id, dimension, units in db.execute("""SELECT id,dimension,units FROM calls
            WHERE group_id=%s AND state='settled'""", (group,)):
        unit = {"audio":"millisecond", "realtime_audio":"millisecond", "video":"millisecond",
                "speech":"character", "search_success":"request"}[dimension]
        assert (await buyer.api(f"calls/{call_id}"))["units"] == [
            dict(dimension=dimension,unit=unit,value=str(units))]
    await admin.api(policy, dict(team="north", media=True, free_calls=2, reset=True), method="PUT", status=204)
    path = "/v1/videos/generations"
    immediate = await post(buyer, headers, path, dict(movie, prompt="immediate"))
    assert immediate["model"] == "grok" and immediate["video"]["duration"] == 2
    await post(buyer, headers, path, dict(movie, prompt="unmetered"), 502)
    assert db.execute("""SELECT c.state,j.claim,j.next_poll,j.sealed IS NULL FROM calls c JOIN media_jobs j
                         ON j.call_id=c.id WHERE c.group_id=%s AND c.dimension='video' ORDER BY c.id DESC LIMIT 2""",
                      (group,)).fetchall() == [("review", 1, None, True), ("settled", 0, None, False)]
    await price(admin, group, "grok", "images", "image")
    await admin.api(policy, dict(team="north", media=True, free_calls=1, reset=True), method="PUT", status=204)
    image = await post(buyer, {**headers, "Idempotency-Key": random()}, "/v1/images/generations",
                       dict(model="grok", prompt="draw"))
    # The service decodes and sanitizes the PNG, including recompressing its pixels.
    data = base64.b64decode(image["data"][0]["b64_json"], validate=True)
    assert data[:33] == png()[:33] and data[-8:-4] == b"IEND"
    assert (await admin.api(policy))["used"] == 1
    await teams(mock, admin, buyer, user, account, db)
    return account


async def teams(mock, admin, buyer, user, account, db):
    chat = "/v1/chat/completions"
    peers = []
    for team in ("north", "east"):
        _, peer, headers = await provision(mock, admin, buyer, user, "grok", "grok", label=team+"-peer")
        path = "admin/accounts/"+peer+"/grok"
        await admin.api(path, dict(team=team, media=False, free_calls=1), method="PUT", status=204)
        peers.append((peer, headers, path))
    source, other = peers
    data = dict(model="grok", max_tokens=16, messages=[dict(role="user", content="limited")])
    await post(buyer, source[1], chat, data, 429)
    paused = db.execute("SELECT account_id::text FROM model_pauses WHERE model='grok' AND reason='limited'")
    assert {a for a, in paused} == {account, source[0]}
    data["messages"][0]["content"] = "hello"
    await post(buyer, other[1], chat, data)
    await post(buyer, other[1], chat, data, 429)
    assert (await admin.api(other[2]))["used"] == 1
    assert (await admin.api(source[2]))["used"] == 0
    assert (await admin.api("admin/accounts/"+account+"/grok"))["used"] == 1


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
        if endpoint == path:
            # The outer job transaction still owns the staged hold and intent.
            db.execute("ALTER TABLE media_jobs ADD CONSTRAINT reject_video CHECK(operation<>'generations') NOT VALID")
            calls = db.execute("SELECT count(*) FROM calls WHERE group_id=%s", (group,)).fetchone()
            await post(buyer, hdr, endpoint, payload, 400)
            assert db.execute("SELECT count(*) FROM calls WHERE group_id=%s", (group,)).fetchone() == calls
            assert len(mock.jobs) == before
            db.execute("ALTER TABLE media_jobs DROP CONSTRAINT reject_video")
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
    for prompt in ("mismatch", "missing"):
        hdr = {**headers, "idempotency-key": random()}
        job = await post(buyer, hdr, path, dict(movie, prompt=prompt), 202)
        target = path+"/"+job["id"]
        async with asyncio.timeout(12):
            while (row := await post(buyer, headers, target, None, method="GET"))["status"] == "running":
                await asyncio.sleep(0.25)
        assert row["status"] == "review" and "video" not in row
        await post(buyer, headers, target+"/content", None, 409, "GET")
