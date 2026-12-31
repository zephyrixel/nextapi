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


# These groups exist before identity grants and proxy policies refer to them.
PUBLIC_GROUP, PRIVATE_GROUP = 10001, 10002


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
    reported_account = None
    image_count = 0

    def config(self, origin):
        cfg = super().config(origin)
        self.issuer = self.base + "/oidc"
        cfg["oauth"]["oidc"] = dict(platform="oidc", issuer=self.issuer, scope="openid", allow_registration=True,display_name_field="nickname",
            client_id=self.app, client_secret=self.secret, authorize_url=self.issuer + "/authorize",
            token_url=self.issuer + "/exchange", resource_url=self.issuer + "/profile")
        upstream = cfg["oauth"]["openai"]
        upstream.update(models_url=self.base + "/directory", quota_url=self.base + "/usage",
                        personal_account=self.subject)
        upstream["models"]["picture"] = dict(upstream="raster", context_tokens=1, operations=["images"])
        self.started = asyncio.Event()
        self.send_image = asyncio.Event()
        cfg["publication"] = dict(public_groups=[PUBLIC_GROUP], first_binding_group=PUBLIC_GROUP,
                                  external_group=PRIVATE_GROUP)
        cfg["proxies"] = {name: dict(url=self.base, groups=[group]) for name, group in
                          (("restricted", PRIVATE_GROUP), ("primary", PUBLIC_GROUP), ("backup", PUBLIC_GROUP))}
        return cfg

    async def answer(self, request):
        path = request.path
        if path.endswith("/openid-configuration"):
            return web.json_response(dict(issuer=self.base if self.problem == "issuer" else self.issuer,
                authorization_endpoint=self.issuer + "/authorize", token_endpoint=self.issuer + "/exchange",
                userinfo_endpoint=self.issuer + "/profile", jwks_uri=self.issuer + "/keys",
                id_token_signing_alg_values_supported=["RS256"]))
        if path == "/oidc/profile":
            return web.json_response(dict(sub=self.subject,nickname="Mapped profile"))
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
            if self.problem == "timeout":
                await asyncio.sleep(12)
            assert request.headers["chatgpt-account-id"] == self.subject
            return web.json_response(dict(account_id=self.reported_account or self.subject, plan_type=self.plan,
                                     rate_limit=dict(primary_window=dict(used_percent=98))),
                                     status=200 if self.directory else 503)
        if path == "/v1/images/edits":
            reader=await request.multipart()
            fields={part.name:bytes(await part.read()) async for part in reader}
            assert fields["image"].startswith(b"\x89PNG") and fields["model"]==b"raster"
            return web.json_response(dict(data=[dict(b64_json=encode(png()))]))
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
    subject=mock.subject
    mock.subject=random()
    new=Console(buyer.client,buyer.origin)
    await authorize(mock,new,"oidc","register",status=201)
    profile = await new.api("me")
    assert profile["display_name"] == "Mapped profile" and profile["groups"] == [str(PRIVATE_GROUP)]
    assert (await buyer.api("me"))["groups"] == [str(PUBLIC_GROUP)]
    mock.subject=subject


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


