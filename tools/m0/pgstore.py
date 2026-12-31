"""Check the temporary PgStore inventory against Rust syntax, including macro bodies."""

import re
from collections import Counter, defaultdict
from pathlib import Path

from tree_sitter import Language, Parser
import tree_sitter_rust

ROOT = Path(__file__).resolve().parents[2]
PG = ROOT / "crates/storage/src/pg"
APP = ROOT / "crates/nextapi/src"
TESTS = APP.parent / "tests"
DOCS = ROOT / "docs/14-refactor"
PARSER = Parser(Language(tree_sitter_rust.language()))


def items(node, kind):
    if node.type == kind:
        yield node
    else:
        for child in node.named_children:
            yield from items(child, kind)


def tokens(node):
    # Macro arguments are token trees. Walk their leaves too, excluding comments and literals.
    if node.type.endswith(("_comment", "_literal")) or node.type == "function_item":
        return
    if node.child_count:
        for child in node.children:
            yield from tokens(child)
    else:
        yield node.text.decode()


def field(node, name):
    return node.child_by_field_name(name).text.decode()


def scan():
    files = {}
    methods = {}
    impls = 0
    for base, prefix in [(PG, "pg/"), (APP, ""), (TESTS, "tests/")]:
        for path in sorted(base.rglob("*.rs")):
            root = PARSER.parse(path.read_bytes()).root_node
            if root.has_error:
                raise ValueError(f"cannot parse {path}")
            module = prefix + str(path.relative_to(base).with_suffix(""))
            files[module] = root
            for impl in items(root, "impl_item"):
                if field(impl, "type") != "PgStore":
                    continue
                impls += 1
                for fn in items(impl, "function_item"):
                    name = field(fn, "name")
                    if name in methods:
                        raise ValueError(f"ambiguous method {name}")
                    public = fn.children[0].text == b"pub"
                    instance = any(items(fn, "self_parameter"))
                    methods[name] = (module, public, instance)

    callers = defaultdict(set)
    access, state = set(), Counter()
    for module, root in files.items():
        for fn in items(root, "function_item"):
            name = field(fn, "name")
            caller = f"{module}::{name}"
            body = fn.child_by_field_name("body")
            words = list(tokens(body))
            if module.startswith("http/"):
                params = list(tokens(fn.child_by_field_name("parameters")))
                count = sum(params[i:i + 4] == ["State", "<", "Services", ">"] for i in range(len(params)))
                if count:
                    state[caller] += count
                for i, word in enumerate(words):
                    if word == "store" and i >= 2 and words[i - 1] == ".":
                        # Two request DTOs also have a boolean field with this name.
                        if (caller, words[i - 2]) not in {
                            ("http/inference/objects::interact", "i"),
                            ("http/inference/search::input", "self"),
                        }:
                            access.add(caller)
            for i, word in enumerate(words):
                if word not in methods or i < 2 or words[i + 1:i + 2] != ["("]:
                    continue
                receiver = words[i - 2:i]
                if receiver in (["store", "."], ["PgStore", "::"]) or (
                    receiver in (["self", "."], ["Self", "::"])
                    and name in methods and methods[name][0] == module
                ):
                    callers[word].add(caller)
    return methods, callers, access, state, impls


def check_methods(methods, callers, table):
    rules = (DOCS / "rules.md").read_text()
    ids = re.findall(r"^\| ([A-Z]\d+) \|(?: [^|\n]+ \|){4}$", rules, re.M)
    if len(ids) != len(set(ids)):
        raise ValueError("duplicate rule")
    rows = {}
    for line in table.splitlines():
        if not line.startswith("| ") or "::" not in line:
            continue
        key, rule, target, pool, tx, sources = line.strip("| ").split(" | ")
        name = key.split("::")[1].split()[0]
        module, public, instance = methods[name]
        expected = f"{module[3:]}::{name}" + ("" if public else " 内") + ("" if instance else " 关联")
        if key != expected or name in rows or rule.split()[0] not in ids or not all((target, pool, tx)):
            raise ValueError(f"check inventory row for {key}")
        rows[name] = tx, sources
    if rows.keys() != methods.keys():
        raise ValueError(f"unlisted methods {methods.keys() - rows.keys()}")
    for name, (_, sources) in rows.items():
        listed = set() if sources == "无" else set(sources.split("、"))
        for label in ("命令", "管理"):
            if label + "各行" in listed:
                listed.remove(label + "各行")
                listed.update(f"{methods[n][0]}::{n}" for n, (tx, _) in rows.items()
                              if label in tx and tx != "命令或管理")
        if listed != callers[name]:
            raise ValueError(f"{name} caller difference {listed ^ callers[name]}")


def check_http(groups, access, state):
    for group, actual in zip(groups, (access - state.keys(), state.keys() - access), strict=True):
        listed = set()
        for row in group.splitlines():
            if row.startswith("- "):
                module, names = row[2:].split(" · ")
                listed.update(f"{module}::{name}" for name in names.split("、"))
        if listed != actual:
            raise ValueError(f"HTTP difference {listed ^ actual}")


def main():
    methods, callers, access, state, impls = scan()
    text = (DOCS / "dependencies.md").read_text()
    table, *groups = text.split("## 逐方法去向\n")[1].split("\n### ")
    check_methods(methods, callers, table)
    check_http(groups, access, state)
    kinds = Counter((public, instance) for _, public, instance in methods.values())
    print(f"{impls} impl, {kinds[True, True]} public + {kinds[False, True]} private methods, "
          f"{kinds[True, False] + kinds[False, False]} associated functions")
    print(f"HTTP: {len(access)} direct, {state.total()} State<Services>, {len(access & state.keys())} both")


if __name__ == "__main__":
    main()
