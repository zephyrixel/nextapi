"""Crash between provider submission and completion in a disposable service."""

import asyncio
import os
import signal
from pathlib import Path

import aiohttp

from integrations import instance, random
from lab import HOST, port, service
from p2_providers import post, price, provision
from verify import Console


async def recovery(mock):
    def capture(binary, env, _):
        nonlocal command, environment
        command, environment = [binary, "serve"], env
        return binary

    command = environment = None
    with instance(mock, before_serve=capture) as (origin, users, db, pid):
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            admin, buyer = Console(client, origin), Console(client, origin)
            await admin.login(users[0])
            user = await buyer.login(users[1])
            await admin.api("admin/adjustments", dict(owner_id=user, reason="media",
                            change=dict(currency="USD", amount="5")), status=201)
            group, account, headers = await provision(mock, admin, buyer, user, "grok", "grok")
            await price(admin, group, "grok", "video", "millisecond")
            policy = "admin/accounts/"+account+"/grok"
            await admin.api(policy, dict(team="west", media=True, free_calls=1), method="PUT", status=204)
            limit = await admin.api("admin/limits", dict(scope_kind="account", scope_id=account, period="day",
                                    ceiling=dict(amount="1", currency="USD")), status=201)
            window = """SELECT used, held FROM quota_windows WHERE generation=%s AND scope_kind='account'"""
            create = "/v1/videos/generations"
            hdr = {**headers, "Prefer": "respond-async", "Idempotency-Key": random()}
            movie = dict(model="grok", prompt="takeover", duration=2)
            job = await post(buyer, hdr, create, movie, 202)
            assert await asyncio.wait_for(mock.claimed.get(), 10) == 1
            key = job["id"]
            assert mock.polls == 1 and len(mock.jobs) == 1
            used, held = db.execute(window, (limit["id"],)).fetchone()
            assert used == 0 and held > 0
            reset = "admin/accounts/"+account+"/limits/"+limit["id"]+"/reset"
            replacement = await admin.api(reset, {})
            assert db.execute(window, (limit["id"],)).fetchone() == (used, held)
            # Only terminate the child created by this instance. The remote response is still blocked.
            os.kill(pid, signal.SIGKILL)
            await asyncio.to_thread(os.waitid, os.P_PID, pid, os.WEXITED | os.WNOWAIT)
            root = Path(environment["NEXTAPI_INTEGRATIONS"]).parent

            def expire(claim):
                assert db.execute("""UPDATE media_jobs SET next_poll=now()
                    WHERE call_id=%s AND claim=%s AND next_poll IS NOT NULL""", (key, claim)).rowcount == 1

            # Advance just the poll lease. Let a second worker finish before the
            # first live poll returns a contradictory failure for its stale claim.
            expire(1)
            with service(command, root, b"integration ready", env=environment):
                assert await asyncio.wait_for(mock.claimed.get(), 10) == 2
                expire(2)
                peer = dict(environment, NEXTAPI_LISTEN=f"{HOST}:{port()}")
                with service(command, root, b"integration ready", env=peer):
                    assert await asyncio.wait_for(mock.claimed.get(), 10) == 3
                    async with asyncio.timeout(10):
                        while db.execute("SELECT state FROM calls WHERE id=%s", (key,)).fetchone() == ("running",):
                            await asyncio.sleep(0.1)
                    mock.poll_ready.set()
                    results = await asyncio.gather(*(post(buyer, hdr, create, movie) for _ in range(3)))
                    assert all(r == results[0] for r in results) and results[0]["video"]["duration"] == 2
                    await post(buyer, hdr, create, dict(movie, duration=1), 409)
                    meta = await post(buyer, headers, "/v1/videos/"+key, None, method="GET")
                    assert meta["video"]["duration_ms"] == 2000
                    assert await post(buyer, headers, meta["video"]["url"], None, method="GET") == results[0]
                    assert (await admin.api(policy))["used"] == 1
            assert db.execute(window, (limit["id"],)).fetchone() == (held, 0)
            assert not db.execute(window, (replacement["id"],)).fetchall()
            assert mock.polls == 3 and len(mock.jobs) == 1
            assert db.execute("""SELECT j.claim,c.units,c.state,j.next_poll,s.amount=-c.amount,c.amount=0.02
                FROM calls c JOIN media_jobs j ON j.call_id=c.id
                JOIN settlements s ON s.business_kind='call' AND s.business_id=c.id AND s.fee_kind='usage'
                """).fetchall() == [(3, 2000, "settled", None, True, True)]
