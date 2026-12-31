"""P2 acceptance at the HTTP, provider and accounting boundaries."""

import asyncio
import json
import subprocess
from pathlib import Path
from datetime import datetime, timedelta, timezone
from decimal import Decimal
from urllib.parse import parse_qs, urlencode, urlsplit

import aiohttp
from aiohttp import web

from p1 import png
from p2_providers import Gateway, batches, multimedia, objects, post, price, providers, search, videos, voices
from integrations import authorize, instance, random
from lab import HOST, ROOT
from p2_mcp import tools
from p2_routing import composite, direct_search, shared_capacity, delegated
from p2_recovery import recovery
from verify import Console


def deployment(binary, env, db):
    directory = Path(env["NEXTAPI_INTEGRATIONS"]).parent/"release"
    install = ROOT/"deploy/install"
    missing = subprocess.run([install, directory/"missing", directory], capture_output=True)
    assert missing.returncode and b"missing" in missing.stderr and not directory.exists()
    subprocess.run([install, binary, directory], check=True, stdout=subprocess.DEVNULL)
    candidate = directory/"nextapi"
    version = json.loads(subprocess.check_output([candidate, "version"], env={}))
    assert version["embedded_web"] and version["version"]
    schema = db.execute("SELECT max(version) FROM _sqlx_migrations").fetchone()[0]
    assert version["schema"] == schema

    def release(ready, preflight):
        report = json.loads(subprocess.check_output([binary, "releases", candidate], env=env))
        assert report == dict(current=version, candidates=[dict(path=str(candidate),
            direction="same", release=version, preflight=preflight, ready=ready)])

    release(True, "initialized")
    first, checksum = db.execute("SELECT version, checksum FROM _sqlx_migrations ORDER BY version LIMIT 1").fetchone()
    db.execute("UPDATE _sqlx_migrations SET checksum=' ' WHERE version=%s", (first,))
    try:
        release(False, "incompatible schema")
    finally:
        db.execute("UPDATE _sqlx_migrations SET checksum=%s WHERE version=%s", (checksum, first))
    # Only a contiguous prefix can be upgraded by init. A hole is incompatible.
    db.execute("CREATE TEMP TABLE saved_migrations AS TABLE _sqlx_migrations")
    for missing, status in ((first, "incompatible schema"), (schema, "init required")):
        db.execute("DELETE FROM _sqlx_migrations WHERE version=%s", (missing,))
        try:
            release(False, status)
        finally:
            db.execute("INSERT INTO _sqlx_migrations SELECT * FROM saved_migrations WHERE version=%s", (missing,))
    config = Path(env["NEXTAPI_INTEGRATIONS"])
    original = config.read_text()
    invalid = json.loads(original)
    invalid["oauth"]["openai"]["search"]["url"] = "file:///invalid"
    try:
        config.write_text(json.dumps(invalid))
        rejected = subprocess.run([candidate, "serve"], env=env, capture_output=True, timeout=8)
        assert rejected.returncode and b"invalid authorization provider" in rejected.stderr
    finally:
        config.write_text(original)
    # Simulate a newer release in the disposable database before workers start.
    db.execute("""INSERT INTO _sqlx_migrations(version, description, success, checksum, execution_time)
                  VALUES (%s, 'future', true, %s, 0)""", (schema+1, bytes(48)))
    release(False, "incompatible schema")
    refused = subprocess.run([candidate, "serve"], env=env, capture_output=True, timeout=8)
    assert refused.returncode != 0 and b"incompatible schema" in refused.stderr
    db.execute("DELETE FROM _sqlx_migrations WHERE version=%s", (schema+1,))
    return candidate


async def replay(console, path, body, changed, method="POST"):
    operation = random()
    result = await console.api(path, body, method=method, operation=operation)
    assert result == await console.api(path, body, method=method, operation=operation)
    await console.api(path, changed, method=method, operation=operation, status=409)
    return result


async def empty_instance(admin):
    metrics = await admin.api("admin/metrics")
    current = metrics["current"]
    assert all(current[field] == 0 for field in ("active", "capacity", "accounts", "healthy", "users", "qps"))
    assert current["health_percent"] is None and not metrics["history"] and not metrics["models"]
    await admin.api("admin/metrics?group_id=1", status=404)
    for path, accept in (("/models", "application/json"), ("/models", "*/*"),
                         ("/models", "text/html;q=0"), ("/v1/models", "text/html")):
        async with admin.client.get(admin.origin+path, headers={"Accept": accept}) as response:
            assert response.status == 401


async def profiles(admin, buyer, user):
    path = "admin/profiles"
    await buyer.api(path, status=403)
    field = dict(name="Region", kind="text", position=2, from_display_name=False, revision="0")
    create = dict(fields=[field], values=[])
    operation = random()
    first, retry = await asyncio.gather(*(admin.api(path, create, method="PUT", operation=operation) for _ in range(2)))
    assert first == retry
    await admin.api(path, dict(create, fields=[dict(field, position=3)]), method="PUT", operation=operation, status=409)
    await admin.api(path, dict(create, fields=[dict(field, name="region")]), method="PUT", status=409)
    field, = (await admin.api(path))["fields"]
    value = dict(user_id=user, field_id=field["id"], revision="0", value="north")
    await admin.api(path, dict(fields=[dict(field, position=1)], values=[value]), method="PUT")
    read = path+"?users="+user
    saved = await admin.api(read)
    edited, = saved["fields"]
    assert edited["revision"] == "2" and edited["position"] == 1
    assert saved["values"] == [dict(value, revision="1")]
    await admin.api(path, dict(fields=[dict(edited, position=0)], values=[value]), method="PUT", status=412)
    assert await admin.api(read) == saved


