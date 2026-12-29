"""Group old runs without pooling samples or subtracting aggregate percentiles."""
from collections import defaultdict
from itertools import product
import json
import sys
from pathlib import Path
from statistics import median

from matrix import BASE

config = json.loads(Path(__file__).with_name("budget.json").read_text())
records = defaultdict(list)
source = Path(sys.argv[1]) if sys.argv[1:] else BASE / "legacy.jsonl"
for line in source.read_text().splitlines():
    row = json.loads(line)
    assert row["delivered"] + sum(row["errors"].values()) == row["samples"]
    assert row["delivered"] == row["reconciled"] == sum(row["distribution"].values()) > 0
    assert set(row["errors"]) <= {"503_auth", "503", "503_pool", "429", "timeout"}
    assert len(row["distribution"]) == (1 if row["group"][0] == "hot" else 2)
    records[tuple(row["group"])].append(row)
expected = set(product(["even", "hot"], ["chat", "sse"], config["concurrency"]))
assert records.keys() == expected
table = [
    "# v0.2.33 本机短测",
    "",
    "[原始逐轮数据](legacy.jsonl) · [实验条件与限制](README.md)",
    "",
    "每格为三轮同一指标的中位数，延迟单位为毫秒。SSE 主指标为首个可见文字，Chat 为成品。拒绝与超时分母均为发起数。最后一列为冻结预算推导的同条件上界，仅供复测。",
    "",
    "| 池 | 传输 | 并发 | 每轮样本 | 有效次/秒 | 拒绝 % | 超时 % | 附加 p50 | p95 | p99 | 首事件附加 p95 | p95 上界 |",
    "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|",
]
for (pool, mode, size), rows in sorted(records.items()):
    assert sorted(r["round"] for r in rows) == list(range(1, config["rounds"] + 1))
    count, = {r["samples"] for r in rows}
    p50, p95, p99 = map(median, zip(*(r["extra_visible"] for r in rows)))
    limit = config["absolute_limit_ms"] if p95 <= config["near_zero_ms"] else p95 * config["relative_limit"]
    rps = median(r["effective_rps"] for r in rows)
    timeout = median(r["errors"].get("timeout", 0) for r in rows) * 100/count
    rejected = median(count-r["delivered"]-r["errors"].get("timeout", 0) for r in rows)*100/count
    event = median(r["extra_event"][1] for r in rows)
    table.append(f"| {pool} | {mode} | {size} | {count} | {rps:.2f} | {rejected:.2f} | {timeout:.2f} | "
                 f"{p50:.3f} | {p95:.3f} | {p99:.3f} | {event:.3f} | {limit:.3f} |")
print("\n".join(table))
