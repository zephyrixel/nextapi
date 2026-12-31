"""Real HTTP adapters against ephemeral localhost providers. Never record HTTP bodies."""
import asyncio
import base64
import hashlib
import hmac
import json
import secrets
import subprocess
import tempfile
import time
from contextlib import contextmanager
from decimal import Decimal
from pathlib import Path
from urllib.parse import parse_qs, urlencode, urlsplit

import aiohttp
import psycopg
from aiohttp import web
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import padding, rsa
from cryptography.hazmat.primitives.ciphers.aead import AESGCM

from lab import HOST, ROOT, port, postgres, redis_server, service
from verify import Console


def random():
    return secrets.token_hex(16)


def encode(data):
    return base64.b64encode(data).decode()


def canonical(fields):
    return "&".join(f"{k}={v}" for k, v in sorted(fields.items()) if v).encode()


def rsa_sign(key, body):
    return encode(key.sign(body, padding.PKCS1v15(), hashes.SHA256()))


def compact(obj):
    return json.dumps(obj, separators=(",", ":")).encode()


class Providers:
    def __init__(self):
        self.port = port()
        self.base = f"http://{HOST}:{self.port}"
        self.merchant, self.app, self.secret = random(), random(), random()
        self.access, self.refresh, self.subject = random(), random(), random()
        self.platform = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        self.signer = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        self.wx_serial, self.platform_serial = random(), random()
        self.created, self.refunds, self.refreshes = {}, 0, 0
        self.awaited = asyncio.Event()
        self.release = asyncio.Event()
        self.challenge = None
        self.email_policy = {}
        self.siteverify = None
        self.status = 200
        self.mail = asyncio.Queue()

    def config(self, origin):
        private = self.signer.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                                            serialization.NoEncryption()).decode()
        public = self.platform.public_key().public_bytes(serialization.Encoding.PEM,
                                                        serialization.PublicFormat.SubjectPublicKeyInfo).decode()
        oauth = {name: dict(platform=name, authorize_url=self.base+"/"+name+"/authorize",
                            token_url=self.base+"/"+name+"/exchange", resource_url=self.base+"/"+name+"/profile",
                            client_id=self.app, client_secret=self.secret, scope="profile",
                            allow_registration=name == "google")
                 for name in ("google", "github", "linuxdo", "openai", "claude", "gemini")}
        oauth["linuxdo"]["callback_alias"]=True
        channels = [
            dict(kind="stripe", secret=self.secret, webhook_secret=self.secret),
            dict(kind="airwallex", client_id=self.app, api_key=self.secret, webhook_secret=self.secret),
            dict(kind="easypay", secret=self.secret, payment_type="alipay"),
            dict(kind="alipay", app_id=self.app, private_key=private, platform_key=public),
            dict(kind="wxpay", app_id=self.app, private_key=private, platform_key=public,
                 serial=self.wx_serial, platform_serial=self.platform_serial, api_key=self.secret),
        ]
        rails = [dict(merchant=self.merchant, revision=1, api_base=self.base, accepts_new=True, channel=channel,
                      currency="USD" if i < 2 else "CNY", price_minor=10000 if i < 2 else 72000)
                 for i, channel in enumerate(channels)]
        rails.append(dict(rails[0], revision=2, accepts_new=False, merchant=random()))
        jsapi = dict(authorize_url=self.base+"/wechat/authorize",token_url=self.base+"/wechat/payer",app_secret=self.secret)
        rails.append(dict(rails[4],channel=dict(rails[4]["channel"],jsapi=jsapi)))
        tier = dict(id="plus", title="Plus", principal_minor=10000, bonus_minor=1000,
                    rate_ppm=1000000, timeout_minutes=45)
        rails.extend(dict(rails[0], product=tier, revision=rev, daily_limit_minor=10000) for rev in (3, 4))
        email = dict(endpoint=self.base+"/emails", sender="NextAPI", api_key=self.secret,
                     registration_open=True, confirm_login=True, allowed_domains=["example.org"],
                     blocked_domains=["blocked.invalid"], plus_domains=["example.org"], domain_limit=1)
        email.update(self.email_policy)
        return dict(origin=origin, email=email, compliance_notice="Review authorized access", sealing_key=encode(secrets.token_bytes(32)), oauth=oauth, payments=rails)

    def stripe(self, order):
        return dict(id=self.created[order], payment_intent=self.created[order], status="complete",
                    payment_status="paid", mode="payment", livemode=False, client_reference_id=order,
                    metadata=dict(merchant=self.merchant), currency="usd", amount_total=10000)

    def intent(self, order):
        return dict(id=self.created[order], merchant_order_id=order, status="SUCCEEDED", amount=100.00, currency="USD")

    def wx_headers(self, body):
        now, nonce = str(int(time.time())), random()
        signed = f"{now}\n{nonce}\n".encode()+body+b"\n"
        return {"Wechatpay-Serial": self.platform_serial, "Wechatpay-Signature": rsa_sign(self.platform, signed),
                "Wechatpay-Timestamp": now, "Wechatpay-Nonce": nonce}

    async def answer(self, request):
        path = request.path
        if path.endswith("/exchange"):
            data = await request.json() if path.startswith("/claude/") else await request.post()
            assert data["client_id"] == self.app and data["client_secret"] == self.secret
            if data["grant_type"] == "refresh_token":
                assert data["refresh_token"] == self.refresh
                self.refreshes += 1
                self.awaited.set()
                await self.release.wait()
                self.access = random()
                if self.refreshes % 2:
                    self.refresh = random()
                    return web.json_response(dict(access_token=self.access, expires_in=3600, refresh_token=self.refresh))
                return web.json_response(dict(access_token=self.access, expires_in=3600))
            digest = hashlib.sha256(data["code_verifier"].encode()).digest()
            assert base64.urlsafe_b64encode(digest).decode().rstrip("=") == self.challenge
            if path.startswith("/claude/"):
                assert data["state"] == self.state
            return web.json_response(dict(access_token=self.access, refresh_token=self.refresh, expires_in=3600))
        if path.endswith("/profile"):
            assert request.headers["Authorization"].split()[-1] == self.access
            return web.json_response(dict(sub=self.subject, id=42), status=self.status)
        if path == "/challenge":
            data = await request.post()
            assert data["secret"] == self.secret
            if not self.siteverify:
                return web.json_response(dict(success=False))
            token, action, hostname = self.siteverify
            self.siteverify = None
            return web.json_response(dict(success=data["response"] == token, action=action, hostname=hostname))
        if path == "/emails":
            assert request.headers["Authorization"].split()[-1] == self.secret
            message = await request.json()
            await self.mail.put(message["text"].splitlines()[-1])
            return web.json_response(dict(id=random()))
        if path == "/v1/checkout/sessions":
            data = await request.post()
            order = data["client_reference_id"]
            assert data["line_items[0][price_data][unit_amount]"] == "10000"
            assert request.headers["Idempotency-Key"] == "order-"+order
            assert order not in self.created
            self.created[order] = random()
            return web.json_response(dict(id=self.created[order], url=self.base))
        if path.startswith("/v1/checkout/sessions/"):
            order = next(i for i, remote in self.created.items() if path.endswith("/"+remote))
            return web.json_response(self.stripe(order))
        if path == "/v1/refunds" and request.method == "GET":
            return web.json_response(dict(data=[]))
        if path == "/v1/refunds" and request.method == "POST":
            self.refunds += 1
            data = await request.post()
            return web.json_response(dict(status="succeeded", amount=int(data["amount"]), currency="usd",
                                          payment_intent=data["payment_intent"], metadata=dict(refund=data["metadata[refund]"])))
        if path == "/api/v1/authentication/login":
            assert request.headers["x-client-id"] == self.app and request.headers["x-api-key"] == self.secret
            return web.json_response(dict(token=self.access))
        if path == "/api/v1/pa/payment_intents/create":
            assert request.headers["Authorization"].split()[-1] == self.access
            data = await request.json()
            order = data["merchant_order_id"]
            self.created[order] = random()
            return web.json_response(dict(**self.intent(order), client_secret=random()))
        if path == "/api.php":
            assert request.query["key"] == self.secret
            order = request.query["out_trade_no"]
            return web.json_response(dict(code=1, status=1, out_trade_no=order, pid=self.merchant, type="alipay",
                                          money="720.00", trade_no=self.created[order]))
        if path == "/gateway.do":
            fields = dict(await request.post())
            signature = base64.b64decode(fields.pop("sign"))
            self.signer.public_key().verify(signature, canonical(fields), padding.PKCS1v15(), hashes.SHA256())
            order = json.loads(fields["biz_content"])["out_trade_no"]
            self.created[order] = random()
            business = dict(code="10000", out_trade_no=order, qr_code=self.base)
            return web.Response(body=compact(dict(alipay_trade_precreate_response=business,
                                                   sign=rsa_sign(self.platform, compact(business)))))
        if path == "/wechat/payer":
            assert request.query["appid"]==self.app and request.query["secret"]==self.secret
            return web.json_response(dict(openid=self.subject))
        if path in ("/v3/pay/transactions/native","/v3/pay/transactions/jsapi"):
            auth = request.headers["Authorization"].split(" ", 1)[1]
            fields = dict(pair.split("=", 1) for pair in auth.replace('"', '').split(","))
            body = await request.read()
            assert fields["mchid"] == self.merchant and fields["serial_no"] == self.wx_serial
            signed = f"POST\n{path}\n{fields['timestamp']}\n{fields['nonce_str']}\n".encode()+body+b"\n"
            self.signer.public_key().verify(base64.b64decode(fields["signature"]), signed, padding.PKCS1v15(), hashes.SHA256())
            self.created[json.loads(body)["out_trade_no"].removeprefix("order_")] = random()
            if path.endswith("/jsapi"):
                assert json.loads(body)["payer"] == dict(openid=self.subject)
                data = compact(dict(prepay_id=random()))
            else:
                data = compact(dict(code_url=self.base))
            return web.Response(body=data, headers=self.wx_headers(data))
        raise web.HTTPNotFound()

    def notification(self, method, order, stale=False):
        now = int(time.time()) - (600 if stale else 0)
        if method == "stripe":
            body = compact(dict(type="checkout.session.completed", data=dict(object=self.stripe(order))))
            sig = hmac.digest(self.secret.encode(), str(now).encode()+b"."+body, "sha256").hex()
            return body, {"Stripe-Signature": f"t={now},v1={random()},v1={sig}"}
        if method == "airwallex":
            body = compact(dict(name="payment_intent.succeeded", accountId=self.merchant, data=dict(object=self.intent(order))))
            timestamp = str(now * 1000)
            sig = hmac.digest(self.secret.encode(), timestamp.encode()+body, "sha256").hex()
            return body, {"x-timestamp": timestamp, "x-signature": sig}
        if method in ("wxpay_native","wxpay_jsapi"):
            nonce, aad = secrets.token_hex(6), b"transaction"
            plain = compact(dict(mchid=self.merchant, appid=self.app, trade_state="SUCCESS", trade_type=method.split("_")[1].upper(),
                                 transaction_id=self.created[order], out_trade_no="order_"+order, amount=dict(total=72000, currency="CNY")))
            encrypted = AESGCM(self.secret.encode()).encrypt(nonce.encode(), plain, aad)
            resource = dict(original_type="transaction", algorithm="AEAD_AES_256_GCM", associated_data=aad.decode(),
                            ciphertext=encode(encrypted), nonce=nonce)
            body = compact(dict(event_type="TRANSACTION.SUCCESS", resource=resource))
            return body, self.wx_headers(body)
        fields = dict(out_trade_no=order, trade_status="TRADE_SUCCESS", trade_no=self.created[order])
        if method == "alipay":
            fields.update(app_id=self.app, seller_id=self.merchant, total_amount="720.00")
            fields.update(sign=rsa_sign(self.platform, canonical(fields)), sign_type="RSA2")
        else:
            fields.update(pid=self.merchant, money="720.00", type="alipay")
            fields.update(sign=hashlib.md5(canonical(fields)+self.secret.encode()).hexdigest(), sign_type="MD5")
        return urlencode(fields).encode(), {"content-type": "application/x-www-form-urlencoded"}


