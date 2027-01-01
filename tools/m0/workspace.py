"""Verify Cargo's declared edges (including inactive ones) against the §2.1 table."""
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[2]
DOMAIN = {"core-types", "inference", "wire", "access", "ledger", "pool", "commerce", "gateway", "application"}
# Keep framework and vendor types out of the domain, including renamed imports.
PURE = {"bigdecimal", "num-rational", "num-traits", "chrono", "getset", "thiserror", "serde", "serde_json", "url"}


def policy():
    rows = (ROOT / "docs/04-technical-design.md").read_text().split("### 2.1 ")[1].split("~~~")[0]
    allowed = {}
    for line in rows.splitlines():
        if line.startswith("| ") and not line.startswith("| crate "):
            name, deps, _ = line.strip("|").strip().split(" | ", 2)
            allowed[name] = set() if deps == "无" else set(deps.split("、"))
    return allowed


def check(members):
    graph = {name: set() for name in members}
    for name, deps in members.items():
        for dep in deps:
            target = dep["name"]
            if target in members:
                graph[name].add(target)
            elif name in DOMAIN and target not in PURE:
                raise ValueError(f"{name}: external {target} needs domain review")
    for start, blocked in [("providers", {"commerce", "ledger", "payments"}),
                           ("payments", {"inference", "wire", "providers", "pool", "gateway"}),
                           ("api", {"storage", "providers", "payments", "outbound", "runtime", "nextapi"})]:
        if start not in graph:
            continue
        seen = set()
        todo = [start]
        while todo:
            node = todo.pop()
            if node in blocked:
                raise ValueError(f"{start} reaches {node}")
            seen.add(node)
            todo.extend(graph[node] - seen)
    allowed = policy()
    if len(allowed) != 16 or graph.keys() != allowed.keys():
        raise ValueError(f"workspace members differ from policy: {graph.keys() ^ allowed.keys()}")
    prohibited = {name: deps - allowed[name] for name, deps in graph.items()
                  if deps - allowed[name]}
    if prohibited:
        raise ValueError(prohibited)
    return graph


def metadata():
    return json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1",
                                               "--all-features", "--locked"], cwd=ROOT))


if __name__ == "__main__":
    data = metadata()
    packages = {p["name"]: p["dependencies"] for p in data["packages"] if p["id"] in data["workspace_members"]}
    graph = check(packages)
    for src, dest, kind in [("providers", "payments", "dev"), ("payments", "wire", "build"),
                            ("inference", "reqwest", None), ("gateway", "nextapi", None),
                            ("wire", "sqlx", "dev"), ("pool", "ledger", "build")]:
        bad = dict(packages)
        bad[src] = [*bad[src], {"name": dest, "kind": kind, "optional": True, "rename": "alias"}]
        try:
            check(bad)
        except ValueError:
            continue
        raise AssertionError((src, dest, kind))
    print(f"{len(graph)} crates · {sum(map(len, graph.values()))} direct edges · 6 prohibited samples rejected")
