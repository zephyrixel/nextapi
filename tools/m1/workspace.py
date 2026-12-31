"""Exercise the embedded console and durable control writes on a disposable installation."""
import asyncio
import json

from aiohttp import web
from aiohttp.test_utils import TestServer

from integrations import Providers, instance
from lab import HOST, ROOT


class Workspace(Providers):
    def config(self, origin):
        config = super().config(origin)
        config["publication"] = dict(documents=[
            dict(id="guide", title="Quick start", body="## Introduction", published=True),
            dict(id="draft", title="Draft page", body="Unreleased", published=False),
        ])
        return config


async def exercise():
    provider = Workspace()
    provider.email_policy = dict(require_invitation=True, registration_terms="Workspace agreement")

    # Deliver the one-time email directly to the test browser's private input pipe.
    async def deliver(request):
        reply = await provider.answer(request)
        browser.stdin.write((await provider.mail.get() + "\n").encode())
        return reply

    mail = web.Application()
    mail.router.add_post("/emails", deliver)
    async with TestServer(mail, host=HOST, port=provider.port):
        with instance(provider) as (origin, users, db, _):
            browser = await asyncio.create_subprocess_exec("node", "scripts/workspace.mjs", cwd=ROOT/"web",
                                                           stdin=asyncio.subprocess.PIPE)
            try:
                browser.stdin.write((json.dumps(dict(origin=origin, users=users)) + "\n").encode())
                result = await asyncio.wait_for(browser.wait(), 90)
                assert result == 0
            finally:
                if browser.returncode is None:
                    browser.kill()
                    await browser.wait()
            assert db.execute("SELECT active,revoked,address_policy::text[],revision FROM grants").fetchone() == (
                False, True, ["127.0.0.1/32"], 3)
            assert db.execute("SELECT display_name FROM users WHERE name='member'").fetchone() == ("Member",)
            assert db.execute("SELECT count(*) FROM calls").fetchone() == (0,)
            assert db.execute("SELECT count(*) FROM announcement_reads").fetchone() == (1,)
            assert db.execute("""SELECT w.booked FROM registration_consents c JOIN wallets w ON w.owner_id=c.user_id
                JOIN credit_vouchers v ON v.redeemed_by=c.user_id WHERE v.registration_only""").fetchall() == [(7,)]
            print("Embedded signup, workspace, profile, grant policy, revocation and mobile layout passed")


if __name__ == "__main__":
    asyncio.run(exercise())
