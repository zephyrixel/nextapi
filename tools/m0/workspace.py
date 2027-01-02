"""Verify Cargo's declared edges (including inactive ones) against the §2.1 table."""
import json
import re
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
            if name in {"nextapi", "storage"} and target == "utoipa":
                raise ValueError(f"{name}: OpenAPI belongs in api")
            if name == "nextapi" and dep["kind"] != "dev" and target in {"sqlx", "redis", "reqwest"}:
                raise ValueError(f"{name}: bind an adapter instead of {target}")
            if target in members:
                graph[name].add(target)
            elif name == "application" and target == "semver":
                # Release metadata uses SemVer ordering, with no process or filesystem access.
                continue
            elif name == "access" and target == "ipnet":
                # Pure address parsing for API key restrictions. No network I/O.
                continue
            elif name in DOMAIN and target not in PURE:
                raise ValueError(f"{name}: external {target} needs domain review")
    for start, blocked in [("providers", {"commerce", "ledger", "payments"}),
                           ("payments", {"inference", "wire", "providers", "pool", "gateway"}),
                           ("api", {"storage", "providers", "payments", "outbound", "runtime", "nextapi"}),
                           ("runtime", {"api", "nextapi"})]:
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


def check_sources():
    # Composition may merge already bound routers and start the server.
    forbidden = {
        "nextapi": r"\baxum\s*::\s*(?!(?:serve|Router)\b)|\butoipa\b|\bOpenApi\b"
                   r"|\.\s*(?:route|route_service|nest|nest_service|fallback|route_layer)\s*\("
                   r"|\benv::args(?:_os)?\s*\(|\b(?:stdin|stdout)\s*\(|\bprintln!",
        "storage": r"\b(?:utoipa|ToSchema)\b",
        "runtime": r"\bstorage\s*::\s*(?:\{[^;]*?\b)?pg\b|\b(?:PgPools|DriverConfig|Integrations)\b",
    }
    for name, pattern in forbidden.items():
        for path in (ROOT / "crates" / name / "src").rglob("*.rs"):
            if "tests" in path.parts or path.name == "tests.rs":
                continue
            source = re.sub(r"(?ms)^#\[cfg\(test\)\]\s*mod tests\s*\{.*?^}", "", path.read_text())
            source = re.sub(r"(?m)^\s*//.*", "", source)
            if match := re.search(pattern, source):
                raise ValueError(f"{path.relative_to(ROOT)}: unexpected {match.group()!r}")


def metadata():
    return json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1",
                                               "--all-features", "--locked"], cwd=ROOT))


if __name__ == "__main__":
    data = metadata()
    packages = {p["name"]: p["dependencies"] for p in data["packages"] if p["id"] in data["workspace_members"]}
    graph = check(packages)
    check_sources()
    prohibited = [
        ("providers", "payments", "dev"), ("payments", "wire", "build"),
        ("inference", "reqwest", None), ("gateway", "nextapi", None),
        ("wire", "sqlx", "dev"), ("pool", "ledger", "build"),
        ("storage", "utoipa", None), ("nextapi", "utoipa", None),
        ("nextapi", "sqlx", None), ("api", "runtime", "dev"),
        ("runtime", "api", "build"),
    ]
    for src, dest, kind in prohibited:
        bad = dict(packages)
        bad[src] = [*bad[src], {"name": dest, "kind": kind, "optional": True, "rename": "alias"}]
        try:
            check(bad)
        except ValueError:
            continue
        raise AssertionError((src, dest, kind))
    print(f"{len(graph)} crates · {sum(map(len, graph.values()))} direct edges · {len(prohibited)} prohibited samples rejected")