async def referrals(admin, buyer, db, user):
    owner = (await admin.api("me"))["id"]
    path = "admin/affiliates"
    rule = dict(user_id=owner, basis_points=1000, code="NORTH", freeze_hours=1, revision="0")
    changes = dict(rules=[rule], reason="new campaign")
    await admin.api(path, dict(changes, rules=[rule, dict(rule, user_id=user, basis_points=10001)]),
                    method="PUT", status=400)
    assert db.execute("SELECT count(*) FROM affiliate_changes").fetchone() == (0,)
    await replay(admin, path, changes, dict(changes, reason="another campaign"), "PUT")
    match, = await admin.api(path+"?search=NORTH")
    assert match["user_id"] == owner
    update = dict(changes, rules=[dict(rule, revision=match["revision"]), dict(rule, user_id=user, code="SOUTH")])
    await admin.api(path, update, method="PUT")
    await admin.api(path, update, method="PUT", status=412)
    assert db.execute("SELECT count(*) FROM affiliate_changes").fetchone() == (3,)
    await admin.api(path, dict(changes, rules=[dict(rule, user_id=user, code=None, basis_points=0, revision="1")]),
                    method="PUT")
    assert await admin.api(path+"?search=SOUTH") == []
    db.execute("INSERT INTO referrals(member_id,owner_id) VALUES (%s,%s)", (user, owner))
    order = await buyer.api("orders", dict(method="stripe", product_id="balance", product_revision="1"), status=201)
    confirm = "orders/"+order["id"]+"/confirm"
    assert (await buyer.api(confirm, {}))["status"] == "paid"
    await buyer.api(confirm, {})
    mine = "me/referrals"
    stats = await admin.api(mine)
    assert len(stats["history"]) == 1 and Decimal(stats["summary"]["frozen"]) == 10
    amount = dict(currency="USD", amount="5")
    await admin.api(mine, amount, status=422)
    db.execute("UPDATE affiliate_entries SET available_at=now() WHERE owner_id=%s", (owner,))
    payout = dict(user_id=owner, amount=amount, confirmed=True, receipt=random())
    await admin.api(path+"/payout", dict(payout, confirmed=False), status=428)
    await buyer.api(path+"/payout", payout, status=403)
    for target, body in ((path+"/payout", payout), (mine, amount)):
        await replay(admin, target, body, dict(body, amount="4") if target == mine else dict(body, receipt=random()))
        if target != mine:
            await admin.api(target, body, status=409)
    assert Decimal((await admin.api("wallet"))["available"]) == 5
    result = await admin.api(mine)
    assert Decimal(result["summary"]["available"]) == 0 and len(result["history"]) == 3


async def operations(admin, buyer):
    path = "admin/ops/policy"
    policy = await admin.api(path)
    async with admin.client.put(admin.origin+"/api/v2/"+path, json=policy,
                                headers={"Origin": admin.origin}, cookies=admin.session) as response:
        assert response.status == 400
    await admin.api(path, dict(policy, retention_days=1), method="PUT", status=400)
    await replay(admin, path, dict(policy, retention_days=45), policy, "PUT")
    await admin.api(path, policy, method="PUT", status=412)
    assert (await admin.api(path))["retention_days"] == 45
    log = "admin/ops/log"
    await buyer.api(log, status=403)
    await admin.api(log, dict(level="trace", seconds=60), method="PUT", status=400)
    operation = random()
    debug = dict(level="debug", seconds=60)
    assert await admin.api(log, debug, method="PUT", operation=operation) == debug
    assert (await admin.api(log))["level"] == "debug"
    reset = dict(level=None, seconds=0)
    await admin.api(log, reset, method="PUT", operation=operation, status=409)
    await admin.api(log, reset, method="PUT")
    assert await admin.api(log, debug, method="PUT", operation=operation) == debug
    assert (await admin.api(log))["level"] == "warn"


async def retention(admin, buyer, db):
    path = "admin/ops/cleanup"
    await admin.api(path, dict(cutoff=datetime.now(timezone.utc).isoformat()), status=422)
    cutoff = dict(cutoff=(datetime.now(timezone.utc)-timedelta(days=46)).isoformat())
    preview = path+"/preview?"+urlencode(cutoff)
    await buyer.api(preview, status=403)
    # Keep the periodic cleanup worker out while we run one bounded production page.
    db.execute("SELECT pg_advisory_lock(829145)")
    try:
        ledger = "SELECT count(*),sum(amount) FROM settlements"
        before = db.execute(ledger).fetchone()
        stamp, = db.execute("""UPDATE probe_samples SET sampled_at=now()-interval '100 days'
                               WHERE id=(SELECT min(id) FROM probe_samples)
                               RETURNING date_trunc('minute',sampled_at)""").fetchone()
        db.execute("SELECT replace_minute(%s)", (stamp,))
        assert await admin.api(preview) == dict(buckets=1, probes=1, errors=0)
        job = await replay(admin, path, cutoff, dict(cutoff=datetime.now(timezone.utc).isoformat()))
        db.execute("SELECT cleanup_page(%s)", (job,))
        operation = random()
        for _ in range(2):
            assert await admin.api(path+"/"+job, method="DELETE", operation=operation) == job
        await admin.api(path+"/"+str(int(job)+1), method="DELETE", operation=operation, status=409)
        await admin.api(path+"/"+job, method="DELETE", status=409)
        row, = await admin.api(path)
        assert row["id"] == job and row["status"] == "cancelled" and row["removed"] == 2
        assert await admin.api(preview) == dict(buckets=0, probes=0, errors=0)
        assert db.execute(ledger).fetchone() == before
    finally:
        db.execute("SELECT pg_advisory_unlock(829145)")


