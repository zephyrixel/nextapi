"""Disposable local services. Read readiness events, never retain service output."""
import os
import secrets
import shutil
from signal import SIGKILL
import socket
import subprocess
import tempfile
import threading
from contextlib import ExitStack, contextmanager
from pathlib import Path

HOST = "127.0.0.1"
ROOT = Path(__file__).resolve().parents[2]


def port():
    with socket.socket() as sock:
        sock.bind((HOST, 0))
        return sock.getsockname()[1]


@contextmanager
def service(argv, directory, ready, *, on_line=None, **kwargs):
    with subprocess.Popen(argv, cwd=directory, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, **kwargs) as proc:
        signal = threading.Event()
        started = False

        def drain():
            nonlocal started
            for line in proc.stdout:
                if on_line:
                    on_line(line)
                if ready in line:
                    started = True
                    signal.set()
            signal.set()

        reader = threading.Thread(target=drain, daemon=True)
        reader.start()
        try:
            if not signal.wait(45) or not started:
                raise RuntimeError(f"{Path(argv[0]).name} startup failed")
            yield proc.pid
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=20)
            except subprocess.TimeoutExpired:
                proc.kill()
            reader.join(timeout=5)


def postgres_bin(root):
    """Make a relocated PostgreSQL tree usable by the unprivileged test server."""
    source = Path(os.environ["PG_BIN"]).resolve()
    if os.getuid():
        return source
    target = root / "postgres"
    if (source.parent / "share/postgres.bki").is_file() and (source / "pg_config").is_file():
        # Debian resolves its data files relative to lib/postgresql/<major>/bin.
        data = Path(subprocess.check_output([source / "pg_config", "--sharedir"], text=True).strip())
        if data.parent.name == "postgresql":
            target = root / "lib/postgresql" / data.name
            share = root / "share/postgresql"
            share.mkdir(parents=True)
            (share / data.name).symlink_to(target / "share")
    shutil.copytree(source.parent, target, symlinks=True)
    for path in root.rglob("*"):
        if not path.is_symlink():
            path.chmod(path.stat().st_mode | (0o055 if path.stat().st_mode & 0o100 else 0o044))
    return target / "bin"


@contextmanager
def postgres_data():
    with tempfile.TemporaryDirectory(dir="/var/tmp") as tmp:
        root = Path(tmp)
        bindir = postgres_bin(root)
        uid = {}
        if not os.getuid():
            shutil.chown(root, "nobody")
            uid = dict(user="nobody", group="nogroup", extra_groups=[])
        env = dict(LD_LIBRARY_PATH=str(bindir.parent / "lib"), LANG="C")
        subprocess.run([bindir / "initdb", "-D", "db", "-U", "postgres", "-E", "UTF8",
                        "--no-locale", "--auth=trust"], cwd=root, env=env, **uid,
                       check=True, stdout=subprocess.DEVNULL)
        yield root, bindir, env, uid


def cold_copy(root, name, uid):
    # The source must be stopped. The server runs as the owner of its copy.
    copy = shutil.copytree(root / "db", root / name, symlinks=True)
    if uid:
        for item in [copy, *copy.rglob("*")]:
            shutil.chown(item, "nobody", "nogroup")
    return copy


@contextmanager
def postgres(*, restore=None):
    with postgres_data() as (root, bindir, env, uid):
        db_port = port()
        with service([bindir / "postgres", "-D", "db", "-p", str(db_port), "-k", root,
                      "-h", HOST, "-c", "max_connections=120", "-c", "shared_buffers=64MB"],
                     root, b"ready to accept connections", env=env, **uid):
            yield db_port
        if restore is not None:
            cold_copy(root, "restored", uid)
            restored = port()
            with service([bindir / "postgres", "-D", "restored", "-p", str(restored),
                          "-k", root, "-h", HOST], root, b"ready to accept connections", env=env, **uid):
                restore(restored)


@contextmanager
def redis_server(*, directory=None, crash=False):
    with ExitStack() as stack:
        tmp = directory or stack.enter_context(tempfile.TemporaryDirectory())
        config = []
        if directory:
            # A restart drill keeps its own disposable RDB and server
            # configuration. Reuse them with a fresh loopback port.
            path = Path(tmp, "redis.conf")
            path.touch(exist_ok=True)
            config.append(str(path))
        cache = port()
        with service([os.environ["REDIS_BIN"], *config, "--bind", HOST, "--port", str(cache),
                      "--save", ""], tmp, b"Ready to accept connections") as pid:
            yield cache
            if crash:
                os.kill(pid, SIGKILL)


@contextmanager
def replicas(db_port):
    with tempfile.TemporaryDirectory() as tmp, redis_server() as redis_port, ExitStack() as stack:
        # Fixed synthetic tariff gives USD 0.00011600 per accepted sample.
        price = Path(tmp, "price.json")
        price.write_text('{"gpt-4o-mini":{"input_cost_per_token":0.000001,"output_cost_per_token":0.000002}}')
        env = dict(AUTO_SETUP="true", TZ="UTC", DATABASE_HOST=HOST, DATABASE_PORT=str(db_port),
                   DATABASE_USER="postgres", DATABASE_PASSWORD=secrets.token_urlsafe(), DATABASE_DBNAME="postgres", REDIS_HOST=HOST,
                   REDIS_PORT=str(redis_port), SERVER_HOST=HOST, DATA_DIR=tmp,
                   ADMIN_PASSWORD=secrets.token_urlsafe(), JWT_SECRET=secrets.token_urlsafe(),
                   PRICING_FALLBACK_FILE=str(price), PRICING_REMOTE_URL=f"http://{HOST}:{port()}/prices",
                   PRICING_HASH_URL=f"http://{HOST}:{port()}/hash",
                   DATABASE_MAX_OPEN_CONNS="40", DATABASE_MAX_IDLE_CONNS="10", REDIS_POOL_SIZE="64", REDIS_MIN_IDLE_CONNS="4", GOMAXPROCS="2",
                   API_KEY_AUTH_CACHE_LOOKUP_CONCURRENCY="1024")
        endpoints = []
        for _ in range(2):
            env["SERVER_PORT"] = str(port())
            pid = stack.enter_context(service([os.environ["LEGACY_BIN"]], tmp, b"Server started on", env=env))
            endpoints.append((int(env["SERVER_PORT"]), pid))
        yield endpoints, redis_port