async def proxy_selection(admin, account, group, db):
    peer = await admin.api("admin/accounts", dict(name="standby", platform="openai", access_mode="oauth",
                           group_ids=[group], capacity=1, enabled=False, cost_multiplier="1"), status=201)
    page = await admin.api("admin/accounts")
    assert not page["next_cursor"] and {r["id"] for r in page["items"]} == {account, peer["id"]}
    items = [dict(id=r["id"], revision=r["revision"]) for r in page["items"]]
    update = dict(accounts=items, seconds=120, proxy="*")
    path = "admin/accounts/policy"
    # Both transports have successful probes. Make the backup observation stale.
    db.execute("UPDATE probe_samples SET sampled_at=now()-interval '25 hours' WHERE proxy_name='backup'")
    stale = dict(items[1], revision=str(int(items[1]["revision"])+1))
    await admin.api(path, dict(update, accounts=[items[0], stale]), method="PUT", status=412)
    op = random()
    for _ in range(2):
        await admin.api(path, update, method="PUT", operation=op, status=204)
    for item in items:
        current = await admin.api("admin/accounts/"+item["id"]+"/monitor")
        assert current["proxy"] == "primary" and current["seconds"] == 120
        item["revision"] = current["revision"]
    assert len(await admin.api("admin/accounts/activity?ids="+account+","+peer["id"])) == 2
    # Change only the source, then copy its published plan onto the standby.
    source, target = sorted(items, key=lambda row: row["id"] != account)
    await admin.api(path, dict(accounts=[source], seconds=300, proxy="backup"), method="PUT", status=204)
    view = "admin/accounts/"+account+"/monitor"
    plan = await admin.api(view)
    copied = {k: plan[k] for k in ("seconds", "proxy", "paused_until")}
    await admin.api(path, dict(accounts=[target], **copied), method="PUT", status=204)
    standby = await admin.api("admin/accounts/"+target["id"]+"/monitor")
    assert (standby["seconds"], standby["proxy"], standby["samples"]) == (300, "backup", [])
    assert (await admin.api(view))["revision"] == plan["revision"]
    source["revision"], target["revision"] = plan["revision"], standby["revision"]
    await admin.api(path, dict(accounts=items, seconds=None, proxy=None), method="PUT", status=204)


