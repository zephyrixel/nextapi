import os
import subprocess

from lab import postgres

with postgres() as port:
    subprocess.run(
        ["cargo", "test", "--locked", "-p", "nextapi", "--test", "postgres",
         "--test", "contention", "--test", "accounting", "--", "--ignored"],
        check=True, env=dict(os.environ, M0_PG_PORT=str(port)),
    )
