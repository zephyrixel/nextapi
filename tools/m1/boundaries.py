"""Exercise group policies, live candidates and one-hop model fallback on isolated services."""
import asyncio

import aiohttp
from aiohttp import web

from integrations import instance
from lab import HOST
from p2_providers import Gateway, post, provision
from verify import Console


async def dispatch(mock, admin, buyer, actor, user, db):
    group, account, key = await provision(mock, admin, buyer, user, "deepseek", "deepseek-payg")
    other, _, alternate = await provision(mock, admin, buyer, user, "antigravity", "antigravity")
    path = f"admin/groups/{group}/dispatch"
    body = dict(model="deepseek-payg", max_tokens=16, messages=[dict(role="user", content="hello")])
    message = "/v1/messages"

    async def update(path, **changes):
        policy = dict(await admin.api(path), **changes)
        await admin.api(path, policy, method="PUT", status=204)
        saved = await admin.api(path)
        assert all(saved[k] == v for k, v in changes.items())

    async def visibility(allowed):
        data = (await post(buyer, key, "/v1/models", None, method="GET"))["data"]
        assert [row["id"] for row in data] == ([body["model"]] if allowed else [])
        await post(buyer, key, message, body, 200 if allowed else 422)

    policy = await admin.api(path)
    await buyer.api(path, policy, method="PUT", status=403)
    await admin.api(path, dict(policy, privacy_providers=["absent"]), method="PUT", status=400)
    await admin.api(path, dict(policy, privacy_providers=[body["model"]]*2), method="PUT", status=400)
    await update(path, privacy_providers=["antigravity"])
    incomplete = await admin.api(path)
    del incomplete["privacy_providers"]
    await admin.api(path, incomplete, method="PUT", status=400)
    await visibility(False)
    await update(path, privacy_providers=["deepseek-payg"], oauth_only=True)
    await visibility(False)
    await update(path, oauth_only=False, privacy_providers=[])
    await visibility(False)
    assert db.execute("SELECT count(*) FROM calls").fetchone() == (0,)
    await update(path, privacy_providers=["deepseek-payg"])
    await visibility(True)
    await update(path, rules=[dict(cause="no_candidate", public_status=503, retry_seconds=9)])
    await update(path, rules=[dict(cause="no_candidate", public_status=429, retry_seconds=7)])
    await update(path, rules=[])
    await admin.api("admin/candidates/rebuild", {})
    # Neither a lagging nor a missing snapshot may suppress a live provider.
    db.execute("UPDATE candidate_snapshots SET revision=revision-1,enabled=false WHERE account_id=%s", (account,))
    await visibility(True)
    db.execute("DELETE FROM candidate_snapshots WHERE account_id=%s", (account,))
    await visibility(True)
    await admin.api("admin/candidates/rebuild", {})
    # Re-enabling a disabled account cannot resurrect its old health check.
    db.execute("UPDATE accounts SET enabled=false WHERE id=%s", (account,))
    await visibility(False)
    db.execute("UPDATE accounts SET enabled=true WHERE id=%s", (account,))
    await visibility(False)
    assert (await admin.api("admin/accounts/"+account+"/health", {}))["status"] == "healthy"
    await visibility(True)

    secondary = dict(body, model="antigravity")

    def prefer(target):
        return dict(key, **{"x-nextapi-fallback-key": target["x-api-key"]})

    preference = prefer(alternate)
    await post(buyer, key, message, secondary, 422)
    await post(buyer, prefer(key), message, secondary, 403)
    _, _, foreign = await provision(mock, admin, admin, actor, "deepseek", "deepseek-payg", label="foreign")
    await post(buyer, prefer(foreign), message, secondary, 403)
    await post(buyer, preference, "/v1/responses",
               dict(model=secondary["model"], input="next", previous_response_id="1"), 400)
    await post(buyer, preference, message, body)
    assert db.execute("SELECT group_id FROM calls ORDER BY id DESC LIMIT 1").fetchone() == (int(group),)
    await post(buyer, preference, message, secondary)
    assert db.execute("SELECT group_id FROM calls ORDER BY id DESC LIMIT 1").fetchone() == (int(other),)
    await post(buyer, preference, message, dict(secondary, messages=[]), 400)
    await update(f"admin/groups/{other}/dispatch", antigravity_only=True, oauth_only=True,
                 privacy_providers=["antigravity"])
    await post(buyer, preference, message, secondary, 401)
    for endpoint in ("/v1/models", "/v1/usage"):
        await post(buyer, key, "/antigravity"+endpoint, None, 422, method="GET")
        await post(buyer, alternate, endpoint, None, 401, method="GET")
        await post(buyer, alternate, "/antigravity"+endpoint, None, method="GET")
    await post(buyer, alternate, "/antigravity"+message, secondary)
    base = "admin/groups/"+other
    policy = await admin.api(base+"/dispatch")
    copy = await admin.api(base+"/copy", "restricted copy", rev=policy["revision"])
    saved = await admin.api(f"admin/groups/{copy}/dispatch")
    assert saved["oauth_only"] and saved["antigravity_only"] and saved["privacy_providers"] == ["antigravity"]
    # A declared alias in an unauthorized pool cannot trigger another attempt.
    await update(path, oauth_only=True)
    await post(buyer, preference, message, body, 422)
    assert db.execute("SELECT count(*) FROM calls").fetchone() == (7,)


async def main():
    mock = Gateway()
    server = web.Application()
    server.router.add_route("*", "/{path:.*}", mock.answer)
    runner = web.AppRunner(server, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, mock.port).start()
    try:
        with instance(mock) as (origin, users, db, _):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin, buyer = Console(client, origin), Console(client, origin)
                actor = await admin.login(users[0])
                user = await buyer.login(users[1])
                await admin.api("admin/adjustments", dict(owner_id=user, reason="routing",
                                change=dict(currency="USD", amount="20")), status=201)
                await dispatch(mock, admin, buyer, actor, user, db)
    finally:
        await runner.cleanup()


if __name__ == "__main__":
    asyncio.run(main())
