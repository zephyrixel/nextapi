"""Cargo incremental experiment in a private copy. Never touch the developer's sources or cache."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from time import perf_counter

from workspace import ROOT

edits = [
    ("providers", "src/transport.rs", "reqwest::Client::builder()", "reqwest::Client::builder().tcp_nodelay(true)"),
    ("commerce", "src/offer.rs", "pub struct Tender {", "pub struct Tender { pub rounding: u8,"),
    ("core-types", "src/money.rs", "pub const SCALE:", "pub const DECIMALS: u8 = 8; pub const SCALE:"),
    ("storage", "migrations/0001_value_types.sql", "VALUE > 0", "VALUE >= 1"),
]


def measure(root, name, args):
    cmd = ["cargo", *args, "--locked", "--offline", "--message-format=json"]
    start = perf_counter()
    proc = subprocess.run(cmd, cwd=root, capture_output=True, text=True, check=True)
    elapsed = perf_counter() - start
    units = [json.loads(line) for line in proc.stdout.splitlines() if line.startswith("{")]
    artifacts = [unit for unit in units if unit["reason"] == "compiler-artifact"]
    stale = [unit for unit in artifacts if not unit["fresh"]]
    changed = sorted({unit["target"]["name"] for unit in stale if unit["package_id"].startswith("path+")})
    return dict(scenario=name, cargo=" ".join(args), seconds=round(elapsed, 3),
                fresh=len(artifacts)-len(stale), rebuilt=len(stale), workspace=changed)


def experiment(root):
    for file in ["Cargo.toml", "Cargo.lock"]:
        shutil.copy(ROOT / file, root)
    shutil.copytree(ROOT / "crates", root / "crates")
    for crate, path, old, new in [("cold", None, None, None), *edits]:
        if path:
            source = root / "crates" / crate / path
            code = source.read_text()
            assert code.count(old) == 1
            source.write_text(code.replace(old, new))
        package = "providers" if crate == "cold" else crate
        for args in (["check", "-p", package], ["check", "--workspace"], ["test", "--workspace"],
                     ["build", "-p", "nextapi", "--timings"]):
            yield measure(root, crate, args)
        shutil.copy(root / "target/cargo-timings/cargo-timing.html", root.parent / f"{crate}.html")


if __name__ == "__main__":
    out = ROOT / "target/m0/timing"
    out.mkdir(parents=True, exist_ok=True)
    os.environ.update(CARGO_BUILD_JOBS="3", CARGO_INCREMENTAL="1")
    os.environ.pop("CARGO_TARGET_DIR", None)
    with tempfile.TemporaryDirectory(dir=out) as tmp, (out / "build.jsonl").open("w") as file:
        for record in experiment(Path(tmp)):
            print(json.dumps(record, separators=(",", ":")), file=file, flush=True)
