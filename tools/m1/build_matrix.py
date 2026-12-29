"""Run the M0 cold and incremental edit matrix against the current checkout."""
import json
import os
from pathlib import Path
import tempfile

from lab import ROOT
from timing import experiment

out = ROOT / "target/m1/timing"
out.mkdir(parents=True, exist_ok=True)
os.environ.update(CARGO_BUILD_JOBS="3", CARGO_INCREMENTAL="1")
os.environ.pop("CARGO_TARGET_DIR", None)
with tempfile.TemporaryDirectory(dir=out) as tmp, (out / "build.jsonl").open("w") as file:
    for record in experiment(Path(tmp)):
        print(json.dumps(record, separators=(",", ":")), file=file, flush=True)