async def setup(mock, admin, buyer, user):
    group = (await admin.api("admin/groups", dict(name="north", platform="openai", models=["public"],
                                                 member_ids=[user], mixed=False), status=201))["id"]
    assert (await admin.api("admin/metrics?group_id="+group))["current"]["accounts"] == 0
    account = (await admin.api("admin/accounts", dict(name="primary", platform="openai", access_mode="oauth",
                               group_ids=[group], capacity=1, enabled=True, cost_multiplier="1"), status=201))["id"]
    await price(admin, group, "public")
    await authorize(mock, admin, "openai", "account", account=account)
    assert (await admin.api("admin/accounts/"+account+"/health", {}))["status"] == "healthy"
    candidates = "admin/candidates?group_id="+group+"&model="
    await buyer.api(candidates+"public", status=403)
    candidate, = await admin.api(candidates+"public")
    assert candidate == dict(account_id=account, platform="openai", proxy=None, active=0, ceiling=1)
    assert await admin.api(candidates+"absent") == []
    return group, account, await buyer.key(group)


async def probes(admin, *accounts):
    path = "admin/probe-templates"
    body = dict(name="standard", seconds=300, remove=False)
    await admin.api(path, dict(body, seconds=3600), method="PUT", status=400)
    template = await replay(admin, path, body, dict(body, seconds=301), "PUT")
    impact = path+"/impact?accounts="+",".join(accounts)
    targets = await admin.api(impact)
    assert {t["id"] for t in targets if t["eligible"]} == set(accounts)
    rows = [dict(id=t["id"], revision=t["revision"]) for t in targets]
    change = dict(template_id=template, revision="1", targets=rows)
    stale = dict(rows[0], revision=str(int(rows[0]["revision"])+1))
    await admin.api(path+"/apply", dict(change, targets=[stale, rows[1]]), status=412)
    assert await admin.api(impact) == targets
    await replay(admin, path+"/apply", change, dict(change, targets=[stale]))
    await admin.api(path+"/apply", change, status=412)
    item, = await admin.api(path)
    assert set(item["references"]) == set(accounts)
    remove = dict(id=template, revision="1", seconds=300, remove=True)
    await admin.api(path, remove, method="PUT", status=409)
    rows = [dict(id=t["id"], revision=t["revision"]) for t in await admin.api(impact)]
    await admin.api("admin/accounts/policy", dict(accounts=rows, seconds=None, proxy=None, paused_until=None),
                    method="PUT", status=204)
    assert not (await admin.api(path))[0]["references"]
    await admin.api(path, remove, method="PUT")
    assert await admin.api(path) == []
    for account in accounts:
        assert (await admin.api("admin/accounts/"+account+"/health", {}))["status"] == "healthy"


async def mailbox(mock, admin, buyer, user):
    path = "me/notifications"
    address = random()[:12]+"@example.org"
    await buyer.api(path, dict(address=address), status=204)
    assert await buyer.api(path) == []
    proof = dict(address=address, code=await asyncio.wait_for(mock.mail.get(), 10))
    await admin.api(path, proof, status=422)
    await buyer.api(path, proof, status=204)
    await buyer.api(path, proof, status=422)
    row, = await buyer.api(path)
    assert row["address"] == address and row["enabled"]
    target = path+"/"+row["id"]
    await admin.api(target, False, method="PUT", status=422)
    for enabled in (False, True):
        await buyer.api(target, enabled, method="PUT", status=204)
        assert (await buyer.api(path))[0]["enabled"] == enabled
    balance = Decimal((await buyer.api("wallet"))["booked"])
    async def adjust(amount):
        await admin.api("admin/adjustments", dict(owner_id=user, reason="notice",
                        change=dict(currency="USD", amount=str(amount))), status=201)

    await adjust(Decimal("0.5")-balance)
    async with asyncio.timeout(50):
        while not mock.deliveries:
            await asyncio.sleep(0.3)
    await adjust(balance-Decimal("0.5"))
    message, = next(iter(mock.deliveries.values()))
    assert message["to"] == [address]
    link = message["text"].splitlines()[-1].split("：")[-1]
    assert link.startswith(buyer.origin+"/api/v2/notifications/unsubscribe?proof=")
    async with buyer.client.get(link) as res:
        assert res.status == 200 and "method=post" in await res.text()
    origin = {"Origin": buyer.origin}
    async with buyer.client.post(link+"!", headers=origin) as res:
        assert res.status == 400, res.status
    assert (await buyer.api(path)) == [row]
    for _ in range(2):
        async with buyer.client.post(link, headers=origin) as res:
            assert res.status == 200, res.status
        stopped, = await buyer.api(path)
        assert stopped["unsubscribed"] and not stopped["enabled"]
    await buyer.api(target, method="DELETE", status=204)
    assert await buyer.api(path) == []


