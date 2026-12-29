"""Join existing design decisions with independently authored acceptance examples."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
DOCS = ROOT / "docs/05-implementation"
BASE = DOCS / "m0"
FILES = dict(zip("AKXUPCLGM", ("server/routes/" + name for name in
             "admin custom_admin_keys auth user payment common model_plaza gateway mcp".split())))
FILES.update(D="handler/page_handler", S="setup/handler")
VERSION = "v0.2.33"


def table(path):
    for n, line in enumerate(path.read_text().splitlines(), 1):
        if re.match(r"\| [A-Z]\d{1,2}", line):
            yield n, [s.strip() for s in line.strip("|").split("|")]


def cases():
    examples = {}
    for n, line in enumerate((BASE / "cases.txt").read_text().splitlines(), 1):
        if not line or line.startswith("#"):
            continue
        if line.startswith("@"):
            _, role, consumer, billing = line.split()
        else:
            code, positive, negative, effect = line.split()
            assert code not in examples, code
            examples[code] = dict(role=role, consumer=consumer, billing=billing,
                                  input=positive, reject=negative, effect=effect,
                                  evidence=f"m0/cases.txt:{n}")
    return examples


def matrix():
    coverage = {}
    for n, (ids, stage, owner, check) in table(DOCS / "coverage.md"):
        for span in ids.split("、"):
            ends = span.split("–")
            assert ends[0][0] == ends[-1][0]
            for i in range(int(ends[0][1:]), int(ends[-1][1:]) + 1):
                code = f"{span[0]}{i:02}"
                assert code not in coverage, code
                coverage[code] = dict(stage=stage, owner=re.sub(r"\[(.+?)\].*", r"\1", owner),
                                      acceptance=check, plan=f"coverage.md:{n}")
    examples = cases()
    items = {}
    for n, (code, old, decision, target, source) in table(DOCS.parent / "03-feature-matrix.md"):
        assert code not in items and old and target and source, code
        item = dict(id=code, version=VERSION, source=source, legacy=old, decision=decision,
                    target=target, usage="待查", matrix=f"03-feature-matrix.md:{n}",
                    **coverage.pop(code), **examples.pop(code))
        if decision == "简化":
            item["migration"] = f"核对存量消费者的{old}，按新限制迁移并复测。{item['acceptance']}"
        if decision == "删除":
            assert item["stage"] == "5B"
            item["migration"] = f"交付存量数据与未决责任，完成替代后撤权并复验。{item['acceptance']}"
        items[code] = item
    assert not coverage and not examples
    assert Counter(i["decision"] for i in items.values()) == {"保留": 191, "简化": 93, "删除": 20}
    return items


def catalog(source):
    with tempfile.TemporaryDirectory() as d:
        tmp = Path(d)
        subprocess.run(["go", "mod", "init", "baseline"], cwd=tmp, check=True, stderr=subprocess.DEVNULL)
        (tmp / "managementmcp").mkdir()
        (tmp / "managementmcp/catalog.go").write_bytes(source)
        shutil.copy(Path(__file__).with_name("catalog.go"), tmp)
        schemas = json.loads(subprocess.check_output(["go", "run", "."], cwd=tmp))
    # Preserve structural constraints, not upstream descriptions.
    def clean(node):
        if isinstance(node, dict):
            return {k: clean(v) for k, v in node.items() if k != "description" or isinstance(v, dict)}
        return node
    return {t["Name"]: dict(ref=f"T{i}", method=t["Method"], path=t["Path"],
                             input=clean(t["InputSchema"])) for i, t in enumerate(schemas, 1)}


def verify_legacy(repo, items, refresh, *, extracted=False):
    def read(path):
        if extracted:
            return (repo/path).read_bytes()
        return subprocess.check_output(["git", "-C", repo, "show", f"{VERSION}:{path}"])

    registered = {}
    for letter, file in FILES.items():
        lines = read(f"backend/internal/{file}.go").decode().splitlines()
        for n, line in enumerate(lines, 1):
            if re.match(r"\s*(?:\w+\.(?:GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS|Handle)|rootRoute)\(", line):
                if letter != "G" or n != 386:
                    registered[letter, n] = line.strip().split(",")[0] if "rootRoute(" not in line else ",".join(line.strip().split(",")[:2])
    assert len(registered) == 739, len(registered)
    router = read("frontend/src/router/index.ts").decode().split("createRouter({")[0]
    paths = re.findall(r"^\s*path:\s*['\x22]([^'\x22]+)", router, re.M)
    assert len(paths) == 66, len(paths)
    registered.update({("V", i): p for i, p in enumerate(paths, 1)})
    tools = catalog(read("backend/internal/managementmcp/catalog.go"))
    assert len(tools) == 37
    path = BASE / "mcp.jsonl"
    if refresh:
        path.write_text("".join(json.dumps(dict(name=k, **v), ensure_ascii=False, separators=(",", ":")) + "\n"
                                for k, v in tools.items()))
    assert tools == snapshot()
    registered.update({("T", n): name for n, name in enumerate(tools, 1)})
    covered = set()
    for item in items.values():
        entries = []
        for letter, a, b in re.findall(r"(?<![a-zA-Z])([AKXUPCLGMDSVT])(\d+)(?:-(\d+))?", item["source"]):
            for n in range(int(a), int(b or a) + 1):
                key = letter, n
                if key in registered:
                    covered.add(key)
                    entries.append(f"{letter}{n} {registered[key]}")
        item["entries"] = entries or [item["source"]]
    assert covered == registered.keys(), sorted(registered.keys() - covered)


def snapshot():
    records = [json.loads(line) for line in (BASE / "mcp.jsonl").read_text().splitlines()]
    visible = [row for _, row in table(BASE / "mcp.md")]
    assert len(records) == len(visible) == 37
    assert [r["ref"] for r in records] == [r[0] for r in visible]
    assert all(projection and error for _, projection, error in visible)
    return {r.pop("name"): r for r in records}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--legacy", type=Path)
    source.add_argument("--legacy-tree", type=Path, help="local extracted baseline tree without git metadata")
    parser.add_argument("--refresh", action="store_true")
    parser.add_argument("--export", type=Path)
    args = parser.parse_args()
    rows = matrix()
    legacy = args.legacy or args.legacy_tree
    if legacy:
        verify_legacy(legacy, rows, args.refresh, extracted=bool(args.legacy_tree))
    assert len(snapshot()) == 37
    if args.export:
        args.export.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows.values()))
    print("304 cases · 37 tools" + (" · 739 registrations · 66 pages" if legacy else ""))
