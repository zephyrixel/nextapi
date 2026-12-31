"""Exercise the deployment CLI with a disposable source and a private restore."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from integrations import Providers, instance
from lab import HOST, ROOT


def exercise():
    with instance(Providers()) as (_, _, db, _), tempfile.TemporaryDirectory(dir="/var/tmp") as tmp:
        work = Path(tmp)
        options = {}
        pg = Path(os.environ["PG_BIN"]).resolve()
        if not os.getuid():
            pg = shutil.copytree(pg.parent, work/"server", symlinks=True)/"bin"
            for tool in ("pg_dump","pg_restore","psql"):
                if not (pg/tool).exists():
                    shutil.copy(shutil.which(tool),pg/tool)
            for path in (pg.parent, *pg.parent.rglob("*")):
                if not path.is_symlink():
                    path.chmod(path.stat().st_mode | (0o055 if path.stat().st_mode & 0o100 else 0o044))
            options = dict(user="nobody",group="nogroup",extra_groups=[])
            shutil.chown(work,"nobody")
        cli = Path(shutil.copy(ROOT/"tools/backup.py",work))
        cli.chmod(0o644)
        env = dict(PATH=str(pg)+":"+os.environ["PATH"], LD_LIBRARY_PATH=str(pg.parent/"lib"),
                   PGHOST=HOST, PGPORT=str(db.info.port), PGUSER="postgres", PGDATABASE="postgres")
        root = work/"copies"

        def run(*args,ok=True):
            result = subprocess.run(["python3",cli,"--directory",root,*args],env=env,cwd=work,
                                    stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,**options)
            assert (result.returncode==0)==ok, args[0]
            return result.stdout.decode().strip()

        assert json.loads(run("health")) == dict(healthy=True, schema=db.execute(
            "SELECT max(version) FROM _sqlx_migrations").fetchone()[0])
        # Switch actual libpq service profiles without changing the archive directory.
        db.execute("CREATE DATABASE secondary")
        configs = work/"services"
        configs.write_text("[primary]\ndbname=postgres\n[alternate]\ndbname=secondary\n")
        configs.chmod(0o644)
        env.update(PGSERVICEFILE=str(configs), PGSERVICE="alternate")
        del env["PGDATABASE"]
        run("health", ok=False)
        env["PGSERVICE"] = "primary"
        assert json.loads(run("health"))["healthy"]
        del env["PGSERVICE"]
        env["PGDATABASE"] = "postgres"
        root.chmod(0o755)
        run("health", ok=False)
        root.chmod(0o700)
        run("plan","--at","00:00","--zone","Invalid","--keep","2",ok=False)
        run("plan","--at","00:00","--zone","UTC","--keep","2")
        run("due")
        run("due")
        saved = json.loads(run("list"))["id"]
        run("delete",saved,ok=False)
        run("archive",saved)
        run("export",saved,work/"export")
        removable=run("create")
        run("delete",removable)
        assert not (root/removable).exists()
        # Age two real, validated archives across distinct schedule slots.
        for slot in ("2024-01-01","2024-01-02"):
            item=run("create")
            manifest=root/item/"manifest.json"
            meta=json.loads(manifest.read_text())
            meta["slot"]=slot
            manifest.write_text(json.dumps(meta))
        run("plan","--at","00:00","--zone","UTC","--keep","1")
        # Simulate the next local calendar day by moving only the archived slot.
        manifest=root/saved/"manifest.json"
        meta=json.loads(manifest.read_text())
        meta["slot"]="2023-12-31"
        manifest.write_text(json.dumps(meta))
        run("due")
        assert len(run("list").splitlines())==2 and (root/saved).is_dir()
        bad = run("create")
        with (root/bad/"database.dump").open("ab") as archive:
            archive.write(b"corrupt")
        run("verify",bad,ok=False)
        db.execute("UPDATE wallets SET booked=booked+1")
        run("create",ok=False)
        assert json.loads(run("status"))["phase"]=="failed" and len(run("list").splitlines())==3
        run("verify",saved)
        assert db.execute("SELECT count(*) FROM wallet_reconciliation WHERE booked<>expected_booked").fetchone()[0]>0
        print("scheduled backup, checksum, isolated recovery, and failed publication passed")


if __name__=="__main__":
    exercise()
