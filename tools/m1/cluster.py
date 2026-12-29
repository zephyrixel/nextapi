"""One disposable database and wait room shared by two real processes."""
from contextlib import ExitStack, contextmanager, nullcontext
import json
import secrets
import subprocess
import tempfile

import psycopg
from lab import HOST, ROOT, port, postgres, redis_server, service


@contextmanager
def cluster(model=None, binary=None, *, on_line=None, database=None, second_port=None):
    binary = binary or ROOT / "target/debug/nextapi"
    with (postgres() if database is None else nullcontext(database)) as pg, redis_server() as cache, tempfile.TemporaryDirectory() as tmp, ExitStack() as stack:
        database_url = f"postgresql://{HOST}:{{}}/postgres?user=postgres"
        env = dict(NEXTAPI_MODE="simulation", TOKIO_WORKER_THREADS="2",
                   NEXTAPI_DATABASE=database_url.format(pg),
                   NEXTAPI_REDIS=f"redis://{HOST}:{cache}")
        if model:
            env["NEXTAPI_MODEL"] = f"{HOST}:{model}"
        users = [dict(name=name, password=secrets.token_urlsafe()) for name in ("operator", "member", "visitor")]

        def initialize(accounts):
            return subprocess.run([binary, "init"], input=json.dumps(accounts), text=True, env=env,
                                  stdout=subprocess.PIPE, check=True).stdout.strip()

        assert initialize(users) == "initialized"
        assert initialize([dict(name=users[0]["name"], password=secrets.token_urlsafe())]) == "already initialized"
        db = stack.enter_context(psycopg.connect(host=HOST, port=pg, user="postgres", autocommit=True))
        nodes = []
        for db_port in (pg, second_port or pg):
            listen = port()
            env["NEXTAPI_DATABASE"] = database_url.format(db_port)
            pid = stack.enter_context(service([binary, "serve"], tmp, b"simulation ready", on_line=on_line,
                                              env=dict(env, NEXTAPI_LISTEN=f"{HOST}:{listen}")))
            nodes.append((listen, pid))
        yield nodes, users, db, cache


def base(node):
    return f"http://{HOST}:{node[0]}"
