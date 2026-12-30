"""P1 contracts against an isolated production binary, PostgreSQL and real HTTP."""
import asyncio
import base64
import io
import json
import struct
import time
import zipfile
import zlib
from decimal import Decimal

import aiohttp
from aiohttp import web
from cryptography.hazmat.primitives.asymmetric import rsa

from inference import Upstream
from integrations import authorize, compact, encode, instance, random, rsa_sign
from lab import HOST
from verify import Console


def b64(data):
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


def png():
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", 1024, 1024, 8, 2, 0, 0, 0)
    pixels = zlib.compress((b"\0" + bytes(range(256)) * 12) * 1024)
    return bytes.fromhex("89504e470d0a1a0a") + chunk(b"IHDR", header) + chunk(b"IDAT", pixels) + chunk(b"IEND", b"")


class Provider(Upstream):
    problem = None
    directory = True
    plan = "plus"
    image_count = 0

    def config(self, origin):
        cfg = super().config(origin)
        self.issuer = self.base + "/oidc"
        cfg["oauth"]["oidc"] = dict(platform="oidc", issuer=self.issuer, scope="openid",
            client_id=self.app, client_secret=self.secret, authorize_url=self.issuer + "/authorize",
            token_url=self.issuer + "/exchange", resource_url=self.issuer + "/profile")
        upstream = cfg["oauth"]["openai"]
        upstream.update(models_url=self.base + "/directory", quota_url=self.base + "/usage",
                        personal_account=self.subject)
        upstream["models"]["picture"] = dict(upstream="raster", context_tokens=1, operations=["images"])
        self.started = asyncio.Event()
        self.send_image = asyncio.Event()
        cfg["proxies"] = {"restricted": dict(url=self.base, groups=[1])}
        return cfg

    async def answer(self, request):
        path = request.path
        if path.endswith("/openid-configuration"):
            return web.json_response(dict(issuer=self.base if self.problem == "issuer" else self.issuer,
                authorization_endpoint=self.issuer + "/authorize", token_endpoint=self.issuer + "/exchange",
                userinfo_endpoint=self.issuer + "/profile", jwks_uri=self.issuer + "/keys",
                id_token_signing_alg_values_supported=["RS256"]))
        if path == "/oidc/keys":
            key = self.signer.public_key().public_numbers()
            return web.json_response(dict(keys=[dict(kid=self.app, kty="RSA", alg="RS256", use="sig",
                n=b64(key.n.to_bytes(256)), e=b64(key.e.to_bytes(3)))]))
        if path == "/oidc/exchange":
            data = await super().answer(request)
            now = int(time.time())
            payload = dict(iss=self.issuer, aud=self.app, sub=self.subject, nonce=self.nonce, iat=now, exp=now+120)
            if self.problem == "audiences":
                payload["aud"] = [self.app, random()]
            if self.problem == "azp":
                payload["azp"] = random()
            if self.problem in payload and self.problem != "azp":
                payload[self.problem] = now-60 if self.problem == "exp" else random()
            signing = ".".join(map(b64, map(compact, [dict(kid=self.app, alg="RS256"), payload])))
            signer = self.platform if self.problem == "signature" else self.signer
            signed = signing + "." + b64(base64.b64decode(rsa_sign(signer, signing.encode())))
            return web.json_response(dict(json.loads(data.body), id_token=signed))
        if path == "/directory":
            return web.json_response(dict(data=[dict(id="internal"),dict(id="raster"),dict(id="unlisted")]),
                                     status=200 if self.directory else 503)
        if path == "/usage":
            assert request.headers["chatgpt-account-id"] == self.subject
            return web.json_response(dict(account_id=self.subject, plan_type=self.plan,
                                     rate_limit=dict(primary_window=dict(used_percent=98))),
                                     status=200 if self.directory else 503)
        if path == "/v1/images/generations":
            assert request.headers["Authorization"].split()[-1] == self.access
            assert (await request.json())["model"] == "raster"
            self.image_count += 1
            self.started.set()
            await asyncio.wait_for(self.send_image.wait(), 12)
            return web.json_response(dict(data=[dict(b64_json=encode(png()))]))
        return await super().answer(request)


