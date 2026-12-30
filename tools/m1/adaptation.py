"""A02–A12 against disposable services and the production gateway."""
import asyncio
import base64
import hashlib
import hmac
import json
import secrets
import subprocess
from pathlib import Path

import aiohttp
from aiohttp import web

from inference import Upstream, provision
from integrations import Providers, authorize, instance, random
from lab import HOST
from verify import Console


def encoded(data):
    return base64.b64encode(data).decode()


class Receiver(Upstream):
    def config(self, origin):
        cfg = super().config(origin)
        self.signing = secrets.token_bytes(32)
        self.version = str(secrets.randbelow(1000)) + ".0"
        self.reject = False
        cfg["client_adaptation"] = dict(revision=3, beta_policy=["tools", "history"],
            tls_profiles={"standard": dict(cipher_suites=[4867, 4865], groups=[29, 23], http2=True)})
        for name, identity in [("openai", "codex"), ("claude", "claude_code"), ("gemini", "gemini_cli")]:
            policy = dict(identity=identity, client_version=self.version, tls_profile="standard")
            cfg["oauth"][name]["adaptation"] = policy
        cfg["oauth"]["openai"]["adaptation"].update(fingerprint="session", beta_policy=["tools"])
        claude = cfg["oauth"]["claude"]
        claude["adaptation"].update(normalize_dates=True, tool_mapping="reversible",
                                    beta_policy=["tools", "history"], signing=dict(key_id="lab", key=encoded(self.signing)))
        claude["models"]["public"]["adaptation"] = dict(beta_policy=["tools"])
        return cfg

    async def answer(self, request):
        path, h = request.path, request.headers
        if not path.startswith(("/v1/", "/v1beta/")):
            assert h["User-Agent"] == "NextAPI"
            assert not any(k in h for k in ("Signature", "anthropic-beta", "session_id", "x-goog-api-client"))
            return await Providers.answer(self, request)
        assert h["Authorization"].split()[-1] == self.access
        assert all(k not in h for k in ("cookie", "x-client-version", "x-private", "x-api-key", "upgrade"))
        assert len(h.getall("user-agent")) == 1 and h["user-agent"].endswith("/"+self.version)
        data = await request.json()
        self.sent.append((path, data))
        if path.startswith("/v1/responses"):
            assert h["originator"]+"/"+h["version"] == h["user-agent"]
            assert h["openai-beta"] == "tools" and "signature" not in h
            if path.endswith("input_tokens"):
                assert set(data) == {"input", "model", "instructions"}
                return web.json_response(dict(object="response.input_tokens", input_tokens=6))
            meta = data["client_metadata"]
            turn = json.loads(h["x-codex-turn-metadata"])
            assert all(meta[k] == v for k, v in turn.items())
            assert meta["installation_id"] == h["x-codex-installation-id"]
            assert meta["thread_id"] == h["thread_id"] and meta["session_id"] == h["session_id"]
            if self.reject:
                self.reject = False
                return web.Response(status=429)
            clean = {k: v for k, v in data.items() if k not in ("client_metadata", "prompt_cache_key")}
            return self.responses(clean)
        if path.startswith("/v1/messages"):
            assert h.getall("anthropic-beta") == ["tools"] and h["x-app"] == "cli"
            digest = "sha-256=:" + encoded(hashlib.sha256(await request.read()).digest()) + ":"
            assert h["content-digest"] == digest
            params = h["signature-input"].removeprefix("client=")
            signed = (f'"@method": POST\n"@target-uri": {self.base}{path}\n"user-agent": {h["user-agent"]}\n'
                      f'"content-digest": {digest}\n"@signature-params": {params}')
            assert ';nonce="' in params
            mac = hmac.digest(self.signing, signed.encode(), "sha256")
            assert hmac.compare_digest(h["signature"], "client=:"+encoded(mac)+":")
            if path.endswith("count_tokens"):
                return web.json_response(dict(input_tokens=4))
            assert json.loads(data["metadata"]["user_id"])["session_id"] == h["x-claude-code-session-id"]
            block = dict(type="tool_use", id="first", name="look_up", input={})
            message = dict(type="message", id=random(), role="assistant", model="internal", content=[],
                           usage=dict(input_tokens=4, output_tokens=0))
            if not data["stream"]:
                return web.json_response(dict(message, content=[block], stop_reason="tool_use",
                                               usage=dict(input_tokens=4, output_tokens=2)))
            events = [dict(type="message_start", message=message),
                      dict(type="content_block_start", index=0, content_block=block),
                      dict(type="content_block_delta", index=0, delta=dict(type="input_json_delta", partial_json="{}")),
                      dict(type="content_block_stop", index=0),
                      dict(type="message_delta", delta=dict(stop_reason="tool_use"), usage=dict(output_tokens=2)),
                      dict(type="message_stop")]
            text = "".join(f'event: {e["type"]}\ndata: {json.dumps(e)}\n\n' for e in events)
            return web.Response(text=text, content_type="text/event-stream")
        assert path.startswith("/v1beta/") and h["x-goog-api-client"].endswith("/"+self.version)
        assert not any(k in h for k in ("signature", "anthropic-beta", "originator"))
        if path.endswith("countTokens"):
            return web.json_response(dict(totalTokens=3))
        candidate = dict(index=0, content=dict(role="model", parts=[dict(text="answer")]), finishReason="STOP")
        return web.json_response(dict(modelVersion="internal", candidates=[candidate],
            usageMetadata=dict(promptTokenCount=3, candidatesTokenCount=2, totalTokenCount=5)))


