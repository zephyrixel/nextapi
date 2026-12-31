"""PostgreSQL backup and isolated recovery drill. Run as an unprivileged OS user.
Use libpq's environment or service file for the source only. No database URI
or restore destination is accepted on the command line.
"""
import argparse
from contextlib import contextmanager
from datetime import datetime, time, timezone
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError


NAME = re.compile(r"[0-9]{8}T[0-9]{12}Z")
CHECK = """
SELECT (SELECT count(*)=1 FROM installation)
   AND EXISTS (SELECT FROM _sqlx_migrations WHERE success)
   AND NOT EXISTS (SELECT FROM _sqlx_migrations WHERE NOT success)
   AND NOT EXISTS (SELECT FROM wallet_reconciliation
                   WHERE (booked,held) IS DISTINCT FROM (expected_booked,expected_held))
   AND NOT EXISTS (SELECT FROM quota_reconciliation r JOIN quota_windows w USING(id)
                   WHERE (w.used,w.held) IS DISTINCT FROM (r.expected_used,r.expected_held))
   AND NOT EXISTS (SELECT FROM image_jobs j LEFT JOIN calls c ON c.id=j.call_id
                   WHERE j.state='completed' AND (j.output IS NULL OR c.state IS DISTINCT FROM 'settled'));
"""


def now():
    return datetime.now(timezone.utc)