async def moderation(mock, admin, buyer, group, grant, account, db):
    path = "admin/moderation"
    view = path+"/"+group
    await buyer.api(view, status=403)
    assert (await admin.api(view))["policy"] is None
    policy = dict(group_id=group, revision="0", mode="block", threshold=5000, sample_bps=10000,
                  recent_turns=1, excluded=[], strikes=2, ban_minutes=20, session_minutes=10,
                  retention_days=7, scan_images=False, notify=True, keyword_count=0)
    term = "blueberry"
    update = dict(policy=policy, replace=[term, term.upper()])
    for invalid in (dict(scan_images=True), dict(threshold=10001), dict(sample_bps=-1)):
        await admin.api(path, dict(update, policy=dict(policy, **invalid)), method="PUT", status=400)
    await admin.api(path, update, method="PUT")
    await admin.api(path, update, method="PUT", status=412)
    current = (await admin.api(view))["policy"]
    assert current["revision"] == "1" and current["keyword_count"] == 1
    events = dict(group_id=group, ids=[])
    assert await admin.api(path+"/preview", dict(group_id=group, sample=term.upper())) == [0]
    assert await admin.api(path+"/events", events) == []
    before = len(mock.sent)
    calls = db.execute("SELECT count(*) FROM calls WHERE group_id=%s", (group,)).fetchone()
    for sample in (term, term.upper(), "hello"):
        body = dict(model="public", max_tokens=16, messages=[dict(role="user", content=sample)])
        async with buyer.client.post(buyer.origin+"/v1/chat/completions", json=body,
                                     headers={"x-api-key": grant["delivery"]}) as reply:
            assert reply.status == 403, reply.status
    assert len(mock.sent) == before
    assert db.execute("SELECT count(*) FROM calls WHERE group_id=%s", (group,)).fetchone() == calls
    blocked = await admin.api(path+"/events", events)
    assert len(blocked) == 2 and all(e["outcome"] == "blocked" for e in blocked)
    assert term not in str(blocked).lower()
    action = dict(group_id=group, events=[e["id"] for e in blocked], reason="false_positive")
    assert db.execute("""SELECT count(*) FROM ops_mail WHERE kind='moderation' AND source=ANY(%s)""",
                      ([int(key) for key in action["events"]],)).fetchone() == (2,)
    await buyer.api(path+"/actions", dict(action, action="reverse"), status=403)
    await admin.api(path+"/actions", dict(action, group_id=str(int(group)+1), action="reverse"), status=412)
    await admin.api(path+"/actions", dict(action, action="purge"), status=409)
    await replay(admin, path+"/actions", dict(action, action="reverse"), dict(action, action="purge"))
    assert all(e["reversed"] for e in await admin.api(path+"/events", events))
    await admin.api(path+"/actions", dict(action, action="purge"))
    assert await admin.api(path+"/events", events) == []
    body["messages"][0]["content"] = term
    await buyer.api(path, dict(policy=current, remove=0), method="PUT", status=403)
    for change in (dict(excluded=[account]), dict(sample_bps=0, excluded=[])):
        await admin.api(path, dict(policy=dict(current, **change)), method="PUT")
        current = (await admin.api(view))["policy"]
        await post(buyer, {"x-api-key": grant["delivery"]}, "/v1/chat/completions", body)
    assert await admin.api(path+"/events", events) == []
    probe = dict(name="typesafe", model="guard")
    assert await admin.api(path+"/test", probe) == 1250
    rules = dict(current, model="guard", strikes=0, sample_bps=10000, notify=False)
    for detector, status in (("moderation", 502), ("typesafe", 422), ("safety", 200)):
        config = dict(rules, detector=detector, scan_images=detector != "moderation")
        if status == 200:
            await replay(admin, path, dict(policy=config, remove=0), dict(policy=config, remove=1), "PUT")
        else:
            await admin.api(path, dict(policy=config, remove=0), method="PUT", status=status)
            assert (await admin.api(view))["policy"] == current
    assert (await admin.api(view))["policy"]["keyword_count"] == 0
    assert await admin.api(path+"/preview", dict(group_id=group, sample=term)) == []
    assert await admin.api(path+"/test", probe) == 1250
    headers = {"x-api-key": grant["delivery"], "x-nextapi-affinity": random()}
    body["messages"][0]["content"] = "flag"
    chat = "/v1/chat/completions"
    for _ in range(2):
        await post(buyer, headers, chat, body, 403)
    event, = await admin.api(path+"/events", events)
    assert event["score"] == 7500 and event["session"] and "flag" not in str(event)
    exemption = dict(action, events=[event["id"]], action="exempt", minutes=5)
    await admin.api(path+"/actions", exemption)
    await post(buyer, headers, chat, body)
    db.execute("UPDATE moderation_blocks SET until_at=now() WHERE event_id=%s", (event["id"],))
    await post(buyer, headers, chat, body, 403)
    form = aiohttp.FormData({"model": "public", "prompt": "describe"})
    form.add_field("image", png(), content_type="image/png", filename="photo.png")
    async with buyer.client.post(buyer.origin+"/v1/images/edits", headers=headers, data=form) as reply:
        assert reply.status == 403, (reply.status,)
    rows = await admin.api(path+"/events", events)
    pair = [r for r in rows if not r["session"]]
    assert {(r["kind"], r["outcome"], r["score"]) for r in pair} == {
        ("image", "blocked", 7500), ("text", "pass", 2500)}
    ids = [r["id"] for r in pair]
    assert len(await admin.api(path+"/events", dict(events, ids=ids))) == 2
    first = min(datetime.fromisoformat(row["created_at"]) for row in pair)
    scope = dict(events, ids=ids)
    assert not await admin.api(path+"/events", dict(scope, before=first.isoformat()))
    selected = await admin.api(path+"/events", dict(scope, before=datetime.now(timezone.utc).isoformat()))
    assert [row["id"] for row in selected] == ids
    change = await admin.api(path+"/actions", dict(action, events=ids, action="purge"))
    assert db.execute("SELECT unnest(event_ids) FROM moderation_actions WHERE id=%s AND action='purge'",
                      (change,)).fetchall() == [(int(key),) for key in ids]
    assert await admin.api(path+"/events", dict(events, ids=ids)) == []
    current = (await admin.api(view))["policy"]
    await admin.api(path, dict(policy=dict(current, mode="observe", scan_images=False)), method="PUT")
    await admin.api(path+"/test", probe, status=429)
    capacity = (await admin.api(view))["available"]
    mock.scanning.clear()
    plain = {"x-api-key": grant["delivery"]}
    try:
        for _ in range(capacity):
            await post(buyer, plain, chat, body)
        assert (await admin.api(view))["available"] == 0
        await post(buyer, plain, chat, body)
        overload, = await admin.api(path+"/events", dict(events, outcome="error"))
        assert overload["kind"] == "overload"
    finally:
        mock.scanning.set()
    async with asyncio.timeout(8):
        while (await admin.api(view))["available"] != capacity:
            await asyncio.sleep(0.1)
    assert len(await admin.api(path+"/events", dict(events, outcome="observed"))) == capacity
    current = (await admin.api(view))["policy"]
    await admin.api(path, dict(policy=dict(current, mode="off")), method="PUT")