async def oidc(mock, buyer):
    for mock.problem in ("issuer", "nonce", "aud", "audiences", "azp", "signature", "exp", "sub"):
        await authorize(mock, buyer, "oidc", "bind", status=403)
    mock.problem = None
    await authorize(mock, buyer, "oidc", "bind")
    mock.signer = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    fresh = Console(buyer.client, buyer.origin)
    await authorize(mock, fresh, "oidc", "login", status=201)
    assert (await fresh.api("me"))["id"] == (await buyer.api("me"))["id"]


async def templates(admin, buyer):
    path = "admin/templates/register/zh"
    await buyer.api(path, status=403)
    english = (await admin.api("admin/templates/register/en"))["template"]
    assert "{code}" not in (await admin.api("admin/templates/preview", english))["preview"]
    template = (await admin.api(path))["template"]
    await admin.api("admin/templates/preview", dict(template, body="{code} {unknown}"), status=400)
    template["title"] = "确认邮箱"
    assert "{code}" not in (await admin.api("admin/templates/preview", template))["preview"]
    await admin.api("admin/templates", template, method="PUT", status=204)
    updated = (await admin.api(path))["template"]
    assert updated["title"] == template["title"]
    await admin.api(path+"/restore",dict(revision="0"),status=412)
    await admin.api(path+"/restore",dict(revision=updated["revision"]),status=204)
    restored = await admin.api(path)
    assert restored["template"]["title"] == restored["defaults"]["title"]


