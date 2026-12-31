"""Exercise the management catalog through public discovery and delegated HTTP."""
import base64
import hashlib
import json
from urllib.parse import parse_qs, urlsplit

from integrations import random


async def connect(admin, meta, resource, client_id, redirect, names, password=None):
    verifier = random()+random()
    challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
    request = dict(client_id=client_id, redirect_uri=redirect, resource=resource)
    consent = dict(request, response_type="code", code_challenge=challenge, code_challenge_method="S256",
                   state=random(), scope=" ".join(names))
    path = "me/mcp/consent"
    if not password:
        await admin.api(path, dict(consent, approved=names+["admin_update_user"]), status=403)
    approved = dict(consent, approved=names, password=password)
    query = parse_qs(urlsplit((await admin.api(path, approved))["location"]).query)
    assert query["state"] == [consent["state"]] and query["iss"] == [admin.origin]
    exchange = dict(request, grant_type="authorization_code", code=query["code"][0], code_verifier=verifier)
    async with admin.client.post(meta["token_endpoint"], data=exchange) as reply:
        assert reply.status == 200, reply.status
        auth = await reply.json()
    assert set(auth["scope"].split()) == set(names)
    headers = {"Authorization": " ".join((auth["token_type"], auth["access_token"]))}

    async def rpc(method, params=None, status=200):
        msg = dict(jsonrpc="2.0", method=method, params=params or {})
        if status != 202:
            msg["id"] = 1
        async with admin.client.post(resource, json=msg, headers=headers) as response:
            assert response.status == status, (method, response.status)
            if status != 200:
                return
            data = await response.json()
            if method == "initialize":
                headers["Mcp-Session-Id"] = response.headers["Mcp-Session-Id"]
                headers["Mcp-Protocol-Version"] = data["result"]["protocolVersion"]
            return data

    await rpc("initialize", dict(protocolVersion="negotiate"))
    assert "error" in await rpc("tools/list")
    await rpc("notifications/initialized", status=202)
    catalog = (await rpc("tools/list"))["result"]["tools"]
    assert sorted(item["name"] for item in catalog) == sorted(names)
    return rpc, catalog, headers, auth


async def register(admin):
    client = admin.client
    discovery = admin.origin+"/.well-known/oauth-"
    async with client.get(discovery+"authorization-server") as res:
        meta = await res.json()
    async with client.get(discovery+"protected-resource/api/v2/mcp") as res:
        public = await res.json()
    resource = public["resource"]
    names = public["scopes_supported"]
    assert len(set(names)) == len(names) == 37 and names == meta["scopes_supported"]
    assert meta["issuer"] == admin.origin and resource == admin.origin+"/api/v2/mcp"
    redirect = admin.origin+"/done"
    for uri, expected in (("http://outside.invalid/", 400), (redirect, 201)):
        async with client.post(meta["registration_endpoint"], json=dict(redirect_uris=[uri])) as reply:
            assert reply.status == expected, reply.status
            registration = await reply.json()
    client_id = registration["client_id"]
    return meta, resource, client_id, redirect


