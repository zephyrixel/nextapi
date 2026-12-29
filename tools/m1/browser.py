import json
import subprocess

from cluster import base, cluster
from lab import ROOT

with cluster() as (nodes, users, db, _):
    subprocess.run(["node", "scripts/simulation.mjs"], cwd=ROOT/"web", check=True,
                   input=json.dumps(dict(origin=base(nodes[0]), admin=users[0], member=users[1])), text=True)
    assert db.execute("select booked,held from wallets where booked>0").fetchone() == (84, 0)
    assert db.execute("""select q.reserved,c.amount,o.input_units,o.units,o.cached_input from quotes q
        join calls c using(id) join observations o on o.attempt_id=c.output_attempt""").fetchall()==[(45,16,10,18,4)]
    assert db.execute("select count(*),count(paid_at),count(cancelled_at) from orders").fetchone() == (9, 1, 8)
    assert db.execute("select count(*) from simulated_captures").fetchone() == (1,)
    assert db.execute("select count(*) from setting_changes").fetchone() == (1,)
    assert db.execute("""select count(*) from accounts a join capacity c on c.kind='account' and c.resource_id=a.id
                         where c.ceiling=3 and a.platform='compatible'""").fetchone() == (2,)