async def operations(mock, admin, buyer, db, user):
    group = (await admin.api("admin/groups", dict(name="P1", platform="openai", models=["public", "picture"],
                             member_ids=[user], mixed=False), status=201))["id"]
    account = (await admin.api("admin/accounts", dict(name="provider", platform="openai", access_mode="oauth",
                group_ids=[group], capacity=2, enabled=True, cost_multiplier="0.5"), status=201))["id"]
    mock.plan = "team"
    await authorize(mock, admin, "openai", "account", account=account, status=403)
    assert not db.execute("SELECT 1 FROM account_authorizations WHERE account_id=%s", (account,)).fetchone()
    mock.plan = "plus"
    await authorize(mock, admin, "openai", "account", account=account)
    path = "admin/accounts/"+account
    await admin.api(path+"/health", {})
    monitor = await admin.api(path+"/monitor")
    assert monitor["proposed"] == ["native","picture","public"]
    assert monitor["samples"][0]["remaining_percent"] == 2 and monitor["samples"][0]["fresh"]
    await buyer.api(path+"/monitor", status=403)
    assert (await buyer.api("availability"))[0]["healthy"] == 1
    assert not await admin.api("availability")
    update = dict(accounts=[dict(id=account,revision=monitor["revision"])], seconds=120, paused_until=None, proxy=None)
    await admin.api("admin/accounts/policy", dict(update, seconds=59), method="PUT", status=400)
    await admin.api("admin/accounts/policy", dict(update, proxy="restricted"), method="PUT", status=412)
    await admin.api("admin/accounts/policy", update, method="PUT", status=204)
    await admin.api(path+"/health", {})
    monitor = await admin.api(path+"/monitor")
    assert monitor["seconds"] == 120 and monitor["next"]
    sync = dict(models=monitor["proposed"],sampled=monitor["sampled"])
    await admin.api(path+"/models", dict(sync,models=["unlisted"]), method="PUT", status=412)
    await admin.api(path+"/models", sync, method="PUT", status=204)
    mock.directory = False
    await admin.api(path+"/health", {})
    latest = await admin.api(path+"/monitor")
    assert latest["samples"][0]["status"] == "unavailable"
    assert (await buyer.api("availability"))[0]["unknown"] == 1
    assert latest["applied"] == sync["models"] and latest["proposed"] == sync["models"]
    assert not latest["samples"][0]["fresh"] and latest["samples"][0].get("remaining_percent") is None
    await admin.api(path+"/models", sync, method="PUT", status=412)
    mock.directory = True
    await admin.api(path+"/health", {})
    await admin.api("admin/candidates/rebuild", {})
    state = await admin.api(path+"/monitor")
    assert state["rebuilt_at"] and state["snapshot_revision"] == state["candidate_revision"]
    old = db.execute("SELECT revision FROM candidate_snapshots WHERE account_id=%s",(account,)).fetchone()[0]
    db.execute("INSERT INTO candidate_events(account_id,revision) VALUES(%s,0)",(account,))
    db.execute("SELECT refresh_candidates(false)")
    assert db.execute("SELECT revision FROM candidate_snapshots WHERE account_id=%s",(account,)).fetchone()[0] == old
    await admin.api("admin/adjustments", dict(owner_id=user, change=dict(currency="USD", amount="200"),reason="operations"),status=201)
    for model,dimension,unit in [("public","total_tokens","token"),("picture","images","image")]:
        price = dict(group_id=group, model=model, model_basis="upstream", source="explicit", dimension=dimension,
                     unit=unit, denominator="1", price=dict(amount="1", currency="USD"), units_from="0",
                     multipliers=[], timezone="UTC", to="2100-01-01T00:00:00Z")
        price["from"] = "2020-01-01T00:00:00Z"
        await admin.api("admin/prices", dict(price, model="unmapped"), status=422)
        await admin.api("admin/prices", price, status=201)
    grant = await buyer.key(group)
    base = "admin/groups/"+group
    await admin.api(base+"/factors",dict(user_ids=[user],factor="-1"),method="PUT", status=400)
    for factor in ("0.8", None, "0.8"):
        await admin.api(base+"/factors", dict(user_ids=[user], factor=factor), method="PUT", status=204)
        membership, = (await buyer.api("me/overview"))["groups"]
        assert Decimal(membership["price_factor"]) == Decimal(factor or "1")
    dispatch = await admin.api(base+"/dispatch")
    dispatch.update(min_margin_bps=2000,buffer_bps=500,rules=[dict(cause="upstream_limit",public_status=503,retry_seconds=11)])
    rule, = dispatch["rules"]
    for invalid in ([rule,rule], [dict(rule,public_status=502)], [dict(rule,cause="admission")]):
        await admin.api(base+"/dispatch",dict(dispatch,rules=invalid),method="PUT",status=400)
    await admin.api(base+"/dispatch",dispatch,method="PUT",status=204)
    await admin.api(base+"/dispatch",dispatch,method="PUT",status=412)
    await admin.api("admin/alerts",dict(group_id=group,threshold=1),method="PUT",status=204)
    assert (await admin.api("admin/alerts"))["rules"]
    await buyer.api("admin/traffic",status=403)
    await admin.api("capabilities?group_id="+group, status=403)
    headers = {"x-api-key":grant["delivery"],"x-nextapi-affinity":random()}
    async with buyer.client.get(buyer.origin+"/v1/usage",headers=headers) as res:
        assert Decimal((await res.json())["price_factor"]) == Decimal("0.8")
    for factor, expected in [("0.6", []), ("0.8", ["public"])]:
        await admin.api(base+"/factors",dict(user_ids=[user],factor=factor),method="PUT",status=204)
        async with buyer.client.get(buyer.origin+"/v1/models",headers=headers) as res:
            assert [row["id"] for row in (await res.json())["data"]] == expected
        catalog = await buyer.api("capabilities?group_id="+group)
        assert [m for entry in catalog["entries"] for m in entry["models"]] == expected
    for prompt,status in (("hello",200),("second",200),("limited",503)):
        data = dict(model="public",messages=[dict(role="user",content=prompt)],max_tokens=16)
        async with buyer.client.post(buyer.origin+"/v1/chat/completions",json=data,headers=headers) as res:
            assert res.status == status, (res.status,status)
            if status==200:
                headers["x-nextapi-previous-call"] = res.headers["x-call-id"]
            else:
                assert res.headers["retry-after"] == "11" and mock.subject not in await res.text()
    traffic = await admin.api("admin/traffic?group_id="+group)
    assert Decimal(traffic["charged"]) == Decimal("12.8") and traffic["errors"][0]["cause"]=="upstream_limit"
    assert mock.access not in str(traffic)
    detail = "admin/calls/" + traffic["errors"][0]["call_id"]
    await buyer.api(detail, status=403)
    diagnostic = await admin.api(detail)
    assert diagnostic["attempts"][0]["account_id"] == account and diagnostic["stages"]
    assert mock.access not in str(diagnostic) and mock.subject not in str(diagnostic)
    scoped = await admin.api("admin/traffic?user_id="+user+"&grant_id="+grant["identity"]["id"])
    assert scoped["calls"] == traffic["calls"] and scoped["total"] == len(scoped["calls"]) == 3
    assert sum(h["requests"] for h in scoped["hours"]) == 3
    empty = await admin.api("admin/traffic?user_id="+(await admin.api("me"))["id"])
    assert not (empty["total"] or empty["calls"] or empty["hours"] or empty["errors"])
    await admin.api("admin/alerts/"+traffic["errors"][0]["call_id"],"resolve_error",status=204)
    assert (await admin.api("admin/traffic"))["errors"][0]["resolved"]
    failure, = await buyer.api("me/errors")
    assert failure["category"]=="unavailable" and failure["call_id"]==traffic["errors"][0]["call_id"]
    assert set(failure)=={"call_id","at","duration_ms","category"} and not await admin.api("me/errors")
    return grant


