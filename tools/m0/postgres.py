import os
import subprocess

from lab import postgres, redis_server

os.environ.setdefault("REDIS_BIN", "redis-server")
with postgres() as port, redis_server() as cache:
    subprocess.run(
        ["cargo", "test", "--locked", "-p", "storage", "--lib", "-p", "runtime", "--features", "nextapi/fixtures",
         "-p", "nextapi", "--bin", "nextapi", "--test", "postgres",
         "--test", "contention", "--test", "accounting", "--", "--ignored"],
        check=True, env=dict(os.environ, M0_PG_PORT=str(port), M0_REDIS_PORT=str(cache)),
    )