async def resources(admin, buyer, group):
    path = "admin/resources"
    await buyer.api(path, status=403)
    record = dict(source="crs", external_id="west", name="west", platform="openai", capacity=1,
                  cost_multiplier="1", groups=[group], proxy=None)
    batch = dict(accounts=[record], proxies=[])
    preview = path+"/preview"
    await admin.api(preview, dict(batch, accounts=[dict(record, unknown=True)]), status=400)
    change = await admin.api(preview, batch)
    assert change["changes"] == {"crs/west": "create_disabled"}
    request = dict(preview_id=change["preview_id"], batch=batch)
    await admin.api(path, dict(request, batch=dict(batch, accounts=[dict(record, capacity=2)])), status=412)
    operation = random()
    assert await admin.api(path, request, operation=operation) == await admin.api(path, request, operation=operation)
    await admin.api(path, request, status=412)
    assert (await admin.api(preview, batch))["changes"] == {"crs/west": "unchanged"}
    exported = await admin.api(path)
    row, = (a for a in exported["accounts"] if a["source"] == "crs")
    proxy = dict(name="@edge", transport="primary", fallback=None, expires_at=None)
    routes = dict(accounts=[], proxies=[proxy])
    await admin.api(preview, dict(routes, proxies=[dict(proxy, password=random())]), status=400)
    proof = await admin.api(preview, routes)
    await admin.api(path, dict(preview_id=proof["preview_id"], batch=routes))
    assert (await admin.api(path))["proxies"] == [proxy]
    assert row.keys() == record.keys() and row["groups"] == [group]


async def routing(admin, group, grant):
    path = "admin/groups/"+group
    policy = await admin.api(path+"/policy")
    assert [v["id"] for v in policy["grants"]] == [grant["identity"]["id"]]
    key = random()
    created = await admin.api(path+"/copy", "duplicate", operation=key, rev=policy["revision"])
    assert created == await admin.api(path+"/copy", "duplicate", operation=key, rev=policy["revision"])
    fresh = "admin/groups/"+created+"/policy"
    copied = await admin.api(fresh)
    assert copied["grants"] == [] and copied["rules"] == policy["rules"]
    rule = dict(endpoint="*", prefix=False, pattern="public", priority=1, platforms=["openai"])
    rev = copied["revision"]
    change = dict(mixed=True, sort_order=4, rules=[rule])
    await admin.api(fresh, dict(change, rules=[dict(rule, rewrite="public")]), method="PUT", rev=rev, status=422)
    await admin.api(fresh, change, method="PUT", rev=rev, status=204)
    await admin.api(fresh, change, method="PUT", rev=rev, status=412)
    updated = await admin.api(fresh)
    assert updated["rules"][0]["pattern"] == "public" and updated["sort_order"] == 4
    await admin.api(fresh, dict(change, rules=[]), method="PUT", rev=updated["revision"], status=204)
    assert (await admin.api(fresh))["rules"] == []
    assert await admin.api(path+"/policy") == policy


async def shadows(mock, admin, buyer, group, account, grant):
    path = "admin/accounts/"+account
    shadow = dict(name="satellite", groups=[group], quota_dimension="secondary")
    child = await admin.api(path+"/shadow", shadow)
    child_path = "admin/accounts/"+child
    await admin.api(child_path+"/shadow", dict(shadow, name="nested"), status=422)
    view = await admin.api(child_path)
    assert view["parent_id"] == account and view["quota_dimension"] == "secondary" and not view["enabled"]
    policy = path+"/policy"
    rev = (await admin.api(policy))["revision"]
    body = dict(headers={"x-client-name": "worker-${account_id}"}, enabled=True, daily_samples=2, upstream_rate="1")
    await admin.api(policy, dict(body, headers={"host": "outside.invalid"}), method="PUT", rev=rev, status=400)
    await admin.api(policy, body, method="PUT", rev=rev, status=204)
    assert (await admin.api(policy))["headers"] == body["headers"]
    await post(buyer, {"x-api-key": grant["delivery"]}, "/v1/chat/completions",
               dict(model="public", max_tokens=16, messages=[dict(role="user", content="hello")]))
    assert mock.client_name == "worker-"+account
    costs = "admin/groups/"+group+"/costs"
    await admin.api(costs, [child], status=422)
    report = await admin.api(costs, [account])
    assert report == await admin.api(costs)
    entry = next(row for row in report if row["account_id"] == account)
    assert entry["samples"] == 2 and Decimal(entry["projected_profit"]) == 0
    await post(buyer, {"x-api-key": grant["delivery"]}, "/v1/chat/completions",
               dict(model="public", max_tokens=16, messages=[dict(role="user", content="hello")]))
    assert await admin.api(costs, [account]) == report
    receipt = dict(call_id=entry["sample_calls"][0], invoice_line=random(), paid="0.001")
    await admin.api(path+"/costs", receipt, status=204)
    await admin.api(path+"/costs", receipt, status=409)
    reconciled = next(row for row in await admin.api(costs) if row["account_id"] == account)
    assert reconciled["paid_samples"] == 1 and Decimal(reconciled["paid"]) == Decimal(receipt["paid"])
    assert Decimal(reconciled["projected_profit"]) != 0
    return child