async def tools(admin, buyer, db, users, group, account, user):
    client = admin.client
    args = await register(admin)
    meta, resource, client_id, _ = args
    names = meta["scopes_supported"]
    assert all(s.startswith("user_") for s in (await buyer.api("me/mcp"))["scopes"])
    read = ["user_get_profile", "user_list_usage"]
    limited, _, headers, auth = await connect(buyer, *args, read)
    # Compare the same real media calls through both user entry points.
    audio_group = db.execute("""SELECT group_id FROM calls WHERE user_id=%s
        AND dimension='realtime_audio' AND state='settled' LIMIT 1""", (user,)).fetchone()[0]
    fields = dict(group_id=str(audio_group), limit=50)
    page = await buyer.api(f"usage?group_id={audio_group}&limit=50")
    result = (await limited("tools/call", dict(name="user_list_usage", arguments=fields)))["result"]
    assert not result["isError"]
    mcp_page = json.loads(result["content"][0]["text"])
    # Each first page stamps its own read time. The group fits in one page.
    assert mcp_page["as_of"] >= page["as_of"]
    assert mcp_page["next_cursor"] is page["next_cursor"] is None
    assert mcp_page["items"] == page["items"]
    expected = [dict(dimension="realtime_audio", unit="millisecond", value="2")]
    assert any(item.get("units") == expected for item in page["items"])
    for name in names:
        answer = await limited("tools/call", dict(name=name))
        if name in read:
            assert not answer["result"]["isError"]
        else:
            assert answer["error"]["message"] == "Insufficient scope"
    async with client.get(resource, headers=headers) as stream:
        assert stream.status == 200 and stream.content_type == "text/event-stream"
    async with client.delete(resource, headers=headers) as closed:
        assert closed.status == 204
    async with client.post(meta["revocation_endpoint"], data=dict(client_id=client_id, token=auth["access_token"])) as res:
        assert res.status == 200
    await limited("ping", status=401)

    rpc, catalog, _, _ = await connect(admin, *args, names, users[0]["password"])
    writes = {item["name"] for item in catalog if not item["annotations"]["readOnlyHint"]}
    assert len(writes) == 14
    for item in catalog:
        name = item["name"]
        assert ("idempotency_key" in item["inputSchema"]["required"]) == (name in writes)
        if name in writes:
            result = await rpc("tools/call", dict(name=name, arguments={}))
            assert result["result"]["isError"]

    async def call(name, /, **fields):
        if name in writes:
            fields["idempotency_key"] = random()
        for _ in range(2 if name in writes else 1):
            reply = (await rpc("tools/call", dict(name=name, arguments=fields)))["result"]
            assert not reply["isError"], name
        return json.loads(reply["content"][0]["text"])

    await exercise(call, db, admin, user, group, account, catalog, writes)
    for action, expected in (("invoke", set(names)), ("denied", set(names)-set(read))):
        rows = db.execute("SELECT DISTINCT split_part(action,'.',3) FROM audit WHERE action LIKE %s",
                          ("mcp."+action+".%",))
        assert {row[0] for row in rows} == expected
    connection, = (await admin.api("me/mcp"))["connections"]
    await admin.api("me/mcp/"+connection["id"], method="DELETE", status=204)
    await rpc("ping", status=401)


async def exercise(call, db, admin, user, group, account, catalog, writes):
    def rev(table, target):
        version, = db.execute(f"SELECT revision FROM {table} WHERE id=%s", (target,)).fetchone()
        return dict(id=target, revision=str(version))

    owner = (await admin.api("me"))["id"]
    made = await call("admin_create_group", name="delegated", member_ids=[owner], models=["public"],
                      platform="openai", mixed=False)
    copied = made["id"]
    await call("admin_update_group", **rev("groups", copied), sort_order=2)
    issued = await call("user_create_api_key", label="delegated", group_ids=[copied], address_policy=[])
    assert "delivery" not in issued
    grant = issued["identity"]["id"]
    await call("user_update_api_key", **rev("grants", grant), label="renamed")
    amount = dict(currency="USD", amount="5")
    plan = await call("admin_assign_subscription", user_id=user, group_id=group, days=1, timezone="UTC", daily=amount)
    sub = plan["id"]
    await call("admin_extend_subscription", **rev("subscriptions", sub), days=1)
    targets = dict(user_get_api_key=grant, admin_get_user=user, admin_get_group=group,
                   admin_get_account=account, admin_get_subscription=sub)
    for item in catalog:
        name = item["name"]
        if name not in writes:
            await call(name, **(dict(id=targets[name]) if name in targets else {}))
    await call("admin_revoke_subscription", **rev("subscriptions", sub))
    await call("user_delete_api_key", **rev("grants", grant))
    await call("admin_update_user_balance", owner_id=user, change=amount, reason="operations")
    await call("admin_update_account", **rev("accounts", account), capacity=2)
    await call("admin_set_account_schedulable", **rev("accounts", account), enabled=True)
    await call("admin_clear_account_error", **rev("accounts", account))
    await call("admin_update_user", **rev("users", user), capacity=2)
    empty = await call("admin_create_group", name="temporary", member_ids=[owner], models=["public"],
                       platform="openai", mixed=False)
    await call("admin_delete_group", **rev("groups", empty["id"]))