@contextmanager
def instance(mock, *, host=HOST, before_serve=None):
    binary = ROOT / "target/debug/nextapi"
    with postgres() as pg, redis_server() as cache, tempfile.TemporaryDirectory(dir="/var/tmp") as tmp:
        listen = f"{HOST}:{port()}"
        origin = f"http://{host}:{listen.rsplit(':', 1)[1]}"
        path = Path(tmp, "config")
        path.write_text(json.dumps(mock.config(origin)))
        env = dict(NEXTAPI_MODE="integration", NEXTAPI_LISTEN=listen, NEXTAPI_INTEGRATIONS=str(path),
                   NEXTAPI_DATABASE=f"postgresql://{HOST}:{pg}/postgres?user=postgres",
                   NEXTAPI_REDIS=f"redis://{HOST}:{cache}")
        users = [dict(name=name, password=random()) for name in ("operator", "member")]
        assert subprocess.check_output([binary, "preflight"], env=env).strip() == b"empty"
        subprocess.run([binary, "init"], input=compact(users), check=True, env=env, stdout=subprocess.DEVNULL)
        installed = subprocess.run([binary, "init"], stdin=subprocess.DEVNULL, check=True, env=env, stdout=subprocess.PIPE)
        assert installed.stdout.strip() == b"already initialized"
        assert subprocess.check_output([binary, "preflight"], env=env).strip() == b"initialized"
        with psycopg.connect(host=HOST, port=pg, user="postgres", autocommit=True) as db:
            if before_serve:
                binary = before_serve(binary, env, db)
            with service([binary, "serve"], tmp, b"integration ready", env=env) as pid:
                yield origin, users, db, pid


