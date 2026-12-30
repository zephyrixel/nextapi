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

        run("plan","--at","00:00","--zone","Invalid","--keep","2",ok=False)
        run("plan","--at","00:00","--zone","UTC","--keep","2")
        run("due")
        run("due")
        saved = json.loads(run("list"))["id"]
        run("delete",saved,ok=False)
        run("archive",saved)
        run("export",saved,work/"export")
        bad = run("create")
        with (root/bad/"database.dump").open("ab") as archive:
            archive.write(b"corrupt")
        run("verify",bad,ok=False)
        db.execute("UPDATE wallets SET booked=booked+1")
        run("create",ok=False)
        assert json.loads(run("status"))["phase"]=="failed" and len(run("list").splitlines())==2
        run("verify",saved)
        assert db.execute("SELECT count(*) FROM wallet_reconciliation WHERE booked<>expected_booked").fetchone()[0]>0
        print("scheduled backup, checksum, isolated recovery, and failed publication passed")


if __name__=="__main__":
    exercise()
