"""Cross-provider routing, authority changes and frozen billing evidence."""

import asyncio
from datetime import datetime, timedelta, timezone
from decimal import Decimal

from integrations import random
from p2_mcp import connect, register
from p2_providers import post, price, provision


async def composite(mock, admin, buyer, user, db):
    body = dict(name="mix", platform="zhipu", models=["shared"], member_ids=[user], mixed=True)
    group = (await admin.api("admin/groups", body, status=201))["id"]
    await price(admin, group, "shared")
    headers = {"x-api-key": (await buyer.key(group))["delivery"]}
    batch = []
    for platform in ("zhipu", "deepseek"):
        account = await admin.api("admin/accounts", dict(name="mix-"+platform, platform=platform,
                                  access_mode="direct", group_ids=[group], capacity=1, enabled=True,
                                  cost_multiplier="1"), status=201)
        material = dict(access_token=random(), expires_at=(datetime.now(timezone.utc)+timedelta(hours=1)).isoformat())
        batch.append(dict(account_id=account["id"], revision=account["revision"], provider=platform+"-payg",
                          material=material))

    path = "admin/resources/authorizations"
    await buyer.api(path, batch, status=403)
    await admin.api(path, [batch[0], batch[0]], status=400)
    await admin.api(path, [batch[0], dict(batch[1], revision="100")], status=412)
    for row in batch:
        a = await admin.api("admin/accounts/"+row["account_id"])
        assert a["revision"] == row["revision"] and not a["configured"]
    cmd = random()
    assert await admin.api(path, batch, operation=cmd) == await admin.api(path, batch, operation=cmd)
    for row in batch:
        assert (await admin.api("admin/accounts/"+row["account_id"]+"/health", {}))["status"] == "healthy"

    policy = "admin/groups/"+group+"/policy"
    preview = dict(group_id=group, model="shared", operation="chat", transport="json", required_features=[])
    data = dict(model="shared", max_tokens=16, messages=[dict(role="user", content="hello")])
    chat = "/v1/chat/completions"
    before = len(mock.requests)
    await admin.api("admin/prices/preview", preview, status=409)
    await post(buyer, headers, chat, data, 409)
    assert len(mock.requests) == before
    wildcard = dict(endpoint="*", pattern="sha", prefix=True, priority=1, platforms=["zhipu"])
    explicit = dict(wildcard, endpoint="chat", priority=2, platforms=["deepseek", "zhipu"])
    exact = dict(wildcard, pattern="shared", prefix=False, priority=3)
    change = dict(mixed=True, sort_order=1, rules=[dict(exact, rewrite="absent")])
    revision = (await admin.api(policy))["revision"]
    await admin.api(policy, change, method="PUT", rev=revision, status=422)
    for rules, expected, path, target in (
            ([wildcard, explicit, exact], ["zhipu"], "/api/paas/v4/chat/completions", "internal"),
            ([dict(exact, rewrite="alternate")], ["zhipu"], "/api/paas/v4/chat/completions", "alternate-target"),
            ([wildcard, explicit], explicit["platforms"], "/chat/completions", "internal")):
        revision = (await admin.api(policy))["revision"]
        await admin.api(policy, dict(mixed=True, sort_order=1, rules=rules), method="PUT", rev=revision, status=204)
        result = await admin.api("admin/prices/preview", preview)
        assert [c["platform"] for c in result["candidates"]] == expected
        assert (await post(buyer, headers, chat, data))["model"] == "shared"
        assert mock.requests[-1] == path and mock.last_model == target
        assert db.execute("""SELECT account_id::text FROM attempts a JOIN calls c ON c.output_attempt=a.id
                             WHERE group_id=%s ORDER BY c.id DESC LIMIT 1""",
                          (group,)).fetchone() == (result["candidates"][0]["account_id"],)

    # Change the active price after the upstream accepted the first HTTP request.
    tariff = "admin/groups/"+group+"/tariff"
    initial = await admin.api(tariff)
    period = dict(layer="channel", zone="Asia/Shanghai", weekdays=False, start_minute=0, end_minute=1440, factor="2")
    await admin.api(tariff, dict(initial, periods=[period]), method="PUT")

    async def next_rate():
        await admin.api(tariff, dict(initial, revision="1"), method="PUT")

    mock.switch = next_rate
    await post(buyer, headers, chat, data)
    assert mock.requests[-2:] == ["/chat/completions", "/api/paas/v4/chat/completions"]
    assert db.execute("""SELECT c.units,c.amount,q.tariff_revision,c.generation FROM calls c JOIN quotes q USING(id)
                         WHERE c.group_id=%s ORDER BY c.id DESC LIMIT 1""",
                      (group,)).fetchone() == (5, Decimal("0.10"), 1, 2)


