"""Compare two capacity strategies in isolated copies with the same gateway.
Only the saturated-account lock differs. Never install lab SQL into a live DB.
"""
import asyncio
import resource
from pathlib import Path
import shutil
import subprocess
import tempfile

from bench import run
from lab import ROOT

OUT = ROOT / "target/m1"
SERVER = Path("crates/nextapi")
SLOTS = Path("crates/storage/src/pg/slots.rs")


def copy_workspace(source, destination):
    for file in ("Cargo.toml", "Cargo.lock"):
        shutil.copy(source/file, destination/file)
    shutil.copytree(source/"crates", destination/"crates")


def build(name, modify=None, *, source=ROOT):
    # Do not replace the workspace binary, even on interruption.
    with tempfile.TemporaryDirectory(dir=OUT) as tmp:
        directory = Path(tmp)
        copy_workspace(source, directory)
        if modify:
            modify(directory)
        with (directory/SERVER/"Cargo.toml").open("a") as manifest:
            print(f'\n[[bin]]\nname = "lab-{name}"\npath = "src/main.rs"',file=manifest)
        subprocess.run(["cargo", "build", "--locked", "--offline", "--release", "-p", "nextapi",
                        "--features", "fixtures",
                        "--bin", f"lab-{name}", "--target-dir", str(ROOT/"target")], cwd=directory, check=True)
        shutil.copy(ROOT/f"target/release/lab-{name}", OUT/name)


def lab_variant(directory):
    slots = directory/SLOTS
    source = slots.read_text()
    start = source.index("    let sql = if renew")
    end = source.index("    let rows =", start)
    # In this matrix every request has an independent user slot. Keep the
    # user lock and replace just the account lock with physical claims.
    source = source[:start]+'''    if !renew {
        sqlx::query("SELECT 1 FROM capacity WHERE kind='user' AND resource_id=$1 FOR NO KEY UPDATE")
            .bind(user).fetch_one(&mut **tx).await?;
    }
    let sql="SELECT 1 FROM capacity WHERE (kind='user' AND resource_id=$1)
        OR (kind='account' AND resource_id IN (SELECT capacity_owner(v) FROM unnest($2::bigint[]) v))
        ORDER BY kind,resource_id FOR SHARE";
'''+source[end:]
    assert source.count("c.ceiling>count(s.holder) free") == 1
    assert source.count("ON (s.kind,s.resource_id)=") == 1
    source=source.replace("c.ceiling>count(s.holder) free", "(c.kind='account' OR c.ceiling>count(s.holder)) free")
    source=source.replace("ON (s.kind,s.resource_id)=", "ON c.kind='user' AND (s.kind,s.resource_id)=")
    slots.write_text(source)


if __name__ == "__main__":
    _, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    resource.setrlimit(resource.RLIMIT_NOFILE, (min(65536,hard),hard))
    OUT.mkdir(exist_ok=True,parents=True)
    results = Path(tempfile.mkdtemp(prefix="paired-", dir=OUT))
    print("Results", results.relative_to(ROOT), flush=True)
    with tempfile.TemporaryDirectory(dir=OUT) as tmp:
        snapshot = Path(tmp)
        copy_workspace(ROOT, snapshot)
        build("ordered",source=snapshot)
        build("physical", lab_variant, source=snapshot)
    asyncio.run(run(results, {name: OUT/name for name in ("ordered", "physical")}))