async def subscriptions(admin, buyer, db, user, grant):
    group = grant["identity"]["group_ids"][0]
    plan = dict(user_id=user, group_id=group, days=2, timezone="UTC", daily=dict(amount="50",currency="USD"))
    path = "admin/subscriptions"
    created = await admin.api(path,plan,status=201)
    row, = (await admin.api(path+"?group_id="+group+"&user_id="+user))["items"]
    assert created["id"]==row["id"] and created["revision"]==row["revision"]
    assert not (await admin.api(path+"?user_id=1"))["items"]
    await buyer.api(path,status=403)
    path += "/"+row["id"]
    change = dict(revision=row["revision"],revoked=True)
    op = random()
    await buyer.api(path, change,method="PUT",status=403)
    for _ in range(2):
        await admin.api(path,change,method="PUT",operation=op,status=204)
    await admin.api(path,change,method="PUT",status=412)
    cancelled, = (await buyer.api("subscriptions"))["items"]
    assert cancelled["revoked"] and cancelled["windows"]==row["windows"]
    await admin.api(path,dict(revision=cancelled["revision"],revoked=False),method="PUT",status=204)
    restored, = (await buyer.api("subscriptions"))["items"]
    assert not restored["revoked"] and restored["windows"]==row["windows"]
    assert db.execute("SELECT count(*) FROM subscription_periods").fetchone()==(1,)


async def images(mock, admin, buyer, db, key):
    grant = key["identity"]["id"]
    await buyer.api("admin/image-stores/check", {}, status=403)
    await admin.api("admin/image-stores/check",{},status=204)
    await admin.api("admin/image-stores",dict(action="create",name="daily",retention_hours=4),method="PUT",status=204)
    assert len(await admin.api("admin/image-stores")) == 2
    body = dict(grant_id=grant,request=dict(model="picture",prompt=random(),n=3))
    await buyer.api("images", dict(body, request=dict(body["request"], size="512x512")), status=400)
    assert not mock.image_count and Decimal((await buyer.api("wallet"))["held"]) == 0
    op = random()
    job = await buyer.api("images",body,operation=op,status=202)
    await asyncio.wait_for(mock.started.wait(),5)
    assert job == await buyer.api("images",body,operation=op,status=202)
    assert Decimal((await buyer.api("wallet"))["held"]) == Decimal("2.4")
    path = "images/"+grant+"/"+job["id"]
    await admin.api(path,"cancel_batch",status=404)
    await buyer.api(path,"cancel_batch",status=204)
    await buyer.api(path,"cancel_batch",status=204)
    assert Decimal((await buyer.api("wallet"))["held"]) == Decimal("0.8")
    mock.send_image.set()
    async with asyncio.timeout(12):
        while True:
            rows = await buyer.api("images?batch="+job["id"])
            if not any(r["status"]=="sending" for r in rows):
                break
            await asyncio.sleep(0.1)
    assert sorted(r["status"] for r in rows)==["cancelled","cancelled","completed"]
    assert mock.image_count==1 and Decimal((await buyer.api("wallet"))["held"])==0
    url = buyer.origin+"/api/v2/"+path
    await admin.api(path+"/archive", status=404)
    async with buyer.client.get(url+"/archive",cookies=buyer.session) as res:
        assert res.status==200
        with zipfile.ZipFile(io.BytesIO(await res.read())) as z:
            assert z.namelist()==[job["id"]+".png"] and z.testzip() is None
    previous, = (s for s in await admin.api("admin/image-stores") if not s["active"])
    await admin.api("admin/image-stores",dict(action="activate",id=previous["id"]),method="PUT",status=204)
    async with buyer.client.get(url+"/content",cookies=buyer.session) as res:
        assert res.status==200 and res.content_type=="image/png" and (await res.read()).startswith(b"\x89PNG")
    await admin.api(path+"/content",status=404)
    await buyer.api(path,"delete_output",status=204)
    await buyer.api(path+"/content",status=404)
    headers = {"x-api-key":key["delivery"],"Idempotency-Key":random()}
    async with buyer.client.post(buyer.origin+"/v1/images/generations",headers=headers,
                                 json=dict(model="picture",prompt=random())) as res:
        assert res.status==200
        result = await res.json()
        assert base64.b64decode(result["data"][0]["b64_json"]).startswith(b"\x89PNG")
    db.execute("""UPDATE image_jobs SET expires_at=now()-interval '2 seconds',retain_until=now()-interval '1 second'
                  WHERE call_id=%s""",(result["id"],))
    await buyer.api("images/"+grant+"/"+result["id"]+"/content",status=404)
    async with asyncio.timeout(10):
        while db.execute("SELECT count(*) FROM image_jobs WHERE output IS NOT NULL").fetchone()[0]:
            await asyncio.sleep(0.1)
    assert db.execute("SELECT count(*) FROM image_jobs WHERE sealed IS NOT NULL OR output IS NOT NULL").fetchone()==(0,)