async def authorize(mock, console, provider, purpose, *, account=None, status=204, session=None):
    body = dict(purpose=purpose)
    if account:
        body["account_id"] = account
    link = await console.api(f"oauth/{provider}/start", body)
    args = parse_qs(urlsplit(link["url"]).query)
    assert args["code_challenge_method"] == ["S256"]
    mock.state, mock.challenge = args["state"][0], args["code_challenge"][0]
    if "nonce" in args:
        mock.nonce = args["nonce"][0]
    if provider == "gemini":
        assert args["access_type"] == ["offline"] and args["prompt"] == ["consent"]
    callback = args["redirect_uri"][0]
    assert callback == console.origin+(f"/api/v2/auth/callback/{provider}" if provider=="linuxdo" else f"/api/v2/oauth/{provider}/callback")
    params = dict(state=mock.state, code=random())
    # A normal top-level cross-site GET does not carry the Strict session.
    browser = {"flow": console.session["flow"]}
    if session is not None:
        browser["session"] = session
    for cookies, expected in [({}, 401), (browser, status), (browser, 401)]:
        async with console.client.get(callback, params=params, cookies=cookies) as response:
            assert response.status == expected, (provider, purpose, response.status, expected)
            if expected == 201:
                console.session.update({k: v.value for k, v in response.cookies.items()})


async def identities(mock, admin, buyer, db):
    user = (await buyer.api("me"))["id"]
    fresh = Console(buyer.client, buyer.origin)
    await authorize(mock, fresh, "github", "login", status=401)
    await authorize(mock, buyer, "github", "bind", session=admin.session["session"], status=401)
    await authorize(mock, buyer, "github", "bind", session="", status=401)
    await authorize(mock, buyer, "github", "bind")
    await authorize(mock, fresh, "github", "login", status=201)
    assert (await fresh.api("me"))["id"] == user
    await authorize(mock, admin, "github", "bind", status=409)
    await authorize(mock, fresh, "google", "register", status=201)
    assert (await fresh.api("me"))["id"] != user
    await authorize(mock, buyer, "linuxdo", "bind", session=buyer.session["session"])
    assert await buyer.api("me/identities") == ["github", "linuxdo"]
    assert await fresh.api("me/identities") == ["google"]
    await fresh.api("me/identities/google",method="DELETE",status=422)
    await buyer.api("me/identities/linuxdo",method="DELETE",status=204)
    assert await buyer.api("me/identities") == ["github"]
    assert await admin.api("me/identities") == []
    for platform in ("openai", "claude", "gemini"):
        group = await admin.api("admin/groups", dict(name=platform, platform=platform, models=["local"],
                                                     member_ids=[user], mixed=False), status=201)
        item = await admin.api("admin/accounts", dict(name=platform, platform=platform, access_mode="oauth",
                              group_ids=[group["id"]], capacity=1, enabled=True, cost_multiplier="0.5"), status=201)
        assert not item["configured"]
        account = item["id"]
        path = "admin/accounts/"+account
        await buyer.api(f"oauth/{platform}/start", dict(purpose="account", account_id=account), status=403)
        await authorize(mock, admin, platform, "account", account=account)
        assert (await admin.api(path))["configured"]
        assert (await admin.api(path+"/health", {}))["status"] == "healthy"
        if platform == "openai":
            task = asyncio.create_task(admin.api(path+"/refresh", {}))
            await asyncio.wait_for(mock.awaited.wait(), timeout=8)
            await admin.api(path+"/refresh", {}, status=409)
            mock.release.set()
            assert (await task)["status"] == "healthy"
        else:
            await admin.api("admin/accounts/refresh", dict(account_ids=[account, account]), status=400)
            results = await admin.api("admin/accounts/refresh", dict(account_ids=[account, "1"]))
            assert results[0]["health"]["status"] == "healthy" and results[1]["error"] == "conflict"
        # The second exchange omits a new refresh value. An expiring account must
        # still renew using the value rotated by the first exchange.
        assert (await admin.api(path+"/refresh", {}))["status"] == "healthy"
        db.execute("UPDATE account_authorizations SET expires_at=now() WHERE account_id=%s", (account,))
        assert (await admin.api(path+"/health", {}))["status"] == "healthy"
        mock.status = 429
        assert (await admin.api(path+"/health", {}))["status"] == "limited"
        mock.status = 200
        sealed, = db.execute("SELECT sealed FROM account_authorizations WHERE account_id=%s", (account,)).fetchone()
        assert mock.access.encode() not in sealed and mock.refresh.encode() not in sealed
        if platform == "gemini":
            mock.awaited.clear()
            mock.release.clear()
            stale = asyncio.create_task(admin.api(path+"/refresh", {}, status=412))
            await asyncio.wait_for(mock.awaited.wait(), timeout=8)
        await admin.api(path+"/authorization", method="DELETE", status=204)
        if platform == "gemini":
            mock.release.set()
            await stale
        assert not (await admin.api(path))["configured"]
    assert mock.refreshes == 10 and db.execute("SELECT count(*) FROM authorization_flows").fetchone() == (0,)