def sync_dir(path):
    fd = os.open(path, os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def write(path, data):
    tmp = path.with_suffix(".new")
    with tmp.open("w") as stream:
        json.dump(data, stream, sort_keys=True)
        stream.flush()
        os.fsync(stream.fileno())
    tmp.replace(path)
    sync_dir(path.parent)


def run(*args, env=None):
    return subprocess.run(args, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL, check=True, timeout=3600).stdout


@contextmanager
def isolated():
    # Explicit private socket, no TCP, no inherited source credentials or service.
    with tempfile.TemporaryDirectory(prefix="nextapi-", dir="/tmp") as root:
        env = {k: os.environ[k] for k in ("PATH", "LD_LIBRARY_PATH") if k in os.environ}
        env.update(PGHOST=root, PGPORT="5432", PGDATABASE="postgres", PGUSER="postgres",
                   LANG="C", HOME=root, PGPASSFILE="/dev/null")
        data = Path(root, "data")
        run("initdb", "-D", data, "--no-locale", "-E", "UTF8", "-U", "postgres",
            "--auth-local=trust", "--auth-host=reject", env=env)
        try:
            run("pg_ctl", "-D", data, "-w", "-l", Path(root, "server.log"),
                "-o", f"-c listen_addresses='' -k {root}", "start", env=env)
            yield env
        finally:
            if (data / "postmaster.pid").exists():
                run("pg_ctl", "-D", data, "-w", "-m", "fast", "stop", env=env)


def checksum(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def manifest(directory):
    meta = json.loads((directory / "manifest.json").read_text())
    dump = directory / "database.dump"
    if dump.is_symlink() or not dump.is_file() or dump.stat().st_size != meta["bytes"] or checksum(dump) != meta["sha256"]:
        raise ValueError("integrity check failed")
    return meta


def restore(directory):
    meta = manifest(directory)
    with isolated() as env:
        run("pg_restore", "--exit-on-error", "--no-owner", "--no-acl", "--no-tablespaces",
            "--single-transaction", "--dbname=postgres", directory / "database.dump", env=env)
        if run("psql", "-XAtq", "-v", "ON_ERROR_STOP=1", "-c", CHECK, env=env).strip() != b"t":
            raise ValueError("reconciliation failed")
    meta["verified_at"] = now().isoformat()
    write(directory / "manifest.json", meta)


def copies(root):
    return sorted(p for p in root.iterdir() if NAME.fullmatch(p.name) and not p.is_symlink() and p.is_dir())


def remove(path):
    trash = path.with_name("." + path.name + ".removed")
    path.rename(trash)
    sync_dir(path.parent)
    shutil.rmtree(trash)


def create(root, slot=None):
    name = now().strftime("%Y%m%dT%H%M%S%fZ")
    status = root / "status.json"
    try:
        write(status, dict(id=name, phase="dumping"))
        with tempfile.TemporaryDirectory(dir=root, prefix=".pending-") as tmp:
            staging = Path(tmp)
            # Never replay a pending request or restore a live heartbeat on another host.
            dump = staging / "database.dump"
            run("pg_dump", "--no-password", "--format=custom", "--no-owner", "--no-acl",
                "--no-tablespaces", "--exclude-table-data=public.backup_agent", "--file", dump)
            write(staging / "manifest.json", dict(id=name, bytes=dump.stat().st_size, sha256=checksum(dump),
                                                   archived=False, slot=slot))
            write(status, dict(id=name, phase="restoring"))
            restore(staging)
            staging.rename(root / name)
            sync_dir(root)
    except (OSError, ValueError, subprocess.SubprocessError):
        write(status, dict(id=name, phase="failed"))
        raise
    write(status, dict(id=name, phase="verified"))
    print(name)


def due(root):
    plan = json.loads((root / "plan.json").read_text())
    local = now().astimezone(ZoneInfo(plan["zone"]))
    slot = local.date().isoformat()
    items = copies(root)
    if local.time() < time.fromisoformat(plan["at"]):
        return
    if any(json.loads((p / "manifest.json").read_text())["slot"] == slot for p in items):
        return
    create(root, slot)
    scheduled = [p for p in copies(root) if (meta := json.loads((p / "manifest.json").read_text()))["slot"]
                 and not meta["archived"]]
    for old in scheduled[:-plan["keep"]]:
        remove(old)


def source(sql):
    return run("psql", "-XAtqw", "-v", "ON_ERROR_STOP=1", "-c", sql,
               env=dict(os.environ, PGCONNECT_TIMEOUT="5")).strip()


def health():
    for tool in ("pg_dump", "pg_restore", "initdb", "pg_ctl"):
        run(tool, "--version")
    return int(source("SELECT max(version) FROM _sqlx_migrations WHERE EXISTS (SELECT FROM installation) "
                      "HAVING bool_and(success)"))


def poll(root):
    health()
    # Claim in one short transaction. Never hold a database lock during a dump.
    # Expired or interrupted requests are terminal, including after a restore.
    claimed = source("""
        INSERT INTO backup_agent(checked_at) VALUES(now())
        ON CONFLICT(singleton) DO UPDATE SET checked_at=excluded.checked_at;
        UPDATE backup_agent SET phase='failed',finished_at=now()
        WHERE (phase='queued' AND requested_at<=now()-interval '5 minutes')
           OR (phase='running' AND requested_at<=now()-interval '6 hours');
        UPDATE backup_agent SET phase='running' WHERE phase='queued' RETURNING request_id
    """)
    if not claimed:
        return
    request = int(claimed)
    phase = "failed"
    try:
        create(root)
        phase = "verified"
    finally:
        source(f"UPDATE backup_agent SET phase='{phase}',finished_at=now(),checked_at=now() "
               f"WHERE request_id={request} AND phase='running'")


def operate(root, args):
    if args.action == "health":
        print(json.dumps(dict(healthy=True, schema=health())))
        return
    if args.action == "poll":
        return poll(root)
    if args.action == "create":
        return create(root)
    if args.action == "plan":
        ZoneInfo(args.zone)
        if not re.fullmatch(r"\d\d:\d\d", args.at) or not 1 <= args.keep <= 365:
            raise ValueError("invalid schedule")
        time.fromisoformat(args.at)
        return write(root / "plan.json", dict(at=args.at, zone=args.zone, keep=args.keep))
    if args.action == "due":
        return due(root)
    if args.action == "list":
        for p in copies(root):
            print((p / "manifest.json").read_text())
        return
    target = root / args.id
    if not NAME.fullmatch(args.id) or target not in copies(root):
        raise ValueError("unknown copy")
    if args.action == "verify":
        restore(target)
        print("isolated restore and reconciliation passed")
    elif args.action == "archive":
        write(target / "manifest.json", dict(manifest(target), archived=True))
    elif args.action == "export":
        meta = manifest(target)
        args.output.mkdir(mode=0o700)
        shutil.copyfile(target / "database.dump", args.output / "database.dump")
        write(args.output / "manifest.json", meta)
        manifest(args.output)
    elif args.action == "delete":
        if manifest(target)["archived"]:
            raise ValueError("archived copy")
        others = [p for p in copies(root) if p != target]
        if not others:
            raise ValueError("only copy")
        restore(others[-1])
        remove(target)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--directory", type=Path, required=True)
    commands = parser.add_subparsers(dest="action", required=True)
    for action in ("create", "due", "list", "status", "health", "poll"):
        commands.add_parser(action)
    for action in ("verify", "archive", "delete", "export"):
        sub = commands.add_parser(action)
        sub.add_argument("id")
        if action == "export":
            sub.add_argument("output", type=Path)
    plan = commands.add_parser("plan")
    plan.add_argument("--zone", required=True)
    plan.add_argument("--at", required=True)
    plan.add_argument("--keep", type=int, required=True)
    args = parser.parse_args()
    os.umask(0o077)
    root = args.directory.absolute()
    root.mkdir(mode=0o700, exist_ok=True)
    if root.is_symlink() or root.stat().st_uid != os.getuid() or root.stat().st_mode & 0o077 or os.getuid() == 0:
        raise ValueError("expected private directory and unprivileged user")
    if args.action == "status":
        print((root / "status.json").read_text())
        return
    with (root / ".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        operate(root, args)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, OSError, subprocess.SubprocessError, ZoneInfoNotFoundError) as error:
        sys.exit(f"Backup operation failed ({type(error).__name__}). Check source, tools, plan and integrity.")