async def direct_search(mock, admin, buyer, user, db):
    group, _, _ = await provision(mock, admin, buyer, user, "openai", "direct")
    await price(admin, group, "direct", "search_success", "request")
    grant = await buyer.api("keys", dict(label="single", group_ids=[group], address_policy=[],
                            quota=dict(amount="0.00001", currency="USD")), status=201)
    query = dict(model="direct", query="topic")
    headers = {"x-api-key": grant["delivery"]}
    before = len(mock.requests)
    await post(buyer, headers, "/alpha/search", query)
    await post(buyer, headers, "/alpha/search", query, 422)
    assert mock.requests[before:] == ["/v1/alpha/search"]
    assert db.execute("SELECT sum(amount) FROM calls WHERE group_id=%s", (group,)).fetchone() == (Decimal("0.00001"),)


async def shared_capacity(mock, admin, buyer, group, account, child, grant, db):
    path = "admin/accounts/"+child
    view = await admin.api(path)
    assert view["capacity_id"] == account
    await admin.api(path, dict(enabled=True), method="PATCH", rev=view["revision"])
    headers = {"x-api-key": grant["delivery"]}
    chat = "/v1/chat/completions"
    body = dict(model="public", max_tokens=16, messages=[dict(role="user", content="drain")])
    probe = dict(body, messages=[dict(role="user", content="hello")])
    async with asyncio.TaskGroup() as tasks:
        tasks.create_task(post(buyer, headers, chat, body))
        assert await asyncio.wait_for(mock.inflight.get(), 6) == "drain"
        try:
            assert db.execute("SELECT resource_id::text FROM slot WHERE kind='account'").fetchall() == [(account,)]
            second = tasks.create_task(post(buyer, headers, chat, probe))
            await asyncio.sleep(0.25)
            assert not second.done() and mock.inflight.empty()
            assert db.execute("SELECT count(*) FROM slot WHERE kind='account'").fetchone() == (1,)
        finally:
            mock.finish["drain"].set()
    mock.reject_once = True
    await post(buyer, headers, chat, probe)
    attempts = db.execute("""SELECT account_id::text,acceptance FROM attempts
                         WHERE call_id=(SELECT max(id) FROM calls WHERE group_id=%s) ORDER BY ordinal""", (group,)).fetchall()
    assert {a for a, _ in attempts} == {account, child}
    assert [state for _, state in attempts] == ["rejected", "accepted"]
    await post(buyer, headers, chat, probe)
    assert db.execute("""SELECT account_id::text FROM attempts WHERE call_id=(
                        SELECT max(id) FROM calls WHERE group_id=%s)""", (group,)).fetchall() == [(attempts[1][0],)]
    await admin.api("admin/accounts/"+account+"/authorization", method="DELETE", status=204)
    await post(buyer, headers, chat, probe, 422)


async def delegated(admin, buyer, user, login, group, account):
    # A transport shared with another group must not identify its other accounts.
    peer = await admin.api("admin/groups", dict(name="east", platform="openai", models=["public"],
                           member_ids=[user], mixed=False), status=201)
    outside = await admin.api("admin/accounts", dict(name="east", platform="openai", access_mode="oauth",
                              group_ids=[peer["id"]], capacity=1, cost_multiplier="1", enabled=False), status=201)
    route = dict(name="@regional", transport="primary")
    await admin.api("admin/proxies", route, method="PUT", status=204)
    targets = []
    for key in (account, outside["id"]):
        current = await admin.api("admin/accounts/"+key)
        targets.append(dict(id=key, revision=current["revision"]))
    await admin.api("admin/accounts/policy", dict(accounts=targets, proxy=route["name"]), method="PUT", status=204)
    await admin.api("admin/accounts/"+account+"/health", {})
    query = "admin/candidates?model=public&group_id="
    own, = await admin.api(query+group)
    assert own["proxy"] == route["name"]
    actor = await buyer.api("me")
    scope = dict(actions=["batch"], batch_group_ids=[group])
    await admin.api("admin/users/"+user+"/permissions", scope, method="PUT", rev=actor["authority_revision"])
    await buyer.login(login)
    assert await buyer.api(query+group) == [dict(own, proxy=None)]
    assert await buyer.api(query+peer["id"]) == []
    await buyer.api("admin/groups", status=403)
    await buyer.api("admin/proxies", status=403)
    assert all(s.startswith("user_") for s in (await buyer.api("me/mcp"))["scopes"])
    rpc, _, _, _ = await connect(buyer, *await register(buyer), ["user_get_profile"])
    for key in (account, outside["id"]):
        result = await rpc("tools/call", dict(name="admin_get_account", arguments=dict(id=key)))
        assert result["error"]["message"] == "Insufficient scope"