async def payments(mock, admin, buyer, db):
    for method in ("stripe", "airwallex", "easypay", "alipay", "wxpay_native"):
        params = dict(method=method, product_id="balance", product_revision="1")
        operation = random()
        view = await buyer.api("orders", params, operation=operation, status=201)
        order = view["id"]
        assert view["next_action"]["kind"] != "pending"
        assert (await buyer.api("orders", params, operation=operation, status=201))["next_action"] == view["next_action"]
        await buyer.api("orders/"+order+"/notice", {}, status=404)
        endpoint = buyer.origin+"/payments/"+method+"/notify"
        if method == "stripe":
            body, headers = mock.notification(method, order)
            async with buyer.client.post(endpoint, data=body, headers=headers) as res:
                assert res.status == 409
            async with buyer.client.post(buyer.origin+"/payments/stripe/2/notify", data=body, headers=headers) as res:
                assert res.status == 400
            endpoint = buyer.origin+"/payments/stripe/1/notify"
        if method == "easypay":
            mock.created[order] = random()
            fields = {k: v[0] for k, v in parse_qs(urlsplit(view["next_action"]["url"]).query).items()}
            signature = fields.pop("sign")
            fields.pop("sign_type")
            assert hashlib.md5(canonical(fields)+mock.secret.encode()).hexdigest() == signature
        body, headers = mock.notification(method, order)
        if method in ("stripe", "airwallex"):
            real = mock.created[order]
            mock.created[order] = random()
            wrong, signed = mock.notification(method, order)
            mock.created[order] = real
            async with buyer.client.post(endpoint, data=wrong, headers=signed) as res:
                assert res.status == 400
        if method in ("alipay", "easypay"):
            async with buyer.client.post(endpoint, data=body+b"&trade_no=0", headers=headers) as res:
                assert res.status == 400
        async with buyer.client.post(endpoint, data=body+b"x", headers=headers) as res:
            assert res.status == 400
        if method in ("stripe", "airwallex"):
            stale, hs = mock.notification(method, order, True)
            async with buyer.client.post(endpoint, data=stale, headers=hs) as res:
                assert res.status == 400
        assert (await buyer.api("orders/"+order))["status"] == "pending"

        async def deliver():
            async with buyer.client.post(endpoint, data=body, headers=headers) as res:
                assert res.status in (200, 204), (method, res.status)
                if res.status == 200:
                    assert await res.text() == "success"

        await asyncio.gather(deliver(), deliver())
        if method == "easypay":
            async with buyer.client.get(endpoint+"?"+body.decode()) as res:
                assert res.status == 200
        assert (await buyer.api("orders/"+order))["status"] == "paid"
        if method == "stripe":
            stripe_order = order
    # A merchant query can settle a second order without receiving a callback.
    extra = await buyer.api("orders", dict(method="stripe", product_id="balance", product_revision="1"), status=201)
    assert (await buyer.api("orders/"+extra["id"]+"/confirm", {}))["status"] == "paid"
    assert db.execute("SELECT count(*) FROM receipts").fetchone() == (6,)
    assert db.execute("SELECT count(*) FROM simulated_captures").fetchone() == (0,)
    assert db.execute("SELECT sum(booked) FROM wallets").fetchone() == (600,)
    req = await buyer.api(f"orders/{stripe_order}/refund-requests",
                          dict(amount=dict(currency="USD", scale=2, minor_units="100"), reason="test"), status=201)
    operation = random()
    for _ in range(2):
        await admin.api("admin/refunds", dict(order_id=stripe_order, request_id=req["id"], reason="test"),
                        operation=operation, status=202)
    async with asyncio.timeout(8):
        while not db.execute("SELECT approved_at FROM refunds").fetchone()[0]:
            await asyncio.sleep(0.05)
    assert mock.refunds == 1
    assert db.execute("SELECT count(*) FROM simulated_refund_results").fetchone() == (0,)
    assert db.execute("SELECT sum(booked),sum(held) FROM wallets").fetchone() == (599, 0)


