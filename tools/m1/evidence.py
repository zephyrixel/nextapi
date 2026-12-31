"""Build an auditable 304-row index. Never infer acceptance from a registration."""
import argparse
from collections import Counter
from pathlib import Path
import matrix

ROOT = matrix.ROOT
OUTPUT = matrix.DOCS/"m5"/"cases.md"
# A pointer identifies a related executable sample, not a whole legacy contract.
SAMPLES = {
    "adaptation": "N19 R15",
    "backup": "Z05",
    "boundaries": "Q24 R07 R13 R16",
    "integrations": "I09 I10 I11 F17 F20 F27 F36 N06 N07 J01 J02 O11 Z02",
    "inference": "F01 F02 F03 Z18",
    "submission": "Z02",
    "p1": "F21 N20 N21 Q24 R16 Z02",
    "p2": "Z11 Z17",
    "p2_recovery": "O19",
    "deployment": "Z17",
    "container_smoke": "Z17",
    "cluster": "B02",
    "browser": "I09 B10 B11 E05 E10 I04 W02 W05 N01 N03 Y02 Y06 Y11 Z01 Z05 Z16 R13",
    "migrate": "W09 W22 H04 H08 R01 R11 E03 E04 E15 E17 E23 Y17 Y22 Y23 Z21",
    "verify": "B03 I04 J14 W02 W05 R01 R18 R20 R23 E01 E14 E28",
    "quota_cut": "E17",
    "reservation": "E01 E03 E04",
    "segments": "E03 E04 E05 E10 E23 E27 E28",
    "sustained": "E01 E03 E04",
    "long_stream": "R21 R24 E04",
    "failover": "B03 R21 R24 E21 E28",
    "streams": "R20 R21 R22 R23 R24 E03 E04 E21 E28",
    "protocol": "N02 Q01 Q03 Q04 Q06 Q21 Q22 R21 H15",
    "media": "H02 H03 E11",
    "finance": "W09 W20 E01 E03 E04 E05 E06 E07 E10 E15 E20 E23 Y05 Y17",
    "operations": "J14 N03 Z01 Y01 Y16",
    "collections_lab": "Z01 W24 Y02 Y04 Y09 Y10 Y11 Y12 Y13 Y16 Y20",
}


def render(rows):
    pointers = {key: [] for key in rows}
    for name, codes in SAMPLES.items():
        path = f"tools/m1/{name}.py"
        assert (ROOT/path).exists()
        for code in codes.split():
            pointers[code].append(f"[{name}](../../../{path})")
    totals = Counter(r["decision"] for r in rows.values())
    linked = sum(map(bool, pointers.values()))
    lines = [
        "# 304 项逐项核验索引", "",
        f"共 {len(rows)} 项，保留 {totals['保留']}，简化 {totals['简化']}，删除 {totals['删除']}。"
        f"其中 {linked} 项附局部执行用例，另 {len(rows)-linked} 项列既定验收样本。"
        "原索引附脚本的有 68 项。证据与缺口见 [P1 的 84 项记录](p1.md)和 [P2 的 85 项记录](p2.md)。", "",
        "编号链接旧入口，工作包链接责任模块。使用方和正反例均来自合成样本。迁移脚本只验证所列字段的逐行交接。"
        "最后一列是可复验的部分行为。各项的存量使用方、完整语义及退役证据仍须逐项核实，均未签收。", "",
        "| 编号 | 旧功能 | 决策 | 工作包 | 合成使用方 | 正例 / 拒绝条件 | 预期影响 | 局部执行证据 |",
        "|---|---|---|---|---|---|---|---|",
    ]
    for code, item in rows.items():
        _, n = item["matrix"].split(":")
        _, case = item["evidence"].split(":")
        _, plan = item["plan"].split(":")
        title = item["legacy"].replace("|","\\|")
        refs = "、".join(pointers[code]) or "待补"
        lines.append(f"| [{code}](../../03-feature-matrix.md#L{n}) | {title} | {item['decision']} | "
                     f"[{item['stage']}](../coverage.md#L{plan}) | {item['role']} · {item['consumer']} | "
                     f"[{item['input']} / {item['reject']}](../m0/cases.txt#L{case}) | {item['effect']} | {refs} |")
    return "\n".join(lines)+"\n"


if __name__=="__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write",action="store_true")
    options=parser.parse_args()
    report = render(matrix.matrix())
    if options.write:
        OUTPUT.write_text(report)
    assert OUTPUT.read_text()==report, "run evidence.py --write after reviewing scope changes"
    print(report.splitlines()[2])
