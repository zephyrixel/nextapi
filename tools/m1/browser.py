"""Drive the real embedded console in an isolated integration installation."""
import json
import subprocess

from integrations import Providers, instance
from lab import ROOT

provider = Providers()
provider.email_policy = dict(turnstile=dict(site_key=provider.app, secret=provider.secret,
                                           verify_url=provider.base+"/challenge"))
with instance(provider) as (origin, users, db, _):
    member = str(db.execute("SELECT id FROM users WHERE NOT admin").fetchone()[0])
    subprocess.run(["node", "scripts/operations.mjs"], cwd=ROOT/"web", check=True,
                   input=json.dumps(dict(origin=origin, users=users, member=member)), text=True)
    assert db.execute("SELECT count(*) FROM subscription_periods").fetchone() == (1,)
    assert db.execute("SELECT revision,revoked_at IS NULL FROM subscriptions").fetchone() == (3, True)
    assert db.execute("SELECT count(*) FROM prices").fetchone() == (1,)
    assert db.execute("SELECT ceiling FROM capacity WHERE kind='account'").fetchone() == (3,)
    assert db.execute("SELECT count(*) FROM settlements WHERE business_kind='voucher'").fetchone() == (1,)
    assert db.execute("SELECT count(*) FROM calls").fetchone() == (0,)
    assert not db.execute("SELECT 1 FROM email_challenges").fetchone()
    print("Embedded group, OAuth account, capacity, price, subscription, redemption and unavailable Turnstile passed")