async def protocol(buyer, grant):
    versions = (await buyer.api("public/protocol"))["versions"]
    for value, expected in ((versions["maximum"], 200), (versions["minimum"], 200), ("0.0.1", 422),
                            ("invalid", 400)):
        headers = {"x-api-key": grant["delivery"], "x-client-version": value}
        async with buyer.client.get(buyer.origin+"/v1/models", headers=headers) as response:
            assert response.status == expected, (response.status, expected)
            if value == versions["minimum"]:
                assert response.headers["x-recommended-version"] == versions["recommended"]


async def passkeys(origin, account, user):
    process = await asyncio.create_subprocess_exec("node", "scripts/passkeys.mjs", cwd=ROOT/"web",
                                                   stdin=asyncio.subprocess.PIPE)
    await asyncio.wait_for(process.communicate(json.dumps(dict(origin=origin, account=account, user=user)).encode()), 45)
    assert process.returncode == 0


async def social(mock, admin, buyer, user):
    async def callback(console, provider, purpose, status):
        link = await console.api("oauth/"+provider+"/start", dict(purpose=purpose))
        url = urlsplit(link["url"])
        query = parse_qs(url.query)
        if provider.startswith("wechat"):
            assert url.fragment == "wechat_redirect" and "appid" in query
        params = dict(state=query["state"][0], code=random())
        async with console.client.get(query["redirect_uri"][0], params=params,
                                      cookies={"flow": console.session["flow"]}) as response:
            assert response.status == status, (response.status, status)
            if status == 201:
                console.session.update({k: v.value for k, v in response.cookies.items()})
                return (await response.json())["user"]["id"]

    channels = ("wechat_open", "wechat_official", "wechat_mobile", "dingtalk")
    for name in channels:
        await callback(buyer, name, "bind", 204)
        assert await callback(Console(buyer.client, buyer.origin), name, "login", 201) == user
    assert sorted(await buyer.api("me/identities")) == sorted(channels)
    await callback(admin, "wechat_open", "bind", 409)
    info, = (await buyer.api("me/organizations"))["organizations"]
    assert info["organization"] == mock.corp and info["attributes"] == {"title": "editor"}
    assert not (await buyer.api("me/organizations"))["complete_email"]
    mock.subject = random()
    fresh = Console(buyer.client, buyer.origin)
    new = await callback(fresh, "dingtalk", "register", 201)
    assert new != user and (await fresh.api("me/organizations"))["complete_email"]
    address = random()[:12]+"@example.org"
    await fresh.api("me/email", dict(action="request", address=address, password=""), status=204)
    confirm = dict(action="confirm", address=address, code=await asyncio.wait_for(mock.mail.get(), 10))
    await fresh.api("me/email", dict(confirm, code=random()), status=400)
    await fresh.api("me/email", confirm, status=204)
    fresh = Console(buyer.client, buyer.origin)
    assert await callback(fresh, "dingtalk", "login", 201) == new
    assert not (await fresh.api("me/organizations"))["complete_email"]
    assert (await admin.api("admin/email-domains/example.org"))["users"] == 1
    mock.corp = "outside"
    await callback(Console(buyer.client, buyer.origin), "dingtalk", "login", 403)
    assert (await buyer.api("me/organizations"))["organizations"] == [info]


async def refund(admin, buyer, db):
    order = str(db.execute("SELECT id FROM orders WHERE paid_at IS NOT NULL").fetchone()[0])
    amount = dict(currency="USD", scale=2, minor_units="100")
    request = await buyer.api("orders/"+order+"/refund-requests", dict(amount=amount, reason="test"), status=201)
    operation = random()
    for _ in range(2):
        await admin.api("admin/refunds", dict(order_id=order, request_id=request["id"], reason="test"),
                        operation=operation, status=202)
    async with asyncio.timeout(10):
        while not db.execute("SELECT approved_at FROM refunds").fetchone()[0]:
            await asyncio.sleep(0.05)
    entries = await admin.api("me/referrals")
    assert len(entries["history"]) == 4
    assert Decimal(entries["summary"]["available"]) == Decimal("-0.10")
    assert Decimal(entries["summary"]["earnings"]) == Decimal("9.90")
    assert db.execute("SELECT amount FROM affiliate_entries WHERE kind='refund'").fetchone() == (Decimal("-0.10"),)


