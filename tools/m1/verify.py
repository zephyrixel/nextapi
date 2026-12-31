"""End-to-end assertions at the HTTP and accounting boundaries. Never log bodies."""
import asyncio
import secrets
from decimal import Decimal

import aiohttp
from cluster import base, cluster


class Console:
    def __init__(self, client, origin):
        self.client, self.origin = client, origin
        self.session = {}

    async def api(self, path, body=None, *, method=None, status=200, operation=None, rev=None):
        headers = {"Origin": self.origin, "Idempotency-Key": operation or secrets.token_hex()}
        if rev:
            headers["If-Match"] = f'"{rev}"'
        method = method or ("GET" if body is None else "POST")
        async with self.client.request(method, self.origin+"/api/v2/"+path, headers=headers,
                                       cookies=self.session, json=body) as response:
            assert response.status == status, (method, path, response.status, status)
            self.session.update({k: v.value for k, v in response.cookies.items()})
            # Accepted email requests are empty. Accepted jobs still return JSON.
            if status == 204 or (status == 202 and not await response.read()):
                return None
            return await response.json()

    async def login(self, account):
        data = await self.api("sessions", account, status=201)
        return data["user"]["id"]

    async def key(self, group):
        intent = secrets.token_hex()
        data = dict(label="chat", group_ids=[group], address_policy=[])
        issued = await self.api("keys", data, operation=intent, status=201)
        replay = await self.api("keys", data, operation=intent, status=201)
        assert issued["identity"] == replay["identity"] and "delivery" not in replay
        await self.api("keys", dict(data, label="other"), operation=intent, status=409)
        return issued

    async def fund(self, other):
        order = await self.api("orders", dict(product_id="balance", product_revision="1", method="simulated"), status=201)
        path = "orders/"+order["id"]
        notice = await self.api(path+"/notice", {})
        await other.api(path, status=404)

        async def notify(payload, status):
            async with self.client.post(other.origin+"/payments/simulated/notify", json=payload) as res:
                assert res.status == status
        await notify(dict(notice, order_id=str(int(order["id"])+1)), 403)
        await asyncio.gather(notify(notice, 204), self.api(path+"/confirm", {}), notify(notice, 204))
        assert (await self.api(path))["fulfillment"] == "granted"
        assert Decimal((await self.api("wallet"))["available"]) == 100

    async def configure(self, member, platform="simulated"):
        group = await self.api("admin/groups", dict(name="M1", platform=platform, models=["local"], member_ids=[member], mixed=False), status=201)
        gid = group["id"]
        price = dict(group_id=gid, model="local", model_basis="requested", source="explicit", dimension="total_tokens",
                     unit="token", denominator="1", price=dict(amount="1", currency="USD"), units_from="0",
                     multipliers=[], timezone="UTC", to="2100-01-01T00:00:00Z")
        price["from"] = "2020-01-01T00:00:00Z"
        await self.api("admin/prices", price, status=201)
        accounts = [await self.api("admin/accounts", dict(name=name, platform=platform, access_mode="local",
                    group_ids=[gid], capacity=1, enabled=True, cost_multiplier="0.5"), status=201) for name in ("A", "B")]
        preview = await self.api("admin/routes/preview", dict(group_id=gid, model="local", operation="chat",
                                                             transport="sse", required_features=[]))
        assert [a["account_id"] for a in preview["candidates"]] == [a["id"] for a in accounts]
        assert all(a["platform"]==platform for a in accounts+preview["candidates"])
        return gid, accounts


def chat(client, origin, grant, stream=False, *, tier=None):
    return client.post(origin+"/v1/chat/completions", headers={"x-api-key": grant["delivery"]},
                       json=dict(model="local", messages=[dict(role="user", content="Hello")], stream=stream, **({"service_tier":tier} if tier else {})))


async def setup(client, nodes, users, platform="simulated"):
    admin, member, visitor = [Console(client, base(nodes[n % 2])) for n in range(3)]
    await admin.login(users[0])
    owner = await member.login(users[1])
    await visitor.login(users[2])
    group, accounts = await admin.configure(owner, platform)
    await visitor.api("keys", dict(label="chat", group_ids=[group], address_policy=[]), status=403)
    await member.api("admin/accounts", status=403)
    grant = await member.key(group)
    await member.fund(visitor)
    return admin, member, visitor, grant, accounts


async def verify():
    with cluster() as (nodes, users, db, _):
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            admin, member, visitor, grant, accounts = await setup(client, nodes, users)
            for node in nodes:
                for path in ("/health/live","/health/ready"):
                    async with client.head(base(node)+path) as res:
                        assert res.status == 200 and not await res.read()
            # An exhausted membership bucket rolls the account and user increments
            # back too. Cover a minute boundary without waiting for the clock.
            db.execute("""insert into rpm_buckets
                select 'membership', id, date_trunc('minute',now())+i*interval '1 minute', rpm
                from memberships cross join generate_series(0,1) i""")
            async with chat(client, member.origin, grant) as res:
                assert res.status == 429, res.status
            assert not db.execute("select 1 from rpm_buckets where scope_kind<>'membership'").fetchone()
            assert not db.execute("select 1 from calls union all select 1 from slot").fetchone()
            db.execute("delete from rpm_buckets")
            path = "admin/accounts/"+accounts[0]["id"]
            await admin.api(path, dict(cost_multiplier="0.75"), method="PATCH", rev="1")
            preview = await admin.api("admin/routes/preview", dict(group_id=accounts[0]["group_ids"][0],
                                      model="local", operation="chat", transport="json", required_features=[]))
            assert [a["account_id"] for a in preview["candidates"]] == [a["id"] for a in reversed(accounts)]
            await admin.api(path, dict(enabled=False), method="PATCH", rev="2")
            await admin.api(path, dict(enabled=True), method="PATCH", rev="1", status=412)
            async with chat(client, member.origin, grant) as res:
                assert res.status == 200, res.status
                assert (await res.json())["usage"]["total_tokens"] == 18
                call = res.headers["x-call-id"]
            route = "calls/"+call
            await visitor.api(route, status=404)
            own = await member.api(route)
            diag = await admin.api("admin/"+route)
            assert Decimal(own["amount"]) == 18 and "attempts" not in own
            assert diag["attempts"][0]["account_id"] == accounts[1]["id"]
            assert diag["exclusions"][0]["account_id"] == accounts[0]["id"]
            assert Decimal(diag["attempts"][0]["cost"]["amount"]) == 9
            assert db.execute("select booked,held from wallets where booked>0").fetchall() == [(82, 0)]
            assert db.execute("select count(*) from entries").fetchone() == (2,)
            assert not db.execute("select 1 from slot").fetchone()
            await member.api("keys/"+grant["identity"]["id"], method="DELETE", rev="1", status=204)
            async with chat(client, member.origin, grant) as res:
                assert res.status == 401
            original = member.session.copy()
            await member.api("sessions/refresh", {})
            visitor.session = original
            await visitor.api("me", status=401)
            print("identity, payment race, revalidation, JSON Chat and projections passed")


if __name__ == "__main__":
    asyncio.run(verify())