async def tiers(admin,buyer, db):
    offers = (await buyer.api("public/integrations"))["methods"]
    tier, = (o for o in offers if o["product_id"] == "plus")
    assert tier["credit"]["minor_units"] == "11000" and tier["timeout_minutes"] == 45
    request = dict(product_id="plus", product_revision=tier["product_revision"], method="stripe")
    await buyer.api("orders", dict(request, product_revision="1"), status=422)
    first, second = await asyncio.gather(*(buyer.api("orders", request, status=201) for _ in range(2)))
    await buyer.api("orders", request, status=422)
    assert db.execute("""SELECT revision,minor_units,minor,extract(epoch FROM expires_at-created_at)
        FROM orders o JOIN external_checkouts e ON e.order_id=o.id WHERE product='plus' ORDER BY revision""").fetchall() == [
            (3,11000,10000,2700), (4,11000,10000,2700)]
    path="admin/products"
    await buyer.api(path,status=403)
    product,=(p for p in await admin.api(path) if p["product_id"]=="plus")
    updated=dict(product,title="Updated",bonus_minor="250")
    await admin.api(path,updated,method="PUT",status=204)
    await admin.api(path,updated,method="PUT",status=412)
    current,=(p for p in await admin.api(path) if p["product_id"]=="plus")
    assert current["title"]=="Updated" and current["revision"]
    published,=(p for p in (await buyer.api("public/integrations"))["methods"] if p["product_id"]=="plus")
    assert published["credit"]["minor_units"]=="10250"
    await buyer.api("orders",request,status=422)
    await admin.api(path,dict(current,enabled=False),method="PUT",status=204)
    assert not any(p["product_id"]=="plus" for p in (await buyer.api("public/integrations"))["methods"])
    await buyer.api("orders",dict(request,product_revision=published["product_revision"]),status=422)
    for order in first, second:
        assert (await buyer.api("orders/"+order["id"]+"/confirm", {}))["status"] == "paid"
    assert db.execute("SELECT sum(booked) FROM wallets").fetchone() == (819,)


async def wechat(mock, admin, buyer, db):
    await buyer.api("oauth/linuxdo/start?return_to=//other.invalid",dict(purpose="login"),status=400)
    order = await buyer.api("orders",dict(method="wxpay_jsapi",product_id="balance",product_revision="1"),status=201)
    assert order["next_action"]["kind"]=="wechat_authorization"
    path = "orders/"+order["id"]
    await admin.api(path+"/wechat", {},status=404)
    start = await buyer.api(path+"/wechat", {})
    args = parse_qs(urlsplit(start["url"]).query)
    callback = args["redirect_uri"][0]
    params = dict(state=args["state"][0],code=random())
    cookies = dict(payment_flow=buyer.session["payment_flow"])
    previous = db.execute("SELECT count(*) FROM external_identities").fetchone()
    for who,status in ((dict(flow=cookies["payment_flow"]),401),(cookies,303),(cookies,401)):
        async with buyer.client.get(callback,params=params,cookies=who,allow_redirects=False) as reply:
            assert reply.status==status, reply.status
            if status==303:
                assert reply.headers["location"]=="/checkout/"+order["id"] and "session" not in reply.cookies
    assert previous==db.execute("SELECT count(*) FROM external_identities").fetchone()
    action = (await buyer.api(path))["next_action"]
    assert action["kind"]=="wechat_bridge" and action["app_id"]==mock.app
    message = "".join(action[key]+"\n" for key in ("app_id","timestamp","nonce","package")).encode()
    mock.signer.public_key().verify(base64.b64decode(action["signature"]),message,padding.PKCS1v15(),hashes.SHA256())
    await buyer.api(path+"/wechat",{},status=422)
    for kind,status in (("wxpay_native",400),("wxpay_jsapi",204)):
        body,headers = mock.notification(kind,order["id"])
        async with buyer.client.post(buyer.origin+"/payments/wxpay_jsapi/1/notify",data=body,headers=headers) as res:
            assert res.status==status,res.status
    assert (await buyer.api(path))["status"]=="paid"


async def accounts(mock, client, origin, db):
    local = Console(client, origin)
    address = random()[:16] + "@example.org"
    alias = address.replace("@", "+extra@").upper()
    account = dict(name=alias, password=random())

    async def code():
        return await asyncio.wait_for(mock.mail.get(), 10)

    await local.api("email/requests", dict(address=random()[:16]+"@blocked.invalid", purpose="register"), status=403)
    await local.api("email/requests", dict(address=alias, purpose="register"), status=202)
    data = dict(address=alias, password=account["password"], purpose="register", code=await code())
    await local.api("email/confirm",data,status=204)
    await local.api("email/confirm",data,status=422)
    await local.api("email/requests", dict(address=address, purpose="register"), status=202)
    assert db.execute("SELECT count(*) FROM email_challenges WHERE purpose='register'").fetchone() == (0,)
    assert db.execute("SELECT count(*) FROM users WHERE verified_email=%s", (address,)).fetchone() == (1,)
    second = dict(address=random()[:16]+"@example.org", purpose="register")
    await local.api("email/requests", second, status=202)
    await local.api("email/confirm", dict(second, code=await code(), password=random()), status=422)
    assert not db.execute("SELECT 1 FROM users WHERE verified_email=%s", (second["address"],)).fetchone()
    step = await local.api("sessions",account,status=201)
    assert step["step"]=="verify" and "session" not in local.session
    verify = dict(flow_id=step["flow_id"],code=await code())
    await local.api("sessions/verify",dict(verify,flow_id=random()),status=401)
    await local.api("sessions/verify",verify,status=201)
    await local.api("sessions/verify",verify,status=401)
    await local.api("me",dict(display_name="Member"),method="PATCH",status=204)
    assert (await local.api("me"))["display_name"]=="Member"
    changed = dict(current_password=account["password"], new_password=random())
    await local.api("me/password", changed, status=204)
    await local.api("sessions/refresh", {}, status=401)
    await local.api("sessions", account, status=401)
    account["password"] = changed["new_password"]
    step = await local.api("sessions", account, status=201)
    await local.api("sessions/verify", dict(flow_id=step["flow_id"], code=await code()), status=201)
    await local.api("email/requests", dict(address=address, purpose="reset"), status=202)
    reset = dict(address=address,purpose="reset",password=random(),code=await code())
    await local.api("email/confirm",reset,status=204)
    await local.api("email/confirm",reset,status=401)
    await local.api("sessions/refresh",{},status=401)
    await local.api("sessions",account,status=401)
    assert db.execute("SELECT count(*) FROM email_challenges WHERE sealed IS NOT NULL").fetchone() == (0,)

    # Changing a verified mailbox moves the login name and invalidates the old sessions.
    account["password"] = reset["password"]
    step = await local.api("sessions", account, status=201)
    await local.api("sessions/verify", dict(flow_id=step["flow_id"], code=await code()), status=201)
    binding = dict(action="request", address=second["address"], password=account["password"])
    await local.api("me/email", dict(binding, address=random()+"@blocked.invalid"), status=403)
    await local.api("me/email", binding, status=204)
    confirm = dict(action="confirm", address=binding["address"], code=await code())
    await local.api("me/email", confirm, status=204)
    await local.api("me", status=401)
    await local.api("sessions", account, status=401)
    step = await local.api("sessions", dict(account, name=binding["address"]), status=201)
    await local.api("sessions/verify", dict(flow_id=step["flow_id"], code=await code()), status=201)
    await local.api("me/email", confirm, status=401)
    assert (await local.api("me"))["display_name"] == "Member"
    assert db.execute("SELECT count(*) FROM audit WHERE action='bind_email'").fetchone() == (1,)
    assert (await local.api("me"))["groups"] == [str(mock.email_policy["default_group_id"])]


