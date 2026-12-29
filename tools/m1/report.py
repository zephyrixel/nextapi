"""Compare paired waves per group, without pooling percentiles."""
import argparse
from collections import defaultdict
from itertools import product
import json
from pathlib import Path
from statistics import median

root = Path(__file__).resolve().parents[2]
config = json.loads((root/"tools/m0/budget.json").read_text())
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("directory", type=Path, nargs="?", default=root/"target/m1")
parser.add_argument("variant", nargs="?", default="nextapi")
parser.add_argument("--serial", action="store_true")
options = parser.parse_args()
directory = options.directory


if (directory/"unverified.jsonl").exists():
    raise SystemExit("reconciliation incomplete")


def load(name):
    groups = defaultdict(list)
    for line in (directory/f"{name}.jsonl").read_text().splitlines():
        row = json.loads(line)
        assert row["delivered"] == row["reconciled"] == sum(row["distribution"].values())
        assert row["samples"] == row["delivered"] + sum(row["errors"].values())
        assert row["samples"] == (128 if row["group"][2]==1 else row["group"][2])
        assert row["effective_rps"] == round(row["reconciled"]/row["seconds"],2)
        groups[tuple(row["group"])].append(row)
    return groups


def metrics(rows):
    assert len(rows) == config["rounds"]
    assert {r["round"] for r in rows} == set(range(1, config["rounds"]+1))
    def mid(f):
        return median(f(r) for r in rows)
    return (mid(lambda r: r["reconciled"]/r["seconds"]), mid(lambda r: r["extra_visible"][1]),
            mid(lambda r: r["errors"].get("timeout",0)/r["samples"]),
            mid(lambda r: (r["samples"]-r["delivered"]-r["errors"].get("timeout",0))/r["samples"]))


old, new = load("legacy"), load(options.variant)
print("| 池 | 传输 | 并发 | 旧有效次/s | 新有效次/s | 旧附加 p95 | 新附加 p95 | 上限 ms | 短测 |")
print("|---|---|---:|---:|---:|---:|---:|---:|---|")
concurrency = [1] if options.serial else config["concurrency"]
groups = list(product(("even","hot"),("chat","sse"),concurrency))
assert set(old) == set(new) == set(groups)
for group in groups:
    assert [r["samples"] for r in old[group]] == [r["samples"] for r in new[group]]
    r0, p0, t0, e0 = metrics(old[group])
    r1, p1, t1, e1 = metrics(new[group])
    limit = config["absolute_limit_ms"] if p0 <= config["near_zero_ms"] else p0*config["relative_limit"]
    verdict = "通过" if r1>=r0 and p1<=limit and t1<=t0 and e1<=e0 else "未过"
    print(f"| {group[0]} | {group[1]} | {group[2]} | {r0:.2f} | {r1:.2f} | {p0:.3f} | {p1:.3f} | {limit:.3f} | {verdict} |")