async def tariffs(admin, buyer, group, grant, db):
    path = "admin/groups/"+group+"/tariff"
    original = await admin.api(path)
    period = dict(layer="group", zone="UTC", weekdays=False, start_minute=0, end_minute=1440, factor="2")
    policy = dict(original, usage_only=True, enforce_grant_window=False, periods=[period])
    for invalid in ([period, period], [dict(period, zone="Unknown")]):
        await admin.api(path, dict(policy, periods=invalid), method="PUT", status=400)
    await replay(admin, path, policy, original, "PUT")
    await admin.api(path, policy, method="PUT", status=412)
    before = (await buyer.api("wallet"))["available"]
    body = dict(model="public", max_tokens=16, messages=[dict(role="user", content="hello")])
    async with buyer.client.post(buyer.origin+"/v1/chat/completions", headers={"x-api-key": grant["delivery"]},
                                 json=body) as res:
        assert res.status == 200, res.status
    assert (await buyer.api("wallet"))["available"] == before
    units, amount = db.execute("SELECT units,amount FROM calls WHERE group_id=%s AND state='settled'", (group,)).fetchone()
    assert units > 0 and amount == 0
    assert db.execute("""SELECT q.usage_only,q.enforce_grant_window,q.tariff_revision
                         FROM calls c JOIN quotes q USING(id) WHERE c.group_id=%s AND c.state='settled'""",
                      (group,)).fetchone() == (True, False, 1)
    night = dict(period, zone="America/New_York", weekdays=True, start_minute=1380, end_minute=60)
    await admin.api(path, dict(original, revision="1", periods=[night, dict(period, layer="channel", factor="3")]),
                    method="PUT")
    headers = {"x-api-key": grant["delivery"]}
    current = await post(buyer, headers, "/v1/usage", None, method="GET")
    schedule = current["tariff"]
    assert schedule["revision"] == "2" and schedule["periods"] == (await admin.api(path))["periods"]
    assert Decimal(schedule["factor"]) == db.execute("SELECT factor FROM tariff_at(%s,%s)",
                                                    (group, current["as_of"])).fetchone()[0]
    # Replay both sides of a weekday midnight and the repeated local hour in November.
    for stamp, expected in (("2100-01-02 05:30Z", 6), ("2100-01-02 06:00Z", 3),
                            ("2100-11-07 05:30Z", 3), ("2100-11-07 06:30Z", 3)):
        assert db.execute("SELECT factor FROM tariff_at(%s,%s)", (group, stamp)).fetchone() == (expected,)
    await admin.api(path, dict(original, revision="2"), method="PUT")


async def traffic(admin, buyer, db, user, grant):
    path = "traffic/minutes?"
    now = datetime.now(timezone.utc).replace(second=0, microsecond=0)
    span = {"from": (now-timedelta(minutes=5)).isoformat(), "to": (now+timedelta(minutes=1)).isoformat()}
    params = dict(span, source="passive", dimension="summary", interval="total", raw="true")
    await buyer.api(path+urlencode(params), status=403)
    await buyer.api(path+urlencode(dict(params, dimension="user", raw="false")), status=403)
    await admin.api(path+urlencode(dict(params, source="mixed")), status=400)
    # The maintenance worker only closes past minutes. Run its production SQL on
    # these fresh facts twice and verify replacement without a wall-clock wait.
    for _ in range(2):
        db.execute("""SELECT replace_minute(bucket) FROM (
                     SELECT date_trunc('minute',created_at) bucket FROM calls
                     UNION SELECT date_trunc('minute',sampled_at) FROM probe_samples
                     UNION SELECT date_trunc('minute',observed_at) FROM gateway_errors) m""")
    volumes = {}
    for source in ("passive", "active"):
        query = dict(params, source=source)
        row, = await admin.api(path+urlencode(query))
        volumes[source] = row["requests"]
        assert row["requests"] > 0
        for dimension in ("model", "group", "latency", "matrix"):
            buckets = await admin.api(path+urlencode(dict(query, interval="minute", dimension=dimension)))
            assert sum(b["requests"] for b in buckets) == row["requests"]
    # Stale probe fixtures fall outside the requested interval. Reconcile raw
    # facts against the very same half-open time range as the public summary.
    assert volumes["active"] == db.execute("""SELECT count(*) FROM probe_samples
        WHERE sampled_at >= %(from)s AND sampled_at < %(to)s""", span).fetchone()[0]
    assert volumes["passive"] == db.execute("""
        SELECT (SELECT count(*) FROM calls c JOIN attempts a ON a.call_id=c.id AND a.ordinal=c.generation
                WHERE c.state IN ('settled','released','review') AND c.created_at >= %(from)s AND c.created_at < %(to)s)
             + (SELECT count(*) FROM gateway_errors x WHERE x.observed_at >= %(from)s AND x.observed_at < %(to)s
                AND NOT EXISTS(SELECT FROM calls c WHERE c.id=x.call_id))""", span).fetchone()[0]
    for dimension in ("grant", "user", "error"):
        rows = await admin.api(path+urlencode(dict(params, dimension=dimension)))
        counts = [row["requests"] for row in rows]
        assert counts == sorted(counts, reverse=True) and sum(counts) == volumes["passive"]
    selected = grant["identity"]["id"]
    filters = dict(params, grants=selected, users=user, dimension="grant", interval="hour")
    buckets = await admin.api(path+urlencode(filters))
    assert {row["dimension"] for row in buckets} == {selected}
    assert await admin.api(path+urlencode(dict(filters, users=(await admin.api("me"))["id"]))) == []
    policy = "admin/ops/policy"
    current = await admin.api(policy)
    await admin.api(policy, dict(current, hidden_models=["public"]), method="PUT")
    visible = await admin.api(path+urlencode(dict(filters, dimension="model", raw="false")))
    assert all(row["dimension"] != "public" for row in visible)
    assert sum(row["requests"] for row in visible) < sum(row["requests"] for row in buckets)
    assert await admin.api(path+urlencode(filters)) == buckets
    target = "admin/traffic/rebuild"
    await admin.api(target, span, status=422)
    window = dict(span, to=now.isoformat())
    await replay(admin, target, window, span)
    await admin.api(target, window)
    assert db.execute("SELECT count(*)=count(DISTINCT bucket) FROM dirty_minutes").fetchone()[0]