async def notifications(admin, buyer, db, user):
    balance = Decimal((await buyer.api("wallet"))["booked"])
    for target in (Decimal("0.8"), Decimal("0.5")):
        await admin.api("admin/adjustments", dict(owner_id=user, reason="low balance",
                        change=dict(currency="USD", amount=str(target-balance))), status=201)
        balance = target
    # Let the production maintenance worker process alerts, notices and retention together.
    old, = db.execute("""UPDATE probe_samples SET sampled_at=now()-interval '31 days'
        WHERE id=(SELECT min(id) FROM probe_samples) RETURNING id""").fetchone()
    async with asyncio.timeout(45):
        while db.execute("SELECT 1 FROM probe_samples WHERE id=%s", (old,)).fetchone():
            await asyncio.sleep(1)
    assert db.execute("SELECT 1 FROM audit WHERE action='telemetry_expired'").fetchone()
    assert {n["kind"] for n in await admin.api("inbox")} == {"quota_low"}
    assert {n["kind"] for n in await buyer.api("inbox")} == {"subscription_ending", "low_balance"}
    assert not db.execute("SELECT 1 FROM inbox GROUP BY owner_id,kind,resource_id,bucket HAVING count(*)>1").fetchone()
    assert Decimal((await buyer.api("wallet"))["booked"]) == balance
    event, = (await admin.api("admin/alerts"))["events"]
    assert event["failures"] == 1 and not event["resolved"]
    await admin.api("admin/alerts/"+event["id"], "resolve_alert", status=204)
    assert (await admin.api("admin/alerts"))["events"][0]["resolved"]


async def main():
    mock = Provider()
    upstream = web.Application()
    upstream.router.add_route("*","/{path:.*}",mock.answer)
    runner = web.AppRunner(upstream,access_log=None)
    await runner.setup()
    await web.TCPSite(runner,HOST,mock.port).start()
    try:
        with instance(mock) as (origin, users, db, _):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin,buyer = Console(client,origin),Console(client,origin)
                await admin.login(users[0])
                user = await buyer.login(users[1])
                await oidc(mock,buyer)
                await templates(admin,buyer)
                grant = await operations(mock,admin,buyer,db,user)
                await images(mock,admin,buyer,db,grant)
                await subscriptions(admin,buyer,db,user,grant)
                await notifications(admin,buyer,db,user)
                print("OIDC, templates, monitoring, routing, telemetry, batch settlement, alerts and inbox passed")
    finally:
        await runner.cleanup()


if __name__=="__main__":
    asyncio.run(main())