async def community(admin, buyer, db):
    owner = (await buyer.api("me"))["id"]
    group = (await admin.api("admin/groups",dict(name="members",platform="openai",models=["public"],
                               member_ids=[owner],mixed=False),status=201))["id"]
    key = await buyer.key(group)
    await buyer.api("admin/users",status=403)
    await buyer.api("admin/overview",status=403)
    user, = (await admin.api("admin/users?group_id="+group))["items"]
    assert user["id"] == owner
    controls = f"admin/users/{owner}/groups/{group}/rpm"
    await buyer.api(controls,dict(kind="set",rpm=7),method="PUT",status=403)
    await admin.api(controls,dict(kind="set",rpm=7),method="PUT",status=204)
    member, = (await buyer.api("me/overview"))["groups"]
    assert member["rpm"]==7
    await admin.api(controls,dict(kind="clear"),method="PUT",status=204)
    assert (await buyer.api("me/overview"))["groups"][0]["rpm"]==member["default_rpm"]
    post = dict(title="Update",body="For members",group_id=group,expires_at="2100-01-01T00:00:00Z")
    path = "admin/announcements"
    ref = await admin.api(path,post)
    read = "announcements/"+ref["id"]+"/read"
    assert (await admin.api("announcements"))["items"]==[]
    await admin.api(read,method="PUT",rev="1",status=404)
    for _ in range(2):
        await buyer.api(read,method="PUT",rev="1",status=204)
    assert (await admin.api(path))["items"][0]["readers"]==1
    path+="/"+ref["id"]
    await admin.api(path,dict(post,title="Updated"),method="PUT",rev="1")
    note,=(await buyer.api("announcements"))["items"]
    assert not note["seen"] and "readers" not in note
    await buyer.api(read,method="PUT",rev="1",status=404)
    await admin.api(path,method="DELETE",rev="2",status=204)
    assert (await buyer.api("announcements"))["items"]==[]
    issue = dict(beneficiary=owner,amount=dict(amount="3.25",currency="USD"),expires_at=post["expires_at"])
    operation=random()
    voucher=await admin.api("admin/vouchers",issue,operation=operation,status=201)
    assert "delivery" not in await admin.api("admin/vouchers",issue,operation=operation,status=201)
    code = dict(code=voucher["delivery"])
    await admin.api("vouchers/redeem",code,status=422)
    async def spend():
        async with buyer.client.post(buyer.origin+"/api/v2/vouchers/redeem",json=code,cookies=buyer.session,
                    headers={"Origin":buyer.origin,"Idempotency-Key":random()}) as res:
            return res.status
    assert sorted(await asyncio.gather(spend(),spend()))==[200,422]
    assert db.execute("SELECT count(*),sum(amount) FROM settlements WHERE business_kind='voucher'").fetchone()==(1,3.25)
    await buyer.api("admin/vouchers",status=403)
    assert not (await admin.api("me/redemptions"))["items"]
    for client,path in [(admin,"admin/vouchers"),(buyer,"me/redemptions")]:
        entry, = (await client.api(path))["items"]
        assert entry["id"] == voucher["id"] and entry["state"] == "redeemed"
        assert voucher["delivery"] not in str(entry)
    await buyer.api("admin/vouchers/export", status=403)
    async with admin.client.get(admin.origin+"/api/v2/admin/vouchers/export", cookies=admin.session) as export:
        assert export.status == 200 and "attachment" in export.headers["Content-Disposition"]
        assert [json.loads(line) for line in (await export.read()).splitlines()] == [entry]
    await admin.api("admin/vouchers/"+voucher["id"],method="DELETE",status=409)
    for extra in (dict(concurrency=2),dict(group_id=group,days=2)):
        item=await admin.api("admin/vouchers",dict(issue,amount=dict(amount="2",currency="USD"),**extra),status=201)
        code=dict(code=item["delivery"])
        assert sorted(await asyncio.gather(spend(),spend()))==[200,422]
    assert db.execute("SELECT ceiling FROM capacity WHERE kind='user' AND resource_id=%s",(owner,)).fetchone()==(user["capacity"]+2,)
    assert db.execute("SELECT count(*) FROM subscriptions WHERE user_id=%s AND group_id=%s",(owner,group)).fetchone()==(1,)
    assert db.execute("SELECT count(*) FROM settlements WHERE business_kind='voucher'").fetchone()==(1,)
    ids=[(await admin.api("admin/vouchers",issue,status=201))["id"] for _ in range(2)]
    batch="admin/vouchers/batch"
    await buyer.api(batch,dict(action="revoke",ids=ids),method="PUT",status=403)
    await admin.api(batch,dict(action="expire",ids=ids,expires_at="2098-01-01T00:00:00Z"),method="PUT",status=204)
    await admin.api(batch,dict(action="revoke",ids=ids+[voucher["id"]]),method="PUT",status=409)
    assert (await admin.api("admin/vouchers/stats"))["revoked"]==0
    await admin.api(batch,dict(action="revoke",ids=ids),method="PUT",status=204)
    assert await admin.api("admin/vouchers/stats")==dict(total=5,used=3,revoked=2,expired=0)
    await buyer.api("admin/promotions",status=403)
    await buyer.api("admin/email-domains/example.org",status=403)
    status = "admin/users/"+owner+"/status"
    await admin.api(status,dict(enabled=False),method="PUT",rev=user["revision"],status=204)
    await buyer.api("sessions/refresh",{},status=401)
    await admin.api(status,dict(enabled=True),method="PUT",rev=str(int(user["revision"])+1),status=204)
    async with buyer.client.get(buyer.origin+"/v1/usage",headers={"x-api-key":key["delivery"]}) as res:
        assert res.status==401