def templates(binary, env, _db):
    # Work on a disposable copy. A reference cannot silently fall back to the default client.
    path = Path(env["NEXTAPI_INTEGRATIONS"])
    cfg = json.loads(path.read_bytes())
    profiles = cfg["client_adaptation"]["tls_profiles"]
    candidate = path.with_suffix(".candidate")
    def check(ok):
        candidate.write_text(json.dumps(cfg))
        result = subprocess.run([binary, "preflight"], env=dict(env, NEXTAPI_INTEGRATIONS=str(candidate)),
                                capture_output=True, timeout=10)
        assert (result.returncode == 0) == ok
    profiles["other"] = profiles.pop("standard")
    check(False)
    cfg["oauth"]["openai"]["adaptation"]["tls_profile"] = "other"
    profiles["standard"] = dict(cipher_suites=[4865], groups=[29])
    check(True)
    profiles["standard"]["groups"] *= 2
    check(False)
    profiles["standard"]["groups"] = [23, 29]
    check(True)
    candidate.unlink()
    return binary


async def exercise():
    receiver = Receiver()
    server = web.Application()
    server.router.add_route("*", "/{path:.*}", receiver.answer)
    runner = web.AppRunner(server, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, receiver.port).start()
    try:
        with instance(receiver, before_serve=templates) as (origin, users, db, _):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin, buyer = Console(client, origin), Console(client, origin)
                await admin.login(users[0])
                await buyer.login(users[1])
                for platform in receiver.paths:
                    user, group, account, _, grant = await provision(admin, buyer, platform)
                    await authorize(receiver, admin, platform, "account", account=account)
                    assert (await admin.api("admin/accounts/"+account+"/health", {}))["status"] == "healthy"
                    if platform == "openai":
                        await admin.api("admin/adjustments", dict(owner_id=user, change=dict(currency="USD", amount="500"),
                                                                 reason="adaptation"), status=201)
                    headers = {"x-api-key": grant["delivery"], "User-Agent": "desktop", "x-private": "drop"}

                    async def send(path, body, status=200, **extra):
                        before = len(receiver.sent)
                        async with client.post(origin+path, json=body, headers={**headers, **extra}) as reply:
                            assert reply.status == status, (path, reply.status)
                            raw = await reply.text()
                            if status != 200:
                                assert len(receiver.sent) == before
                            return raw

                    if platform == "openai":
                        path = "/backend-api/codex/responses"
                        session = random()
                        body = dict(model="native", input="hello", instructions="brief",
                                    client_metadata=dict(session_id=session), prompt_cache_key=session)
                        count_path = "/v1/responses/input_tokens"
                        await send(count_path, body, 400, **{"X-Session-Id": random()})
                        await send(path, dict(body, max_output_tokens=16), 400, session_id=random())
                        await send(count_path, body, session_id=session)
                        await send(path, dict(body, max_output_tokens=16), **{"originator": "ignored", "X-Session-Id": session})
                        _, first = receiver.sent[-1]
                        assert first["prompt_cache_key"] == first["client_metadata"]["session_id"] != session
                        assert first["input"] == receiver.sent[-2][1]["input"]
                        await send(path, dict(body, max_output_tokens=16, prompt_cache_key=random()))
                        _, second = receiver.sent[-1]
                        assert first["client_metadata"]["thread_id"] == second["client_metadata"]["thread_id"]
                        assert first["client_metadata"]["turn_id"] != second["client_metadata"]["turn_id"]
                        assert first["prompt_cache_key"] != second["prompt_cache_key"]
                        headers["x-api-key"] = (await buyer.key(group))["delivery"]
                        await send(path, dict(body, max_output_tokens=16))
                        prior = receiver.sent[-1][1]["prompt_cache_key"]
                        assert prior != first["prompt_cache_key"]
                        await admin.api("admin/accounts/"+account+"/authorization", method="DELETE", status=204)
                        await send(path, dict(body, max_output_tokens=16), 422)
                        await authorize(receiver, admin, platform, "account", account=account)
                        await admin.api("admin/accounts/"+account+"/health", {})
                        await send(path, dict(body, max_output_tokens=16))
                        assert receiver.sent[-1][1]["prompt_cache_key"] != prior
                        other = (await admin.api("admin/accounts", dict(name="secondary", platform=platform,
                            access_mode="oauth", group_ids=[group], capacity=1, enabled=True, cost_multiplier="1"),
                            status=201))["id"]
                        await authorize(receiver, admin, platform, "account", account=other)
                        await admin.api("admin/accounts/"+other+"/health", {})
                        receiver.reject = True
                        before = len(receiver.sent)
                        await send(path, dict(body, max_output_tokens=16))
                        assert len(receiver.sent) == before+2
                        assert receiver.sent[-1][1]["prompt_cache_key"] != receiver.sent[-2][1]["prompt_cache_key"]
                    elif platform == "claude":
                        date = "Today’s date is 2024/02/29."
                        normalized = "Today's date is 2024-02-29."
                        text = date+"<system-reminder>"+date+"</system-reminder>"
                        tool = dict(name="look-up", input_schema=dict(type="object", properties={}, additionalProperties=False))
                        body = dict(model="public", system=date, tools=[tool], messages=[dict(role="user", content=text)])
                        path = "/v1/messages"
                        await send(path+"/count_tokens", body, **{"Anthropic-Beta": "tools, tools"})
                        _, count = receiver.sent[-1]
                        assert count["system"] == normalized and count["tools"][0]["name"] == "look_up"
                        assert count["messages"][0]["content"] == date+"<system-reminder>"+normalized+"</system-reminder>"
                        before = db.execute("SELECT count(*) FROM calls").fetchone()
                        await send(path, dict(body, max_tokens=16), 422, **{"anthropic-beta": "history"})
                        await send(path, dict(body, max_tokens=16, tools=[tool, dict(tool, name="look_up")]), 400)
                        assert db.execute("SELECT count(*) FROM calls").fetchone() == before
                        for stream in (False, True):
                            response = await send(path, dict(body, max_tokens=16, stream=stream))
                            assert "look-up" in response and "look_up" not in response
                            assert all(receiver.sent[-1][1][k] == v for k, v in count.items())
                    else:
                        body = dict(contents=[dict(parts=[dict(text="hello")])])
                        path = "/v1beta/models/public:"
                        await send(path+"countTokens", body)
                        await send(path+"generateContent", body)
                        assert receiver.sent[-2][1] == receiver.sent[-1][1] == body
                        instructed = dict(body, systemInstruction=dict(parts=[dict(text="explicit")]))
                        await send(path+"countTokens", instructed)
                        await send(path+"generateContent", instructed)
                        assert receiver.sent[-2][1]["generateContentRequest"] == dict(instructed, model="models/internal")
                        assert receiver.sent[-1][1] == instructed
                        await send("/v1/responses/input_tokens", dict(model="public", input="hello"), 422)
                        await send(path+"generateContent", dict(contents=[dict(parts=[dict(text="x", thoughtSignature=random())])]), 400)
                assert db.execute("SELECT count(*) FROM calls WHERE state='settled'").fetchone() == (9,)
    finally:
        await runner.cleanup()


if __name__ == "__main__":
    asyncio.run(exercise())
    print("Client adaptation contracts passed")
