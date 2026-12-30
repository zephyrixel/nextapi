"""Exercise the embedded console and durable control writes on a disposable installation."""
import json
import subprocess

from integrations import Providers, instance
from lab import ROOT

with instance(Providers()) as (origin, users, db, _):
    subprocess.run(["node", "scripts/workspace.mjs"], cwd=ROOT/"web", check=True,
                   input=json.dumps(dict(origin=origin, users=users)), text=True)
    assert db.execute("""SELECT active,revoked,address_policy::text[],revision FROM grants""").fetchone() == (
        False, True, ["127.0.0.1/32"], 3)
    assert db.execute("SELECT display_name FROM users WHERE NOT admin").fetchone() == ("Member",)
    assert db.execute("SELECT count(*) FROM calls").fetchone() == (0,)
    assert db.execute("SELECT count(*) FROM announcement_reads").fetchone() == (1,)
    print("Embedded workspace, profile, grant policy, revocation and mobile layout passed")