async def compliance(admin, buyer, db):
    path = "admin/compliance"
    policy = await admin.api(path)
    assert policy["revision"] == hashlib.sha256(policy["notice"].encode()).hexdigest()
    assert not policy.get("confirmed_at")
    old = hashlib.sha256(b"Previous notice").hexdigest()
    await admin.api(path, dict(revision=old), status=412)
    assert db.execute("SELECT count(*) FROM compliance_confirmations").fetchone() == (0,)

    body = dict(revision=policy["revision"])
    await buyer.api(path, status=403)
    await buyer.api(path, body, status=403)
    await asyncio.gather(*(admin.api(path, body, status=204) for _ in range(2)))
    assert (await admin.api(path))["confirmed_at"]
    confirmation, = db.execute("SELECT id,actor FROM compliance_confirmations").fetchall()
    assert db.execute("SELECT subject,actor FROM audit WHERE action='confirm_compliance'").fetchall() == [confirmation]

    events = await admin.api("admin/audit?limit=1")
    event, = events["items"]
    assert set(event) == {"id", "actor", "action", "subject", "created_at"}
    assert event["action"] == "confirm_compliance"
    assert (event["subject"], event["actor"]) == tuple(map(str, confirmation))
    detail = "admin/audit/"+event["id"]
    assert await admin.api(detail) == event
    await buyer.api("admin/audit", status=403)
    await buyer.api(detail, status=403)
    previous = await admin.api("admin/audit?before="+events["next_cursor"])
    assert previous["items"] and all(int(e["id"]) < int(event["id"]) for e in previous["items"])
    await audit_retention(admin, buyer, db, event)


async def audit_retention(admin, buyer, db, event):
    path = "admin/audit/retention"
    policy = await admin.api(path)
    assert policy["retention_days"] is None
    change = dict(policy, retention_days=30)
    await buyer.api(path, status=403)
    await buyer.api(path, change, method="PUT", status=403)
    for days in (29, 3651):
        await admin.api(path, dict(policy, retention_days=days), method="PUT", status=400)

    db.execute("UPDATE audit SET created_at=now()-interval '31 days' WHERE id=%s", (event["id"],))
    operation = random()
    saved = await admin.api(path, change, method="PUT", operation=operation)
    assert await admin.api(path, change, method="PUT", operation=operation) == saved
    await admin.api(path, policy, method="PUT", status=412)
    current = await admin.api(path)
    assert current["retention_days"] == 30 and current["revision"] != policy["revision"]

    async with asyncio.timeout(25):
        while not db.execute("SELECT 1 FROM audit WHERE action='audit_expired'").fetchone():
            await asyncio.sleep(0.2)
    await admin.api("admin/audit/"+event["id"], status=404)
    assert (await admin.api("admin/compliance"))["confirmed_at"]
    assert db.execute("SELECT actor,subject FROM audit WHERE action='audit_expired'").fetchall() == [(None, 1)]
    assert db.execute("SELECT actor,subject FROM audit WHERE action='audit_retention'").fetchall() == [
        (int(event["actor"]), int(saved))]
    await admin.api(path, dict(current, retention_days=None), method="PUT")
    assert (await admin.api(path))["retention_days"] is None


