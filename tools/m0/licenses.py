"""Build a version-specific license inventory. Only refresh missing platform metadata on request."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
from urllib.request import urlopen

from workspace import ROOT, metadata

WEB = ROOT / "web"
REPORT = ROOT / "docs/05-implementation/m0/licenses.tsv"


def npm(item):
    key, (spec, *_) = item
    name, version = spec.rsplit("@", 1)
    package = WEB / "node_modules"
    for part in key.removesuffix(name).strip("/").split("/"):
        if part:
            package /= part
            if not part.startswith("@"):
                package /= "node_modules"
    for path in (package, WEB / "node_modules"):
        file = path / name / "package.json"
        if file.exists():
            info = json.loads(file.read_text())
            if info["version"] == version:
                return ("bun", name, version, info.get("license"))
    if args.refresh and ("bun", name, version) not in stored:
        with urlopen(f"https://registry.npmjs.org/{name}/{version}", timeout=15) as response:
            info = json.load(response)
        assert info["name"] == name and info["version"] == version
        return ("bun", name, version, info.get("license"))
    return ("bun", name, version, stored["bun", name, version])


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--refresh", action="store_true")
    args = parser.parse_args()
    stored = {}
    if REPORT.exists():
        for line in REPORT.read_text().splitlines()[1:]:
            kind, name, version, license_id = line.split("\t")
            stored[kind, name, version] = license_id
    records = {("cargo", p["name"], p["version"], p["license"])
               for p in metadata()["packages"] if p["source"]}
    lock = json.loads(subprocess.check_output(["bun", "-e",
        'console.log(JSON.stringify(Bun.JSONC.parse(await Bun.file("bun.lock").text()).packages))'], cwd=WEB))
    with ThreadPoolExecutor(max_workers=6) as workers:
        records.update(workers.map(npm, lock.items()))
    text = "ecosystem\tpackage\tversion\tlicense\n"
    for record in sorted(records):
        assert record[-1], record
        text += "\t".join(record) + "\n"
    if args.refresh:
        REPORT.write_text(text)
    elif text != REPORT.read_text():
        raise SystemExit("license inventory changed")
    print(len(records), "dependency releases")