async def operations(mock, admin, buyer, db, user):
    group = str(PUBLIC_GROUP)
    account = (await admin.api("admin/accounts", dict(name="provider", platform="openai", access_mode="oauth",
                group_ids=[group], capacity=2, enabled=True, cost_multiplier="0.5"), status=201))["id"]
    mock.reported_account = random()
    await authorize(mock, admin, "openai", "account", account=account, status=403)
    mock.reported_account = None
    mock.plan = "team"
    await authorize(mock, admin, "openai", "account", account=account, status=403)
    assert not db.execute("SELECT 1 FROM account_authorizations WHERE account_id=%s", (account,)).fetchone()
    assert not db.execute("SELECT 1 FROM account_authorizations WHERE account_id=%s", (account,)).fetchone()
    mock.plan = "plus"
    await authorize(mock, admin, "openai", "account", account=account)
    assert db.execute("SELECT provider FROM account_authorizations WHERE account_id=%s", (account,)).fetchone() == ("openai",)
    exported = json.dumps(await admin.api("admin/resources"))
    assert all(value not in exported for value in (mock.subject, mock.access, mock.refresh))
    path = "admin/accounts/"+account
    await admin.api(path+"/health", {})
    monitor = await admin.api(path+"/monitor")
    assert monitor["proposed"] == ["native","picture","public"]
    assert monitor["samples"][0]["remaining_percent"] == 2 and monitor["samples"][0]["fresh"]
    await buyer.api(path+"/monitor", status=403)
    await buyer.api("admin/proxies",status=403)
    route=dict(name="@regional",transport="primary",fallback="backup",expires_at="2020-01-01T00:00:00Z")
    await admin.api("admin/proxies",route,method="PUT",status=204)
    entry,=(await admin.api("admin/proxies"))["routes"]
    await buyer.api("admin/mail/probe",dict(deliver=False),status=403)
    await admin.api("admin/mail/probe",dict(deliver=False),status=422)
    await admin.api("admin/mail/probe",dict(deliver=True,recipient="anywhere"),status=400)
    assert (await buyer.api("availability"))[0]["healthy"] == 1
    assert not await admin.api("availability")
    update = dict(accounts=[dict(id=account,revision=monitor["revision"])], seconds=120, paused_until=None, proxy=None)
    await admin.api("admin/accounts/policy", dict(update, seconds=59), method="PUT", status=400)
    await admin.api("admin/accounts/policy", dict(update, proxy="restricted"), method="PUT", status=412)
    await admin.api("admin/accounts/policy", dict(update, proxy=entry["name"]), method="PUT", status=204)
    await admin.api("admin/proxies/"+entry["id"], method="DELETE", rev=entry["revision"], status=409)
    # Expiry selects the allowed backup. Renewing the route restores the primary.
    for transport in ("backup", "primary"):
        if transport == "primary":
            await admin.api("admin/proxies", dict(entry, expires_at=None), method="PUT", status=204)
            await admin.api("admin/proxies", entry, method="PUT", status=412)
            await admin.api(path+"/health", {})
        else:
            # The policy makes the first check due immediately. Let the worker claim it.
            async with asyncio.timeout(45):
                while not db.execute("""SELECT 1 FROM probe_samples WHERE account_id=%s
                                      AND origin='scheduled' AND proxy_name='backup'""", (account,)).fetchone():
                    await asyncio.sleep(1)
        monitor = await admin.api(path+"/monitor")
        assert monitor["seconds"] == 120 and monitor["next"]
        assert monitor["samples"][0]["proxy"] == transport and monitor["samples"][0]["status"] == "healthy"
        directory = await admin.api("admin/proxies")
        quality = next(t for t in directory["transports"] if t["name"] == transport)
        assert quality["succeeded"] and quality["p95_ms"] is not None
    expired = dict(directory["routes"][0], fallback=None, expires_at=entry["expires_at"])
    await admin.api("admin/proxies", expired, method="PUT", status=204)
    assert (await admin.api(path+"/health", {}))["status"] == "unavailable"
    assert (await buyer.api("availability"))[0]["unknown"] == 1
    directory = await admin.api("admin/proxies")
    update["accounts"][0]["revision"] = monitor["revision"]
    await admin.api("admin/accounts/policy", dict(update, seconds=None), method="PUT", status=204)
    await admin.api("admin/proxies/"+entry["id"], method="DELETE", rev=directory["routes"][0]["revision"], status=204)
    assert not (await admin.api("admin/proxies"))["routes"]
    await admin.api(path+"/health", {})
    monitor = await admin.api(path+"/monitor")
    assert monitor["seconds"] is None and monitor["proxy"] is None
    await proxy_selection(admin, account, group, db)
    await admin.api(path+"/health", {})
    monitor = await admin.api(path+"/monitor")
    db.execute("UPDATE accounts SET enabled=false WHERE id=%s", (account,))
    await admin.api(path+"/health", {}, status=409)
    db.execute("UPDATE accounts SET enabled=true WHERE id=%s", (account,))
    assert (await admin.api(path+"/monitor"))["samples"] == monitor["samples"]
    stale = dict(models=monitor["proposed"], sampled=monitor["sampled"])
    await admin.api(path+"/models", stale, method="PUT", status=412)
    await admin.api(path+"/health", {})
    monitor = await admin.api(path+"/monitor")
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
    mock.problem = "timeout"
    assert (await admin.api(path+"/health", {}))["status"] == "unavailable"
    timed_out = (await admin.api(path+"/monitor"))["samples"][0]
    assert timed_out["duration_ms"] >= 9000 and not timed_out["fresh"]
    assert timed_out.get("remaining_percent") is None and (await buyer.api("availability"))[0]["unknown"] == 1
    mock.problem = None
    await admin.api(path+"/health", {})
    await admin.api("admin/candidates/rebuild", {})
    state = await admin.api(path+"/monitor")
    assert state["rebuilt_at"] and state["snapshot_revision"] == state["candidate_revision"]
    old = db.execute("SELECT revision FROM candidate_snapshots WHERE account_id=%s",(account,)).fetchone()[0]
    db.execute("INSERT INTO candidate_events(account_id,revision) VALUES(%s,0)",(account,))
    db.execute("SELECT refresh_candidates(false)")
    assert db.execute("SELECT revision FROM candidate_snapshots WHERE account_id=%s",(account,)).fetchone()[0] == old
    await admin.api("admin/adjustments", dict(owner_id=user, change=dict(currency="USD", amount="200"),reason="operations"),status=201)
    platform, = db.execute("SELECT id::text FROM platforms WHERE name='openai'").fetchone()
    for scope, resource in (("platform", platform), ("account", account)):
        account_limit = await admin.api("admin/limits", dict(scope_kind=scope, scope_id=resource, period="day",
                               ceiling=dict(amount="500", currency="USD")), status=201)
    assert not (await admin.api("me/overview"))["platform_quotas"]
    for model,dimension,unit in [("public","total_tokens","token"),("picture","images","image")]:
        price = dict(group_id=group, model=model, model_basis="upstream", source="explicit", dimension=dimension,
                     unit=unit, denominator="1", price=dict(amount="1", currency="USD"), units_from="0",
                     multipliers=[], timezone="UTC", to="2100-01-01T00:00:00Z")
        price["from"] = "2020-01-01T00:00:00Z"
        await admin.api("admin/prices", dict(price, model="unmapped"), status=422)
        await admin.api("admin/prices", price, status=201)
        hidden = dict(price, group_id=str(PRIVATE_GROUP), price=dict(amount="7", currency="USD"))
        await admin.api("admin/prices", hidden, status=201)
    anonymous = Console(buyer.client, buyer.origin)
    prices = (await anonymous.api("public/content"))["prices"]
    assert {p["model"] for p in prices} == {"public", "picture"}
    assert all(Decimal(p["price"]) == 1 and "group_id" not in p for p in prices)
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
    rule, = (await admin.api("admin/alerts"))["rules"]
    muted=dict(rule,muted_until="2099-01-01T00:00:00Z")
    await admin.api("admin/alerts",muted,method="PUT",status=204)
    await admin.api("admin/alerts",muted,method="PUT",status=412)
    current,=(await admin.api("admin/alerts"))["rules"]
    assert current["muted_until"] and current["revision"]!=rule["revision"]
    await admin.api("admin/alerts",dict(current,muted_until=None),method="PUT",status=204)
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
    quota, = (await buyer.api("me/overview"))["platform_quotas"]
    assert quota["platform"] == "openai" and quota["period"] == "day"
    assert [Decimal(quota[k]) for k in ("used", "held", "ceiling")] == [Decimal("12.8"), 0, 500]
    query = "admin/accounts/activity?ids="+account
    await buyer.api(query, status=403)
    activity, = await admin.api(query)
    assert activity["id"] == account and activity["tokens"] == "16" and activity["attempts"] == 3
    assert Decimal(activity["cost_usd"]) == db.execute("SELECT sum(cost) FROM attempts WHERE account_id=%s",
                                                       (account,)).fetchone()[0]
    reset = path+"/limits/"+account_limit["id"]+"/reset"
    await buyer.api(reset, {}, status=403)
    operation = random()
    replacement = await admin.api(reset, {}, operation=operation)
    assert replacement == await admin.api(reset, {}, operation=operation)
    await admin.api(reset, {}, status=412)
    assert replacement["id"] != account_limit["id"]
    assert db.execute("SELECT used FROM quota_windows WHERE generation=%s AND scope_kind='account'",
                      (account_limit["id"],)).fetchone() == (Decimal("12.8"),)
    assert db.execute("SELECT count(*) FROM audit WHERE action='account_quota_reset' AND subject=%s",
                      (account,)).fetchone() == (1,)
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
    failure_path="me/errors/"+failure["call_id"]
    assert await buyer.api(failure_path)==failure
    await admin.api(failure_path,status=404)
    await admin.api("admin/error-visibility",False,method="PUT",status=204)
    assert not await buyer.api("me/errors")
    await buyer.api(failure_path,status=404)
    await admin.api("admin/error-visibility",True,method="PUT",status=204)
    await buyer.api("admin/metrics",status=403)
    db.execute("INSERT INTO account_groups(account_id,group_id) VALUES(%s,%s)", (account, PRIVATE_GROUP))
    private = await admin.api("admin/metrics?group_id="+str(PRIVATE_GROUP))
    assert private["current"]["capacity"] == 2 and not private["models"]
    metrics=await admin.api("admin/metrics?group_id="+group)
    assert metrics["current"]["capacity"]==2 and metrics["current"]["accounts"]==1
    assert metrics["current"]["health_percent"] in (0, 100) and metrics["current"]["qps"] > 0
    dist,=metrics["models"]
    assert sum(dist[k] for k in ("under_100_ms","from_100_to_500_ms","from_500_to_2000_ms","at_least_2000_ms","pending"))==3
    assert dist["platform"]=="openai" and dist["tokens"]==16 and dist["failed"]==1
    async with buyer.client.ws_connect(admin.origin+"/api/v2/admin/metrics/live",origin=admin.origin,
            headers={"Cookie":"; ".join(k+"="+v for k,v in admin.session.items())}) as socket:
        sample=await socket.receive_json(timeout=4)
        assert sample["capacity"]==2 and sample["accounts"]==1 and sample["active"]==0
    async with buyer.client.get(buyer.origin+"/v1/usage",headers=headers) as response:
        assert {r["model"] for r in (await response.json())["rates"]}=={"public","picture"}
    db.execute("INSERT INTO model_pauses VALUES(%s,'other','permission',NULL) ON CONFLICT DO NOTHING",(account,))
    await admin.api(path+"/clear-limit","other",status=422)
    await admin.api(path+"/clear-limit","public",status=204)
    assert db.execute("SELECT reason FROM model_pauses WHERE account_id=%s AND model='other'",(account,)).fetchone()==("permission",)
    # A strong previous call must fail before sending, even when error mapping applies.
    db.execute("UPDATE accounts SET paused_until=now()+interval '1 hour' WHERE id=%s",(account,))
    before=len(mock.sent)
    async with buyer.client.post(buyer.origin+"/v1/chat/completions",json=data,headers=headers) as response:
        assert response.status==422
    dispatch = await admin.api(base+"/dispatch")
    dispatch["rules"].append(dict(cause="no_candidate", public_status=429, retry_seconds=13))
    await admin.api(base+"/dispatch", dispatch, method="PUT", status=204)
    del headers["x-nextapi-previous-call"]
    async with buyer.client.post(buyer.origin+"/v1/chat/completions", json=data, headers=headers) as response:
        assert response.status == 429 and response.headers["retry-after"] == "13"
        public = await response.text()
        assert "no_candidate" not in public and mock.subject not in public
    assert len(mock.sent)==before
    db.execute("UPDATE accounts SET paused_until=NULL WHERE id=%s",(account,))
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
    stores = "admin/image-stores"
    await buyer.api(stores, status=403)
    await buyer.api("admin/image-stores/check", {}, status=403)
    await admin.api("admin/image-stores/check",{},status=204)
    await admin.api(stores, dict(action="create", name="daily", retention_hours=4), method="PUT", status=204)
    (original_id,), (daily_id,) = db.execute("SELECT id FROM image_stores ORDER BY id").fetchall()
    previous = dict(id=str(original_id), name="PostgreSQL", retention_hours=24, active=False, objects=0)
    daily = dict(id=str(daily_id), name="daily", retention_hours=4, active=True, objects=0)
    assert await admin.api(stores) == [previous, daily]
    remove=dict(action="delete",id=daily["id"])
    await admin.api(stores, remove, method="PUT", status=409)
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
    # A worker may claim any unlocked item. Only batch operations use the batch id.
    completed, = (row for row in rows if row["status"] == "completed")
    assert completed["batch_id"] == job["id"]
    item = "images/"+grant+"/"+completed["id"]
    url = buyer.origin+"/api/v2/"+path
    await admin.api(path+"/archive", status=404)
    async with buyer.client.get(url+"/archive",cookies=buyer.session) as res:
        assert res.status==200
        with zipfile.ZipFile(io.BytesIO(await res.read())) as z:
            assert z.namelist() == [completed["id"]+".png"] and z.testzip() is None
            archived = z.read(z.namelist()[0])
    # The two cancelled jobs do not count towards the completed object's store.
    assert await admin.api(stores) == [previous, dict(daily, objects=1)]
    await admin.api(stores, dict(action="activate", id=previous["id"]), method="PUT", status=204)
    async with buyer.client.get(buyer.origin+"/api/v2/"+item+"/content",cookies=buyer.session) as res:
        assert res.status==200 and res.content_type=="image/png" and (await res.read()) == archived
    await admin.api(item+"/content",status=404)
    await admin.api(stores, remove, method="PUT", status=409)
    for _ in range(2):
        await buyer.api(path,"delete_batch",status=204)
    await admin.api(stores, remove, method="PUT", status=204)
    assert await admin.api(stores) == [dict(previous, active=True)]
    await buyer.api(item,"delete_output",status=204)
    await buyer.api(item+"/content",status=404)
    headers = {"x-api-key":key["delivery"],"Idempotency-Key":random()}
    async with buyer.client.post(buyer.origin+"/v1/images/generations",headers=headers,
                                 json=dict(model="picture",prompt=random())) as res:
        assert res.status==200
        result = await res.json()
        assert base64.b64decode(result["data"][0]["b64_json"]).startswith(b"\x89PNG")
    async def edit(data, status):
        form=aiohttp.FormData({"model":"picture","prompt":"retry"})
        form.add_field("image",data,content_type="image/png",filename="input.png")
        async with buyer.client.post(buyer.origin+"/v1/images/edits",headers={**headers,"Idempotency-Key":random()},data=form) as res:
            assert res.status==status,(res.status,status)
            if status==200:
                return (await res.json())["id"]
    before=db.execute("SELECT count(*) FROM image_jobs").fetchone()
    await edit(b"invalid",400)
    await edit(bytes(8*1024*1024+1),400)
    assert db.execute("SELECT count(*) FROM image_jobs").fetchone()==before
    edited=await edit(png(),200)
    async with buyer.client.post(buyer.origin+"/v1/responses",headers={**headers,"Idempotency-Key":random()},
            json=dict(model="picture",input="draw",tools=[dict(type="image_generation")])) as res:
        assert res.status==200,res.status
        image=await res.json()
        assert image["output"][0]["type"]=="image_generation_call" and image["output"][0]["result"]
    for key_id in (image["id"],edited):
        await buyer.api("images/"+grant+"/"+key_id,"delete_batch",status=204)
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
    event = (await admin.api("admin/alerts"))["events"][0]
    assert event["failures"] >= 1 and not event["resolved"]
    assert not db.execute("SELECT 1 FROM alert_events GROUP BY rule_id,bucket HAVING count(*)>1").fetchone()
    await admin.api("admin/alerts/"+event["id"], "resolve_alert", status=204)
    assert any(e["id"] == event["id"] and e["resolved"] for e in (await admin.api("admin/alerts"))["events"])
    rule,=(await admin.api("admin/alerts"))["rules"]
    await admin.api("admin/alerts/"+rule["id"],method="DELETE",rev=rule["revision"],status=204)
    assert not (await admin.api("admin/alerts"))["rules"]
    assert (await admin.api("admin/metrics"))["history"]
    await buyer.api("admin/system-events",status=403)
    for source in ("gateway","probe","maintenance"):
        log=await admin.api("admin/system-events?source="+source)
        assert log["writer_fresh"] and log["items"] and all(row["source"]==source for row in log["items"])
        assert set(log["items"][0])=={"at","source","event","resource"}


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
                for group, name in ((PUBLIC_GROUP, "published"), (PRIVATE_GROUP, "hidden")):
                    db.execute("INSERT INTO groups(id,name) VALUES(%s,%s)", (group, name))
                    db.execute("INSERT INTO channels(group_id,platform) VALUES(%s,'openai')", (group,))
                    db.execute("INSERT INTO routes(group_id,model) VALUES(%s,'public'),(%s,'picture')", (group,group))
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