async def invited(mock, admin, db):
    local = Console(admin.client, admin.origin)
    options = await local.api("public/integrations")
    assert options["invitation_required"] and options["turnstile_site_key"] == mock.app
    assert options["registration_terms"] == "Usage agreement" and mock.secret not in str(options)
    revision = hashlib.sha256(options["registration_terms"].encode()).hexdigest()
    assert options["terms_revision"] == revision

    offer = dict(amount=dict(amount="7", currency="USD"), registration_only=True, expires_at="2099-01-01T00:00:00Z")
    await admin.api("admin/vouchers", dict(offer, expires_at="2000-01-01T00:00:00Z"), status=400)
    issued = await admin.api("admin/vouchers", offer, status=201)
    coupon = dict(code=issued["delivery"])
    await admin.api("vouchers/redeem", coupon, status=422)
    check = "email/invitations/check"
    for _ in range(2):
        assert Decimal((await local.api(check, coupon))["amount"]) == 7
    assert not db.execute("SELECT 1 FROM settlements WHERE business_kind='voucher'").fetchone()

    path = "admin/promotions"
    offer_data = dict(label="Welcome", domain="example.org", reward=dict(amount="3", currency="USD"),
                      starts_at="2024-01-01T00:00:00Z", ends_at=offer["expires_at"], use_limit=1)
    operation = random()
    result = await admin.api(path, offer_data, status=201, operation=operation)
    assert "delivery" not in await admin.api(path, offer_data, status=201, operation=operation)
    target = path+"/"+result["id"]
    assert result["delivery"] not in str(await admin.api(path))
    assert (await admin.api(target))["state"]=="active"
    await admin.api(target, dict(offer_data, label="New"), method="PUT", rev="1", status=204)
    await admin.api(target, offer_data, method="PUT", rev="1", status=412)
    request = dict(address=random()[:16]+"@example.org", purpose="register", invitation=coupon["code"],
                   promotion=result["delivery"])
    preview = dict(address=request["address"], code=result["delivery"])
    for _ in range(2):
        assert Decimal((await local.api("email/promotions/check",preview))["amount"])==3
    assert not (await admin.api(target+"/uses"))["items"]
    assert (await admin.api(target))["used"]==0
    await local.api("email/promotions/check",dict(preview,code=coupon["code"]),status=422)
    await local.api(check,dict(code=result["delivery"]),status=422)
    await local.api("email/requests", request, status=403)
    for action, host, status in (("login", HOST, 403), ("register", "other.invalid", 403), ("register", HOST, 202)):
        assert not db.execute("SELECT 1 FROM email_challenges").fetchone()
        mock.siteverify = (random(), action, host)
        body = dict(request, challenge=mock.siteverify[0])
        await local.api("email/requests", body, status=status)
    await local.api("email/requests", body, status=403)
    data = dict(request, password=random(), code=await asyncio.wait_for(mock.mail.get(), 10), terms_revision=revision)
    for invalid in (dict(terms_revision=None), dict(terms_revision="outdated"), dict(invitation=None)):
        await local.api("email/confirm", dict(data, **invalid), status=400)

    # A successful preview cannot reserve a voucher. Check rollback after the email code was issued.
    expired = await admin.api("admin/vouchers", offer, status=201)
    await local.api(check, dict(code=expired["delivery"]))
    db.execute("UPDATE credit_vouchers SET expires_at=now() WHERE id=%s", (expired["id"],))
    await local.api(check, dict(code=expired["delivery"]), status=422)
    await local.api("email/confirm", dict(data, invitation=expired["delivery"]), status=422)
    assert not db.execute("SELECT 1 FROM users WHERE verified_email IS NOT NULL").fetchone()
    old = await admin.api(path,offer_data,status=201)
    db.execute("UPDATE promotions SET ends_at=now() WHERE id=%s",(old["id"],))
    await local.api("email/promotions/check",dict(preview,code=old["delivery"]),status=422)
    await local.api("email/confirm",dict(data,promotion=old["delivery"]),status=422)
    assert (await admin.api(path+"/"+old["id"]))["state"]=="expired"
    assert (await admin.api("admin/email-domains/example.org"))["users"]==0
    assert not db.execute("SELECT 1 FROM settlements WHERE business_kind IN ('voucher','promotion')").fetchone()
    await local.api("email/confirm", data, status=204)
    await local.api(check, coupon, status=422)
    await local.api("email/promotions/check",preview,status=422)
    assert (await admin.api(target))["state"]=="exhausted"
    assert (await admin.api("admin/email-domains/Example.org"))==dict(users=1,limit=1,allowed=True)
    use, = (await admin.api(target+"/uses"))["items"]
    assert use["revision"]=="2" and Decimal(use["reward"])==3
    await admin.api(target,method="DELETE",rev="2",status=204)
    assert (await admin.api(target))["state"]=="retired"
    assert (await admin.api(target+"/uses"))["items"]==[use]
    await admin.api(target,offer_data,method="PUT",rev="3",status=412)
    assert db.execute("""SELECT w.booked,c.revision FROM registration_consents c
        JOIN wallets w ON w.owner_id=c.user_id JOIN credit_vouchers v ON v.redeemed_by=c.user_id
        JOIN settlements s ON s.id=v.settlement_id WHERE s.business_kind='voucher' AND v.id=%s""",
        (issued["id"],)).fetchall() == [(10, revision)]


async def exercise():
    mock = Providers()
    upstream = web.Application()
    upstream.router.add_route("*", "/{path:.*}", mock.answer)
    runner = web.AppRunner(upstream, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, mock.port).start()
    try:
        mock.email_policy = dict(registration_open=False)
        with instance(mock) as (origin, users, db, _):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin, buyer = Console(client, origin), Console(client, origin)
                options = await buyer.api("public/integrations")
                assert options["email_recovery"] and not options["email_registration"]
                await buyer.api("email/requests", dict(purpose="register", address=random()+"@example.org"), status=403)
                await buyer.api("email/invitations/check", dict(code=secrets.token_hex()), status=403)
                await admin.login(users[0])
                await buyer.login(users[1])
                await identities(mock, admin, buyer, db)
                await payments(mock, admin, buyer, db)
                await tiers(admin,buyer,db)
                overview = await admin.api("admin/overview")
                flows = {r["currency"]:r for r in overview["cashflow"]}
                assert flows["USD"]["refunded_minor"]=="100" and flows["CNY"]["paid"]==3
                await compliance(admin, buyer, db)
                ingress = await admin.api("admin/ingress")
                assert ingress["ready"] and ingress["forbidden"] and ingress["unauthorized"]
                for revoked in (False, True):
                    link = await buyer.api("oauth/google/start", dict(purpose="bind"))
                    args = parse_qs(urlsplit(link["url"]).query)
                    mock.challenge = args["code_challenge"][0]
                    if revoked:
                        await buyer.api("sessions/current", method="DELETE", status=204)
                    else:
                        db.execute("UPDATE authorization_flows SET expires_at=now()")
                    async with client.get(args["redirect_uri"][0], params=dict(state=args["state"][0], code=random()),
                                          cookies={"flow": buyer.session["flow"]}) as callback:
                        assert callback.status == 401
                await buyer.api("me/identities", status=401)
        # Registration, recovery and replay use a separate source rate window.
        mock.email_policy = dict(default_group_id=10001)
        with instance(mock) as (origin, users, db, _):
            db.execute("INSERT INTO groups(id,name) VALUES(%s,'signup')", (mock.email_policy["default_group_id"],))
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                await accounts(mock,client,origin,db)
                admin, buyer = Console(client, origin), Console(client, origin)
                await admin.login(users[0])
                await buyer.login(users[1])
                await wechat(mock,admin,buyer,db)
                await community(admin,buyer,db)
        mock.email_policy = dict(require_invitation=True, registration_terms="Usage agreement", turnstile=dict(
            site_key=mock.app, secret=mock.secret, verify_url=mock.base+"/challenge"))
        with instance(mock) as (origin, users, db, _):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin=Console(client,origin)
                await admin.login(users[0])
                await invited(mock,admin,db)
    finally:
        await runner.cleanup()


if __name__ == "__main__":
    asyncio.run(exercise())
    print("Signup, invitations, terms, Turnstile, identity, OAuth, audit, payments and refunds passed")