async def reports(mock, admin, buyer, group, grant, account, db):
    path = "admin/ops/reports"
    await buyer.api(path, status=403)
    assert (await admin.api(path))["configured"]
    settings = dict(enabled=True, hour_utc=0)
    await admin.api(path, settings, method="PUT", status=422)
    owner = (await admin.api("me"))["id"]
    db.execute("UPDATE users SET verified_email=%s WHERE id=%s", ("ops@example.org", owner))
    await admin.api(path, dict(settings, hour_utc=24), method="PUT", status=400)
    await replay(admin, path, settings, dict(settings, hour_utc=13), "PUT")
    cmd = random()
    source = await admin.api(path, {}, operation=cmd)
    assert source == await admin.api(path, {}, operation=cmd)
    await admin.api(path, settings, method="PUT", operation=cmd, status=409)
    await moderation(mock, admin, buyer, group, grant, account, db)
    delivery, = db.execute("SELECT id::text FROM ops_mail WHERE owner_id=%s AND kind='test' AND source=%s",
                           (owner, source)).fetchall()
    async with asyncio.timeout(35):
        while True:
            result = await admin.api(path)
            assert settings == result["settings"]
            row, = (item for item in result["deliveries"] if item["kind"] == "test")
            assert row["id"] == delivery[0] and row["attempts"] <= 2
            delivered = mock.deliveries.get("notice/"+row["id"], [])
            if len(delivered) == 1:
                db.execute("UPDATE ops_mail SET next_attempt=now() WHERE id=%s AND attempts=1", delivery)
            daily = [item for item in result["deliveries"] if item["kind"] == "daily"]
            notices = [item for item in result["deliveries"] if item["kind"] == "moderation"]
            if (row["state"] == "sent" and len(notices) == 2 and len(daily) == 1
                    and all(n["state"] == "sent" for n in notices+daily)):
                assert len(delivered) == 2 and delivered[0] == delivered[1]
                for sent in notices+daily:
                    letter, = mock.deliveries["notice/"+sent["id"]]
                    assert letter["to"] == ["ops@example.org"]
                assert "Previous UTC day" in letter["text"]
                break
            await asyncio.sleep(0.25)
    await admin.api(path, dict(settings, enabled=False), method="PUT")
    await admin.api(path, {}, status=422)


async def defaults(admin, buyer, group, db):
    path = "admin/routing/defaults"
    current = await admin.api(path)
    grant = dict(label="default", group_ids=[], address_policy=[])
    await buyer.api("keys", grant, status=403)
    await admin.api(path, dict(group_id=group, fallback_model="absent"), method="PUT", rev=current["revision"], status=412)
    await admin.api(path, dict(group_id=group, fallback_model="public"), method="PUT", rev=current["revision"], status=204)
    created = await buyer.api("keys", grant, status=201)
    assert created["identity"]["group_ids"] == [group]
    headers = {"x-api-key": created["delivery"]}
    alias = await post(buyer, headers, "/v1/models/default", None, method="GET")
    assert alias["pricing_model"] == "public"
    await post(buyer, headers, "/v1/chat/completions", dict(model="default", max_tokens=16,
               messages=[dict(role="user", content="hello")]))
    assert db.execute("""SELECT model,units,amount FROM calls WHERE grant_id=%s""",
                      (created["identity"]["id"],)).fetchone() == ("public", 8, Decimal("0.08"))
    await admin.api("keys", grant, status=403)


async def main():
    upstream = Gateway()
    server = web.Application()
    server.router.add_route("*", "/{path:.*}", upstream.answer)
    runner = web.AppRunner(server, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, HOST, upstream.port).start()
    try:
        await recovery(upstream)
        with instance(upstream, host="localhost") as (origin, users, _, _):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin, buyer = Console(client, origin), Console(client, origin)
                await admin.login(users[0])
                user = await buyer.login(users[1])
                await social(upstream, admin, buyer, user)
                group, account, _ = await setup(upstream, admin, buyer, user)
                await delegated(admin, buyer, user, users[1], group, account)
        with instance(upstream, host="localhost", before_serve=deployment) as (origin, users, db, _):
            async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
                admin, buyer = Console(client, origin), Console(client, origin)
                await admin.login(users[0])
                user = await buyer.login(users[1])
                await empty_instance(admin)
                await profiles(admin, buyer, user)
                await referrals(admin, buyer, db, user)
                await operations(admin, buyer)
                group, account, grant = await setup(upstream, admin, buyer, user)
                await passkeys(origin, users[1], user)
                await refund(admin, buyer, db)
                await tariffs(admin, buyer, group, grant, db)
                await search(upstream, admin, buyer, group, account, grant, db)
                await resources(admin, buyer, group)
                await routing(admin, group, grant)
                child = await shadows(upstream, admin, buyer, group, account, grant)
                await protocol(buyer, grant)
                await batches(upstream, admin, buyer, user, db)
                await objects(upstream, admin, buyer, user, db)
                grok = await multimedia(upstream, admin, buyer, user, db)
                await probes(admin, account, grok)
                await providers(upstream, admin, buyer, user, db)
                await mailbox(upstream, admin, buyer, user)
                await reports(upstream, admin, buyer, group, grant, account, db)
                await traffic(admin, buyer, db, user, grant)
                await retention(admin, buyer, db)
                await defaults(admin, buyer, group, db)
                await voices(upstream, buyer, group, grant)
                await videos(upstream, admin, buyer, group, grant, db)
                await composite(upstream, admin, buyer, user, db)
                await direct_search(upstream, admin, buyer, user, db)
                await shared_capacity(upstream, admin, buyer, group, account, child, grant, db)
                await tools(admin, buyer, db, users, group, account, user)
    finally:
        await runner.cleanup()


if __name__ == "__main__":
    asyncio.run(main())
