"""The gate's policy: which steps and crates a run covers, and the workspace rules 05-seam holds.

Python 3.11 stdlib only. Run as `python3 -I tools/gate/gate.py <command>`; it finds the repo from its own path.

    plan <merge|changed|full> [--base REV]   the run's plan as key=value lines
    seam                                     the workspace rules, every rule's probe, the plan, scan and comment cases
    mutants [first|rest]                     40-mutants: first checks that every row applies, then sweeps the rows the
                                             change adds or edits or whose path it changes; rest sweeps the run's
                                             other rows, skipping in a merge run the baselines 10-rust passed; with
                                             no part, both in turn. A sweep stops at its first row that is not caught
    tested --reset | -- ARGS                 10-rust's record of the `cargo test` calls it passed, written only when
                                             the checkout holds nothing the sweep's extract lacks
    full-skips                               the ignored tests 10-rust's full run leaves out, one name a line, from
                                             the full_skip entries of paths.toml
    full-skips EVERY SKIPPED IGNORED CRATE...
                                             given a run's three `--list` outputs (every test, under the full run's
                                             skip, --ignored) and the crates it lists, that the three agree, that the
                                             skip leaves out each entry's one ignored test and no other test, and
                                             takes no listed test for an entry whose crate the run does not list
    bans                                     clippy rejects a probe built from clippy.toml, entry by entry
    f64                                      no bare f64 or f32 in a public API outside its row's allow list
    nightly-record <exit> <log>              record a nightly full run (tools/gate/nightly.sh)
    nightly-passed <sha>                     exit 0 when the nightly state records sha as passed
    doctests                                 every doctest rustdoc lists is one the host scan read
    codes [DIR]                              every compile_fail doctest fails with the error code it declares,
                                             in the planned crates or in the standalone crate at DIR
    comments-only [--base REV]               only comments changed against REV, by default the merge-base with
                                             origin/main: each changed path is a Rust file whose code tokens,
                                             doctest tokens and doctest fences are unchanged

Exit codes: 0 pass; 1 violations, one per line as `<code>: <subject>: <what to do>`; 2 an input the gate
reads is missing or malformed.
"""

from __future__ import annotations

import collections
import contextlib
import dataclasses
import datetime
import fcntl
import functools
import hashlib
import importlib.util
import io
import json
import os
import pathlib
import posixpath
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import tomllib
from collections.abc import Callable, Iterable, Mapping, Sequence, Set
from typing import Literal
from unittest import mock

Mode = Literal["merge", "changed", "full"]
Scope = Literal["docs-only", "affected", "everything"]
Phase = Literal["registration", "seam"]

ROOT = pathlib.Path(__file__).resolve().parents[2]
PATHS = "tools/gate/paths.toml"
MUST_FAIL = "tools/gate/must-fail.toml"
MUTANTS = "tools/gate/mutants.d"
LEGACY_MUTANTS = "tools/gate/mutants.toml"
MUTATE = "tools/mutate.py"
TESTED = "target/gate/tested.jsonl"
TESTED_RESET = "python3 -I tools/gate/gate.py tested --reset"
# A proof's fresh clone holds these outside its commit when 10-rust writes the record, and no test reads them. Only
# the sweep's cargo would read a Cargo config under target/, so the writer refuses one there.
CLONE_BUILD_OUTPUTS = frozenset(
    {
        "target/",
        "tools/__pycache__/",
        "tools/gate/__pycache__/",
        "tools/bench/__pycache__/",
        "tools/bench/target/",
        "tools/generative-physiology/__pycache__/",
        "tools/generative-physiology/driver/target/",
        "docs/architecture/solver-contract-sketch/target/",
        "clinical-workspace/node_modules/",
        "clinical-workspace/dist/",
    }
)
UNEXTRACTED = ("status", "--porcelain", "-z", "--ignored=matching", "--untracked-files=all")
SCRUB = "tools/gate/scrub.sh"
STEPS = "tools/verify.d"
CONTRACT = "docs/architecture/solver-contract.md"
REGULAR = "100644"
BUILD_FILES = ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "clippy.toml", "rustfmt.toml")


class GateError(Exception):
    pass


@dataclasses.dataclass(frozen=True)
class Violation:
    code: str
    subject: str
    fix: str

    def __str__(self) -> str:
        return f"{self.code}: {self.subject}: {self.fix}"


class Violations(Exception):
    def __init__(self, found: list[Violation]):
        self.found = found


@dataclasses.dataclass(frozen=True)
class Glob:
    text: str
    regex: re.Pattern[str]

    @classmethod
    def parse(cls, text: str) -> Glob:
        out, i = [], 0
        while i < len(text):
            if text.startswith("**/", i):
                out.append("(?:.*/)?")
                i += 3
            elif text.startswith("**", i):
                out.append(".*")
                i += 2
            elif text[i] == "*":
                out.append("[^/]*")
                i += 1
            else:
                out.append(re.escape(text[i]))
                i += 1
        return cls(text, re.compile("".join(out)))

    def matches(self, path: str) -> bool:
        return self.regex.fullmatch(path) is not None


@dataclasses.dataclass(frozen=True)
class PathRule:
    globs: tuple[Glob, ...]
    run: Literal["everything", "crate"] | tuple[str, ...]
    docs_only: bool

    def matches(self, path: str) -> bool:
        return any(g.matches(path) for g in self.globs)


@dataclasses.dataclass(frozen=True)
class F64Allow:
    item: str
    reason: str


@dataclasses.dataclass(frozen=True)
class SealSkip:
    item: str
    field: str
    reason: str


@dataclasses.dataclass(frozen=True)
class FullSkip:
    test: str
    reason: str


@dataclasses.dataclass(frozen=True)
class HostAllow:
    file: str
    sha256: str
    reason: str


@dataclasses.dataclass(frozen=True)
class CrateRow:
    name: str
    smoke: tuple[str, ...] = ()
    dev_external: Mapping[str, str] = dataclasses.field(default_factory=dict)
    f64_allow: tuple[F64Allow, ...] = ()
    seal_skip: tuple[SealSkip, ...] = ()
    full_skip: tuple[FullSkip, ...] = ()
    host_allow: tuple[HostAllow, ...] = ()


@dataclasses.dataclass(frozen=True)
class Registry:
    always: tuple[str, ...]
    crate_steps: tuple[str, ...]
    rules: tuple[PathRule, ...]
    crates: tuple[CrateRow, ...]

    def rule_for(self, path: str) -> PathRule | None:
        return next((r for r in self.rules if r.matches(path)), None)

    def row(self, name: str) -> CrateRow | None:
        return next((r for r in self.crates if r.name == name), None)

    def named_steps(self) -> frozenset[str]:
        named = set(self.always) | set(self.crate_steps)
        for r in self.rules:
            if isinstance(r.run, tuple):
                named |= set(r.run)
        return frozenset(named)


def _table(raw: object, where: str, required: Set[str], optional: Set[str] = frozenset()) -> dict:
    if not isinstance(raw, dict):
        raise GateError(f"{where}: expected a table")
    if missing := required - raw.keys():
        raise GateError(f"{where}: missing {', '.join(sorted(missing))}")
    if unknown := raw.keys() - required - optional:
        raise GateError(f"{where}: unknown key {', '.join(sorted(unknown))}")
    return raw


def _strings(raw: object, where: str) -> tuple[str, ...]:
    if not isinstance(raw, list) or not all(isinstance(s, str) and s for s in raw):
        raise GateError(f"{where}: expected a list of names")
    return tuple(raw)


def parse_registry(text: str) -> Registry:
    try:
        raw = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise GateError(f"{PATHS}: {e}") from None
    _table(raw, PATHS, {"schema", "always", "crate_steps"}, {"rule", "crate"})
    if raw["schema"] != 1:
        raise GateError(f"{PATHS}: schema {raw['schema']!r}; this gate reads schema 1")
    rules = []
    for i, r in enumerate(raw.get("rule", [])):
        where = f"{PATHS}: rule {i + 1}"
        _table(r, where, {"paths", "run"}, {"docs_only"})
        run = r["run"]
        if run not in ("everything", "crate"):
            run = _strings(run, f"{where}: run")
        docs_only = r.get("docs_only", False)
        if not isinstance(docs_only, bool):
            raise GateError(f"{where}: docs_only must be true or false")
        rules.append(PathRule(tuple(Glob.parse(g) for g in _strings(r["paths"], f"{where}: paths")), run, docs_only))
    crates = []
    for i, c in enumerate(raw.get("crate", [])):
        where = f"{PATHS}: crate {i + 1}"
        _table(c, where, {"name"}, {"smoke", "dev_external", "f64_allow", "seal_skip", "full_skip", "host_allow"})
        dev = c.get("dev_external", {})
        if not isinstance(dev, dict) or not all(
            isinstance(v, str) and re.fullmatch(r"=\d+\.\d+\.\d+", v) for v in dev.values()
        ):
            raise GateError(f'{where}: dev_external maps a crate name to an exact requirement such as "=1.5.1"')
        allows = []
        for j, a in enumerate(c.get("f64_allow", [])):
            a = _table(a, f"{where}: f64_allow {j + 1}", {"item", "reason"})
            if not all(isinstance(a[k], str) and a[k].strip() for k in ("item", "reason")):
                raise GateError(f"{where}: f64_allow {j + 1}: item and reason must be non-empty")
            allows.append(F64Allow(a["item"], a["reason"]))
        skips = []
        for j, a in enumerate(c.get("seal_skip", [])):
            a = _table(a, f"{where}: seal_skip {j + 1}", {"item", "field", "reason"})
            if not all(isinstance(a[k], str) and a[k].strip() for k in ("item", "field", "reason")):
                raise GateError(f"{where}: seal_skip {j + 1}: item, field and reason must be non-empty")
            skips.append(SealSkip(a["item"], a["field"], a["reason"]))
        full = []
        for j, a in enumerate(c.get("full_skip", [])):
            a = _table(a, f"{where}: full_skip {j + 1}", {"test", "reason"})
            if not all(isinstance(a[k], str) and a[k].strip() for k in ("test", "reason")):
                raise GateError(f"{where}: full_skip {j + 1}: test and reason must be non-empty")
            if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", a["test"]):
                raise GateError(f"{where}: full_skip {j + 1}: test is a test function's name")
            full.append(FullSkip(a["test"], a["reason"]))
        hosts = []
        for j, a in enumerate(c.get("host_allow", [])):
            a = _table(a, f"{where}: host_allow {j + 1}", {"file", "sha256", "reason"})
            if not all(isinstance(a[k], str) and a[k].strip() for k in ("file", "sha256", "reason")):
                raise GateError(f"{where}: host_allow {j + 1}: file, sha256 and reason must be non-empty")
            hosts.append(HostAllow(a["file"], a["sha256"], a["reason"]))
        crates.append(
            CrateRow(
                c["name"],
                _strings(c.get("smoke", []), f"{where}: smoke"),
                dict(dev),
                tuple(allows),
                tuple(skips),
                tuple(full),
                tuple(hosts),
            )
        )
    return Registry(
        _strings(raw["always"], f"{PATHS}: always"),
        _strings(raw["crate_steps"], f"{PATHS}: crate_steps"),
        tuple(rules),
        tuple(crates),
    )


TABLE_HEADER = "| Module / proposed crate | Knowledge owned | Allowed body dependencies | Physiology closure |"
TABLE_NAME = re.compile(r"`(ng-[a-z0-9-]+)`( \(read only\))?")


@dataclasses.dataclass(frozen=True)
class TableRow:
    name: str
    allowed: frozenset[str]
    closure: bool


def _table_names(cell: str, where: str, read_only: bool) -> list[str]:
    names = []
    for part in cell.split(", "):
        m = TABLE_NAME.fullmatch(part)
        if not m or (m.group(2) and not read_only):
            raise GateError(f"{where}: {cell!r} is not a list of backticked crate names")
        names.append(m.group(1))
    return names


def parse_crate_table(text: str) -> dict[str, TableRow]:
    lines = text.splitlines()
    heads = [i for i, line in enumerate(lines) if line.strip() == TABLE_HEADER]
    if len(heads) != 1:
        raise GateError(f"{CONTRACT}: expected one crate table headed {TABLE_HEADER!r}, found {len(heads)}")
    rows: dict[str, TableRow] = {}
    i = heads[0] + 2
    while i < len(lines) and lines[i].startswith("|"):
        where = f"{CONTRACT}:{i + 1}"
        cells = [c.strip() for c in lines[i].strip().strip("|").split("|")]
        if len(cells) != 4:
            raise GateError(f"{where}: a crate table row has four cells")
        allowed = frozenset() if cells[2] == "None" else frozenset(_table_names(cells[2], where, read_only=True))
        if cells[3] not in ("yes", "no"):
            raise GateError(f"{where}: the physiology closure cell is yes or no")
        for name in _table_names(cells[0], where, read_only=False):
            if name in rows:
                raise GateError(f"{where}: {name} has two rows")
            rows[name] = TableRow(name, allowed, cells[3] == "yes")
        i += 1
    for r in rows.values():
        if unknown := r.allowed - rows.keys():
            raise GateError(f"{CONTRACT}: {r.name} may depend on {', '.join(sorted(unknown))}, which has no row")
    return rows


@dataclasses.dataclass(frozen=True)
class Token:
    kind: Literal["ident", "punct", "literal", "lifetime"]
    value: str
    line: int
    written: str = ""
    joint: bool = False


@dataclasses.dataclass(frozen=True)
class Source:
    path: str
    code: tuple[Token, ...]
    doctests: tuple[Token, ...]
    blocks: tuple[int, ...]
    docblocks: tuple[tuple[int, int, str, str], ...]


class LexError(Exception):
    pass


RAW_STRING = re.compile(r'[bc]?r(#*)"')
QUOTED = re.compile(r'[bc]?"')


OPERATOR_PAIRS = frozenset(
    {"::", "->", "=>", "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=", "%=", "^=", "&=", "|=", "<<", ">>",
     "..", ".="}
)


def _joins(text: str, i: int) -> bool:
    return text[i : i + 2] in OPERATOR_PAIRS


def _suffixed(text: str, j: int) -> bool:
    """rustc reads an identifier touching a literal as its suffix, so `"a"tag` and `"a" tag` differ."""
    return text[j : j + 1].isidentifier()


def _float_dot(text: str, i: int, j: int) -> bool:
    """rustc reads `1.` as one float where `1 .` is two tokens."""
    after = text[j + 1 : j + 2]
    decimal = text[i:j].replace("_", "").isdigit()
    return decimal and text[j : j + 1] == "." and not (after == "." or after.isidentifier())


def _block_doc(text: str) -> str:
    """rustc trims a block doc's `*` margin only when every line has one in the same column, and then drops a `*`
    that stands alone or comes before a space or another `*`, so a line such as `*b;` stays code."""
    lines = text.split("\n")
    k, end = (0 if lines[0].lstrip().startswith("*") else 1), len(lines)
    while k < end and not lines[k].strip():
        k += 1
    while end > k and not lines[end - 1].strip():
        end -= 1
    margins = [m.group(1) for ln in lines[k:end] if (m := re.match(r"([ \t]*)\*", ln))]
    if k == end or len(margins) != end - k or len(set(margins)) != 1:
        return text
    prefix, out = margins[0], []
    for ln in lines:
        if ln.startswith(prefix):
            ln = ln[len(prefix) :]
            ln = ln[1:] if ln == "*" or ln.startswith(("* ", "**")) else ln
        out.append(ln)
    return "\n".join(out)


def _skip_quoted(text: str, i: int, quote: str) -> int:
    while i < len(text):
        if text[i] == "\\":
            i += 2
        elif text[i] == quote:
            return i + 1
        else:
            i += 1
    raise LexError("unterminated literal")


def lex(text: str, first_line: int = 1) -> tuple[list[Token], list[tuple[int, str]]]:
    tokens: list[Token] = []
    docs: list[tuple[int, str]] = []
    i, line, n = 0, first_line, len(text)
    while i < n:
        c = text[i]
        start_line = line
        if c == "\n":
            line += 1
            i += 1
        elif c.isspace():
            i += 1
        elif text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            body = text[i + 2 : j]
            if (body.startswith("/") and not body.startswith("//")) or body.startswith("!"):
                docs.append((line, body[1:]))
            i = j
        elif text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif text.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            if depth:
                raise LexError(f"line {line}: unterminated block comment")
            body = text[i + 2 : j - 2]
            if (body.startswith("*") and not body.startswith("**") and body != "*") or body.startswith("!"):
                docs.append((line, _block_doc(body[1:])))
            line += text.count("\n", i, j)
            i = j
        elif m := RAW_STRING.match(text, i):
            close = '"' + m.group(1)
            j = text.find(close, m.end())
            if j < 0:
                raise LexError(f"line {line}: unterminated raw string")
            end = j + len(close)
            tokens.append(Token("literal", text[m.end() : j], start_line, text[i:end], _suffixed(text, end)))
            line += text.count("\n", i, j)
            i = end
        elif m := QUOTED.match(text, i):
            j = _skip_quoted(text, m.end(), '"')
            tokens.append(Token("literal", text[m.end() : j - 1], start_line, text[i:j], _suffixed(text, j)))
            line += text.count("\n", i, j)
            i = j
        elif text.startswith("b'", i) or (c == "'" and (text.startswith("\\", i + 1) or text.startswith("'", i + 2))):
            q = i + 1 if c == "b" else i
            j = _skip_quoted(text, q + 1, "'")
            tokens.append(Token("literal", text[q + 1 : j - 1], start_line, text[i:j], _suffixed(text, j)))
            i = j
        elif c == "'":
            j = i + 3 if text.startswith("r#", i + 1) and text[i + 3 : i + 4].isidentifier() else i + 1
            while j < n and (text[j] == "_" or text[j].isalnum()):
                j += 1
            tokens.append(Token("lifetime", text[i:j], start_line))
            i = j
        elif text.startswith("r#", i) and i + 2 < n and (text[i + 2] == "_" or text[i + 2].isalpha()):
            j = i + 2
            while j < n and (text[j] == "_" or text[j].isalnum()):
                j += 1
            tokens.append(Token("ident", text[i + 2 : j], start_line, text[i:j]))
            i = j
        elif c == "_" or c.isalpha():
            j = i + 1
            while j < n and (text[j] == "_" or text[j].isalnum()):
                j += 1
            tokens.append(Token("ident", text[i:j], start_line))
            i = j
        elif c.isdigit():
            j = i + 1
            while j < n and (text[j] == "_" or text[j].isalnum() or (text[j] == "." and text[j + 1 : j + 2].isdigit())):
                j += 1
            tokens.append(Token("literal", text[i:j], start_line, joint=_float_dot(text, i, j)))
            i = j
        elif text.startswith("::", i):
            tokens.append(Token("punct", "::", start_line, joint=_joins(text, i + 1)))
            i += 2
        else:
            tokens.append(Token("punct", c, start_line, joint=_joins(text, i)))
            i += 1
    return tokens, docs


def _punct(tokens: list[Token] | tuple[Token, ...], k: int, text: str) -> bool:
    return k < len(tokens) and tokens[k].kind == "punct" and tokens[k].value == text


def attributes(tokens: list[Token] | tuple[Token, ...]) -> list[list[Token]]:
    out, i = [], 0
    while i < len(tokens):
        j = i + 2 if _punct(tokens, i + 1, "!") else i + 1
        if _punct(tokens, i, "#") and _punct(tokens, j, "["):
            depth, k = 0, j
            while k < len(tokens):
                if tokens[k].kind == "punct" and tokens[k].value in ("(", "[", "{"):
                    depth += 1
                elif tokens[k].kind == "punct" and tokens[k].value in (")", "]", "}"):
                    depth -= 1
                    if depth == 0:
                        break
                k += 1
            out.append(list(tokens[j + 1 : k]))
            i = k
        i += 1
    return out


RUSTDOC_ATTRS = {
    "rust",
    "ignore",
    "should_panic",
    "no_run",
    "compile_fail",
    "test_harness",
    "standalone_crate",
}
FENCE = re.compile(r"^\s*(```+|~~~+)\s*(.*)$")


def _is_rust_fence(info: str) -> bool:
    words = [w for w in re.split(r"[\s,{}]+", info) if w and not re.fullmatch(r"edition.*|rust\d+", w)]
    known = [w for w in words if w in RUSTDOC_ATTRS or re.fullmatch(r"E\d{4}|ignore-.+", w)]
    return len(known) == len(words) or bool(known)


def _doc_groups(docs: list[tuple[int, str]]) -> list[list[tuple[int, str]]]:
    """Adjacent doc lines are one item's docs, which rustdoc unindents together."""
    groups: list[list[tuple[int, str]]] = []
    for first, text in docs:
        lines = [(first + k, ln) for k, ln in enumerate(text.split("\n"))]
        if groups and groups[-1][-1][0] + 1 == first:
            groups[-1] += lines
        else:
            groups.append(lines)
    return groups


def rust_blocks(docs: list[tuple[int, str]]) -> list[tuple[int, int, str, str]]:
    """The code blocks rustdoc runs: fenced blocks it reads as Rust, and lines indented four past the docs'
    own indent after a blank line. That second rule also takes a list item's indented paragraph, which
    rustdoc does not run: an over-reach, never a miss."""
    blocks = []
    for group in _doc_groups(docs):
        base = min((len(t) - len(t.lstrip()) for _, t in group if t.strip()), default=0)
        fence, rust, start, body, blank, opening = None, False, 0, [], True, ""
        for n, ln in group:
            indented = bool(ln.strip()) and len(ln) - len(ln.lstrip()) >= base + 4
            if fence is not None:
                if ln.strip().startswith(fence) and not ln.strip().strip(fence[0]):
                    if rust:
                        blocks.append((start - 1, start, "\n".join(body), f"{opening}\n{ln.strip()}"))
                    fence, body = None, []
                else:
                    body.append(ln)
            elif body and (indented or not ln.strip()):
                body.append(ln)
            else:
                if body:
                    blocks.append((start, start, "\n".join(body), ""))
                    body = []
                if indented and blank:
                    start, body = n, [ln]
                elif m := FENCE.match(ln):
                    fence, start, rust, opening = m.group(1), n + 1, _is_rust_fence(m.group(2)), ln.strip()
            blank = not ln.strip()
        if body and (fence is None or rust):
            blocks.append((start - 1 if fence else start, start, "\n".join(body), opening if fence else ""))
    return blocks


def parse_source(path: str, text: str) -> Source:
    try:
        code, docs = lex(text)
    except LexError as e:
        raise GateError(f"{path}: cannot read as Rust: {e}") from None
    for attr in attributes(code):
        for k in range(len(attr) - 2):
            if (
                attr[k].kind == "ident"
                and attr[k].value == "doc"
                and _punct(attr, k + 1, "=")
                and attr[k + 2].kind == "literal"
            ):
                docs.append((attr[k].line, attr[k + 2].value.replace("\\n", "\n").replace('\\"', '"')))
    doctests: list[Token] = []
    blocks = rust_blocks(docs)
    for _, start, block, _ in blocks:
        try:
            doctests += lex(block, start)[0]
        except LexError:
            doctests += [Token("ident", w, start) for w in re.findall(r"[A-Za-z_]\w*", block)]
    return Source(path, tuple(code), tuple(doctests), tuple(b[0] for b in blocks), tuple(blocks))


HOST_NAMES = frozenset({"std", "atomic", "env", "option_env", "thread_local"})
INCLUDE_NAMES = frozenset({"include", "include_str", "include_bytes"})
FILE_READERS: Mapping[str, frozenset[str]] = {"expect-test": frozenset({"expect_file"})}
TEST_ONLY = (["test"], ["not", "(", "test", ")"])


def host_hits(src: Source) -> list[Token]:
    return [
        t
        for t in (*src.code, *src.doctests)
        if t.kind == "ident" and (t.value in HOST_NAMES or re.fullmatch(r"is_\w+_feature_detected", t.value))
    ]


def _reads_home(code: tuple[Token, ...], k: int, src: Source, home: str) -> bool:
    """`expect_file!["x"]` reads x beside the calling file; only a literal that stays in the member is known."""
    if not (_punct(code, k + 1, "!") and k + 4 < len(code) and code[k + 3].kind == "literal"):
        return False
    if (code[k + 2].value, code[k + 4].value) not in (("[", "]"), ("(", ")"), ("{", "}")) or "\\" in code[k + 3].value:
        return False
    target = posixpath.normpath(posixpath.join(posixpath.dirname(src.path), code[k + 3].value))
    return target.startswith(home + "/")


def include_hits(src: Source, home: str) -> list[Token]:
    readers = INCLUDE_NAMES.union(*FILE_READERS.values())
    hits = [t for t in src.doctests if t.kind == "ident" and t.value in readers]
    hits += [
        t
        for k, t in enumerate(src.code)
        if t.kind == "ident"
        and t.value in readers
        and (t.value in INCLUDE_NAMES or not _reads_home(src.code, k, src, home))
    ]
    # A doctest compiles as its own crate, so a #[path] there reaches a file no scan reads.
    for attr in (*attributes(src.code), *attributes(src.doctests)):
        hits += [t for k, t in enumerate(attr) if t.kind == "ident" and t.value == "path" and _punct(attr, k + 1, "=")]
    return hits


def _predicate(toks: list[Token] | tuple[Token, ...], start: int, stop_at_comma: bool) -> list[str]:
    out, depth = [], 0
    for t in toks[start:]:
        if t.kind == "punct" and t.value in ("(", "[", "{"):
            depth += 1
        elif t.kind == "punct" and t.value in (")", "]", "}"):
            if depth == 0:
                break
            depth -= 1
        elif t.kind == "punct" and t.value == "," and depth == 0 and stop_at_comma:
            break
        out.append(t.value if t.kind != "literal" else '"..."')
    return out


def cfg_hits(src: Source) -> list[tuple[int, str]]:
    preds = []
    for attr in attributes(src.code):
        for k, t in enumerate(attr):
            if t.kind == "ident" and t.value in ("cfg", "cfg_attr") and _punct(attr, k + 1, "("):
                preds.append((t.line, _predicate(attr, k + 2, t.value == "cfg_attr")))
    code = src.code
    for k, t in enumerate(code):
        if t.kind == "ident" and t.value == "cfg" and _punct(code, k + 1, "!") and _punct(code, k + 2, "("):
            preds.append((t.line, _predicate(code, k + 3, False)))
    return [(line, " ".join(p)) for line, p in preds if p not in TEST_ONLY]


@dataclasses.dataclass(frozen=True)
class Dep:
    package: str
    kind: Literal["normal", "dev", "build"]
    member: str | None
    source: str | None
    req: str
    optional: bool


@dataclasses.dataclass(frozen=True)
class Target:
    name: str
    kinds: frozenset[str]
    src: pathlib.Path
    test: bool
    doctest: bool


@dataclasses.dataclass(frozen=True)
class Member:
    name: str
    dir: str
    deps: tuple[Dep, ...]
    targets: tuple[Target, ...]
    manifest: Mapping[str, object]
    sources: tuple[Source, ...]
    links: tuple[str, ...]


@dataclasses.dataclass(frozen=True)
class Workspace:
    root: pathlib.Path
    files: frozenset[str]
    steps: frozenset[str]
    registry: Registry
    table: Mapping[str, TableRow]
    members: Mapping[str, Member]
    root_manifest: dict

    def owner(self, path: str) -> str | None:
        owners = [m for m in self.members.values() if path.startswith(m.dir + "/")]
        return max(owners, key=lambda m: len(m.dir)).name if owners else None


def _read(path: pathlib.Path, newline: str | None = None) -> str:
    try:
        with path.open(encoding="utf-8", newline=newline) as f:
            return f.read()
    except OSError as e:
        raise GateError(f"{path}: {e.strerror}") from None


def _toml(path: pathlib.Path) -> dict:
    try:
        return tomllib.loads(_read(path))
    except tomllib.TOMLDecodeError as e:
        raise GateError(f"{path}: {e}") from None


def _rel(root: pathlib.Path, path: str | pathlib.Path) -> str:
    p = pathlib.Path(path).resolve()
    if not p.is_relative_to(root.resolve()):
        raise GateError(f"{p} is outside the repo; a member lives at crates/<name>")
    return p.relative_to(root.resolve()).as_posix()


def git(root: pathlib.Path, *args: str) -> str | None:
    r = subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True)
    return r.stdout.strip() if r.returncode == 0 else None


def _git_z(root: pathlib.Path, *args: str) -> list[str]:
    r = subprocess.run(["git", "-C", str(root), *args], capture_output=True)
    if r.returncode != 0:
        raise GateError(f"git {' '.join(args)}: {r.stderr.decode(errors='replace').strip()}")
    return [p for p in r.stdout.decode().split("\0") if p]


def list_files(root: pathlib.Path) -> frozenset[str]:
    if (root / ".git").exists():
        listed = _git_z(root, "ls-files", "-z", "--cached", "--others", "--exclude-standard")
        return frozenset(p for p in listed if os.path.lexists(root / p))
    return frozenset((pathlib.Path(d) / f).relative_to(root).as_posix() for d, _, fs in os.walk(root) for f in fs)


def _member_tree(root: pathlib.Path, rel: str) -> tuple[tuple[Source, ...], tuple[str, ...]]:
    """Read from disk, ignored files included: rustc reads every module file whatever git ignores."""
    sources, links = [], []
    for d, dirs, files in os.walk(root / rel):
        for name in dirs + files:
            if (pathlib.Path(d) / name).is_symlink():
                links.append((pathlib.Path(d) / name).relative_to(root).as_posix())
        for name in files:
            p = pathlib.Path(d) / name
            if name.endswith(".rs") and not p.is_symlink():
                sources.append(parse_source(p.relative_to(root).as_posix(), _read(p)))
    return tuple(sorted(sources, key=lambda s: s.path)), tuple(sorted(links))


def cargo_members(root: pathlib.Path) -> dict[str, Member]:
    """`--no-deps` reads the manifests without resolving, so it needs no network and no fresh lockfile."""
    r = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps", "--offline", "--locked"],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        raise GateError(f"cargo metadata: {r.stderr.strip()}")
    meta = json.loads(r.stdout)
    ids = set(meta["workspace_members"])
    packages = [p for p in meta["packages"] if p["id"] in ids]
    by_dir = {pathlib.Path(p["manifest_path"]).parent.resolve(): p["name"] for p in packages}
    members = {}
    for p in packages:
        deps = tuple(
            Dep(
                d["name"],
                d["kind"] or "normal",
                by_dir.get(pathlib.Path(d["path"]).resolve()) if d.get("path") else None,
                d["source"],
                d["req"],
                d["optional"],
            )
            for d in p["dependencies"]
        )
        targets = tuple(
            Target(t["name"], frozenset(t["kind"]), pathlib.Path(t["src_path"]).resolve(), t["test"], t["doctest"])
            for t in p["targets"]
        )
        manifest = pathlib.Path(p["manifest_path"])
        rel = _rel(root, manifest.parent)
        members[p["name"]] = Member(p["name"], rel, deps, targets, _toml(manifest), *_member_tree(root, rel))
    return members


def load(root: pathlib.Path) -> Workspace:
    return Workspace(
        root=root,
        files=list_files(root),
        steps=frozenset(p.stem for p in (root / STEPS).glob("*.sh")),
        registry=parse_registry(_read(root / PATHS)),
        table=parse_crate_table(_read(root / CONTRACT)),
        members=cargo_members(root),
        root_manifest=_toml(root / "Cargo.toml"),
    )


@dataclasses.dataclass(frozen=True)
class Mutation:
    describe: str
    apply: Callable[[pathlib.Path], None]


@dataclasses.dataclass(frozen=True)
class Rule:
    code: str
    phase: Phase
    check: Callable[[Workspace], list[Violation]]
    probes: tuple[Mutation, ...]


RULES: list[Rule] = []


def rule(code: str, phase: Phase, *probes: Mutation):
    def register(check: Callable[[Workspace], list[Violation]]):
        RULES.append(Rule(code, phase, check, probes))
        return check

    return register


def check(ws: Workspace, phase: Phase) -> list[Violation]:
    return [v for r in RULES if r.phase == phase for v in r.check(ws)]


def edit(path: str, pattern: str, repl: str) -> Mutation:
    def apply(root: pathlib.Path) -> None:
        f = root / path
        text, n = re.subn(pattern, repl, f.read_text(encoding="utf-8"), count=1, flags=re.M)
        if n != 1:
            raise GateError(f"probe: {path} has no match for {pattern!r}; update the probe with the file")
        f.write_text(text, encoding="utf-8")

    return Mutation(f"edit {path}", apply)


def append(path: str, text: str) -> Mutation:
    def apply(root: pathlib.Path) -> None:
        f = root / path
        f.parent.mkdir(parents=True, exist_ok=True)
        with f.open("a", encoding="utf-8") as out:
            out.write(text)

    first = text.strip().splitlines()[0] if text.strip() else ""
    return Mutation(f"append {first!r} to {path}" if first else f"write {path}", apply)


def copy(path: str, to: str) -> Mutation:
    def apply(root: pathlib.Path) -> None:
        shutil.copyfile(root / path, root / to)

    return Mutation(f"copy {path} to {to}", apply)


def remove(path: str) -> Mutation:
    def apply(root: pathlib.Path) -> None:
        (root / path).unlink()

    return Mutation(f"remove {path}", apply)


def allow(member: str, file: str, text: str = "") -> Mutation:
    """The entry goes in before the first host_allow entry, so it joins that entry's row: give that row's member."""

    def apply(root: pathlib.Path) -> None:
        if text:
            append(f"{member}/{file}", text).apply(root)
        digest = hashlib.sha256((root / member / file).read_bytes()).hexdigest()
        entry = f'[[crate.host_allow]]\nfile = "{file}"\nsha256 = "{digest}"\nreason = "a probe"\n\n'
        edit(PATHS, r"^(?=\[\[crate\.host_allow\]\])", entry).apply(root)

    return Mutation(f"name {member}/{file} by its hash in a host_allow entry", apply)


def add_member(name: str, row: bool) -> Mutation:
    def apply(root: pathlib.Path) -> None:
        d = root / "crates" / name
        if d.exists():
            raise GateError(f"probe: crates/{name} is a real member; give the probe a name no crate will take")
        (d / "src").mkdir(parents=True)
        (d / "Cargo.toml").write_text(
            f'[package]\nname = "{name}"\nversion.workspace = true\nedition.workspace = true\n\n'
            '[dependencies]\nng-contract = { path = "../ng-contract" }\n\n[lints]\nworkspace = true\n',
            encoding="utf-8",
        )
        (d / "src/lib.rs").write_text("//! A probe member.\n", encoding="utf-8")
        if row:
            append(PATHS, f'\n[[crate]]\nname = "{name}"\n').apply(root)

    return Mutation(f"add member {name}" + (" with a [[crate]] row" if row else " with no [[crate]] row"), apply)


def add_outside_crate(name: str, to: str) -> Mutation:
    """The stub sits beside the copy, not inside it: Cargo makes a path
    dependency inside the workspace directory a member."""

    def apply(root: pathlib.Path) -> None:
        stub = root.parent / "outside" / name
        (stub / "src").mkdir(parents=True)
        (stub / "Cargo.toml").write_text(
            f'[package]\nname = "{name}"\nversion = "0.1.0"\nedition = "2024"\n', encoding="utf-8"
        )
        (stub / "src/lib.rs").write_text("", encoding="utf-8")
        rel = os.path.relpath(stub, root / "crates" / to)
        edit(
            f"crates/{to}/Cargo.toml", r"^\[dependencies\]\n", f'[dependencies]\n{name} = {{ path = "{rel}" }}\n'
        ).apply(root)

    return Mutation(f"{to} depends on a stub crate named {name} from outside the workspace", apply)


@rule("registration.rows", "registration", add_member("ng-unregistered", row=False))
def rows_match_members(ws: Workspace) -> list[Violation]:
    code = "registration.rows"
    names = [r.name for r in ws.registry.crates]
    out = [
        Violation(code, n, "two [[crate]] rows name it; keep one")
        for n in sorted({n for n in names if names.count(n) > 1})
    ]
    for m in sorted(ws.members.values(), key=lambda m: m.name):
        if m.name not in names:
            out.append(Violation(code, m.name, f"member has no [[crate]] row; add one to {PATHS}"))
        if m.dir != f"crates/{m.name}":
            out.append(Violation(code, m.name, f"member lives at {m.dir}; a member lives at crates/{m.name}"))
    for n in sorted(set(names) - ws.members.keys()):
        out.append(Violation(code, n, f"[[crate]] row names no workspace member; add crates/{n} or drop the row"))
    return out


@rule("registration.steps", "registration", edit(PATHS, r"^always = \[", 'always = ["99-missing", '))
def steps_resolve(ws: Workspace) -> list[Violation]:
    code = "registration.steps"
    named = ws.registry.named_steps()
    out = [
        Violation(code, s, f"names no {STEPS}/{s}.sh; add the step or drop the name") for s in sorted(named - ws.steps)
    ]
    out += [
        Violation(code, f"{STEPS}/{s}.sh", "no run would select it; name it in always, crate_steps or a rule")
        for s in sorted(ws.steps - named)
    ]
    for row in ws.registry.crates:
        m = ws.members.get(row.name)
        tests = {t.name for t in m.targets if "test" in t.kinds} if m else set()
        out += [
            Violation(code, f"{row.name}:{t}", "smoke names no test target of its crate")
            for t in row.smoke
            if m and t not in tests
        ]
    return out


@rule(
    "registration.docs-sound",
    "registration",
    append(PATHS, '\n[[rule]]\npaths = ["crates/**"]\nrun = ["10-docs"]\ndocs_only = true\n'),
)
def docs_globs_cover_no_code(ws: Workspace) -> list[Violation]:
    code = "registration.docs-sound"
    guarded = sorted({f for f in ws.files if ws.owner(f) or f.startswith("tools/")} | set(BUILD_FILES))
    out = []
    for r in ws.registry.rules:
        for g in r.globs if r.docs_only else ():
            if hit := next((f for f in guarded if g.matches(f)), None):
                out.append(
                    Violation(code, g.text, f"a docs_only glob matches {hit}; narrow it so code is never docs-only")
                )
    return out


@rule("seam.name", "seam", add_member("ng-unnamed", row=True))
def member_names(ws: Workspace) -> list[Violation]:
    return [
        Violation("seam.name", m, f"no row of the crate table in {CONTRACT} names it; a crate enters that table first")
        for m in sorted(ws.members)
        if m not in ws.table
    ]


@rule(
    "seam.edge",
    "seam",
    edit(
        "crates/ng-observe/Cargo.toml",
        r"^\[dependencies\]\n",
        '[dependencies]\nng-validate = { path = "../ng-validate" }\n',
    ),
)
def internal_edges(ws: Workspace) -> list[Violation]:
    out = []
    for m in sorted(ws.members.values(), key=lambda m: m.name):
        if (row := ws.table.get(m.name)) is None:
            continue
        allowed = ", ".join(sorted(row.allowed)) or "no workspace crate"
        out += [
            Violation(
                "seam.edge",
                f"{m.name} -> {d.member}",
                f"the crate table allows {allowed}; drop this {d.kind} dependency",
            )
            for d in m.deps
            if d.member and d.member not in row.allowed
        ]
    return out


@rule("seam.external", "seam", add_outside_crate("prost", to="ng-record"))
def no_outside_crates(ws: Workspace) -> list[Violation]:
    code, out = "seam.external", []
    for m in sorted(ws.members.values(), key=lambda m: m.name):
        if (row := ws.table.get(m.name)) is None:
            continue
        admitted = r.dev_external if (r := ws.registry.row(m.name)) else {}
        if row.closure and admitted:
            out.append(Violation(code, m.name, "a physiology closure crate admits no dev_external entry; drop it"))
        out += [
            Violation(
                code,
                f"{m.name} -> {p}",
                "the gate does not know which of its names read a file; add them to FILE_READERS in gate.py",
            )
            for p in sorted(admitted.keys() - FILE_READERS.keys())
        ]
        for d in m.deps:
            if d.member:
                continue
            if row.closure:
                out.append(
                    Violation(
                        code,
                        f"{m.name} -> {d.package}",
                        "the physiology closure takes no crate from outside the workspace, of any kind",
                    )
                )
            elif (
                d.kind != "dev"
                or admitted.get(d.package) != d.req
                or not (d.source or "").startswith(("registry+", "sparse+"))
            ):
                out.append(
                    Violation(
                        code,
                        f"{m.name} -> {d.package}",
                        f"a {d.kind} dependency at {d.req!r}; outside the closure a member takes only the "
                        "registry dev-dependencies its [[crate]] row's dev_external admits, at that exact version",
                    )
                )
    return out


@rule(
    "seam.closure",
    "seam",
    edit(CONTRACT, r"^(\| `ng-record` \|.*\| )`ng-contract`( \| yes \|)$", r"\1`ng-contract`, `ng-observe`\2"),
)
def closure_is_closed(ws: Workspace) -> list[Violation]:
    return [
        Violation(
            "seam.closure",
            f"{r.name} -> {a}",
            "the table marks it outside the physiology closure, which takes only closure crates",
        )
        for r in sorted(ws.table.values(), key=lambda r: r.name)
        if r.closure
        for a in sorted(r.allowed)
        if not ws.table[a].closure
    ]


AT_ONCE = "crates/ng-validate/tests/at_once/mod.rs"


@rule(
    "seam.host",
    "seam",
    append("crates/ng-record/src/lib.rs", "use std::fs;\n"),
    edit(AT_ONCE, r"\bscoped\b", "Scoped"),
    copy(AT_ONCE, "crates/ng-validate/tests/at_once/copy.rs"),
    edit(PATHS, r'^(sha256 = "\w+)\w"', r'\1"'),
    remove(AT_ONCE),
    allow("crates/ng-validate", "src/lib.rs"),
    allow("crates/ng-validate", "src/tests/x.rs", "use std::fs;\n"),
    append("crates/ng-validate/src/tests/at_once/mod.rs", "use std::fs;\n"),
    copy("crates/ng-validate/src/lib.rs", AT_ONCE),
)
def no_host_service(ws: Workspace) -> list[Violation]:
    out = []
    for m in sorted(ws.members.values(), key=lambda m: m.name):
        row, sources = ws.registry.row(m.name), {s.path for s in m.sources}
        held = {
            a: f"{m.dir}/{a.file}" in sources
            and a.file.startswith("tests/")
            and hashlib.sha256((ws.root / m.dir / a.file).read_bytes()).hexdigest() == a.sha256
            for a in (row.host_allow if row else ())
        }
        out += [
            Violation(
                "seam.host",
                f"{s.path}:{t.line}",
                f"`{t.value}` names a host service (files, threads, the clock, the environment); "
                "no workspace crate may name it, even as an alias or a macro argument; rename or remove it",
            )
            for s in m.sources
            if not any(ok and s.path == f"{m.dir}/{a.file}" for a, ok in held.items())
            for t in host_hits(s)
        ]
        out += [
            Violation(
                "seam.host",
                f"{m.dir}/{a.file}",
                "the host_allow entry needs a file under its crate's tests/ whose bytes hash to its sha256; "
                "review the file and restate the hash, or drop the entry",
            )
            for a, ok in held.items()
            if not ok
        ]
    return out


@rule(
    "seam.cfg",
    "seam",
    append("crates/ng-contract/src/lib.rs", '#[cfg(feature = "hidden")]\npub fn leak(x: f64) -> f64 {\n    x\n}\n'),
)
def every_line_is_checked(ws: Workspace) -> list[Violation]:
    code, out = "seam.cfg", []
    for m in sorted(ws.members.values(), key=lambda m: m.name):
        if "features" in m.manifest:
            out.append(Violation(code, m.name, "a [features] table hides code from clippy, the tests and the f64 scan"))
        out += [
            Violation(code, f"{m.name} -> {d.package}", "an optional dependency is a feature; make it plain")
            for d in m.deps
            if d.optional
        ]
        out += [
            Violation(
                code,
                f"{s.path}:{line}",
                f"cfg predicate `{p}`; only test and not(test), so every line that can ship is checked",
            )
            for s in m.sources
            for line, p in cfg_hits(s)
        ]
    return out


@rule(
    "seam.include",
    "seam",
    append("crates/ng-record/src/lib.rs", 'const _: &str = include_str!("../../../README.md");\n'),
)
def sources_stay_home(ws: Workspace) -> list[Violation]:
    code, out = "seam.include", []
    for m in sorted(ws.members.values(), key=lambda m: m.name):
        out += [
            Violation(
                code,
                f"{s.path}:{t.line}",
                f"`{t.value}` reads a file at build or test time; a member builds and tests from its own sources only",
            )
            for s in m.sources
            for t in include_hits(s, m.dir)
        ]
        out += [
            Violation(code, link, "a symlink in a member can reach outside it; put the file there") for link in m.links
        ]
        out += [
            Violation(code, f"{m.name}:{t.name}", f"the target's source {t.src} is outside {m.dir}")
            for t in m.targets
            if not t.src.is_relative_to((ws.root / m.dir).resolve())
        ]
    return out


def lib_path(path: str) -> Mutation:
    def apply(root: pathlib.Path) -> None:
        append("crates/ng-record/Cargo.toml", f'\n[lib]\npath = "{path}"\n').apply(root)
        shutil.copy2(root / "crates/ng-record/src/lib.rs", root / "crates/ng-record" / path)

    return Mutation(f"point ng-record's [lib] path at {path}", apply)


@rule("seam.target", "seam", lib_path("src/lib.txt"))
def targets_are_scanned(ws: Workspace) -> list[Violation]:
    return [
        Violation("seam.target", f"{m.name}:{t.name}", f"{t.src.name} is not a .rs file, so no source scan reads it")
        for m in sorted(ws.members.values(), key=lambda m: m.name)
        for t in m.targets
        if t.src.suffix != ".rs"
    ]


@rule("seam.build", "seam", append("crates/ng-contract/build.rs", "fn main() {}\n"))
def no_build_code(ws: Workspace) -> list[Violation]:
    return [
        Violation(
            "seam.build", f"{m.name}:{t.name}", "a build script or proc macro runs host code at build time; remove it"
        )
        for m in sorted(ws.members.values(), key=lambda m: m.name)
        for t in m.targets
        if t.kinds & {"custom-build", "proc-macro"}
    ]


REQUIRED_LEVELS = (
    ("rust", "unsafe_code"),
    ("clippy", "disallowed_methods"),
    ("clippy", "disallowed_types"),
    ("clippy", "print_stdout"),
    ("clippy", "print_stderr"),
    ("clippy", "dbg_macro"),
)


@rule("seam.lints", "seam", edit("crates/ng-observe/Cargo.toml", r"^\[lints\]\nworkspace = true\n", ""))
def lints_inherited(ws: Workspace) -> list[Violation]:
    """A member without the table inherits nothing and nothing fails; forbid is the level no source
    attribute can lower."""
    out = [
        Violation("seam.lints", m.name, "a member's [lints] table is exactly `workspace = true`")
        for m in sorted(ws.members.values(), key=lambda m: m.name)
        if m.manifest.get("lints") != {"workspace": True}
    ]
    lints = ws.root_manifest.get("workspace", {}).get("lints", {})
    for group, name in REQUIRED_LEVELS:
        level = lints.get(group, {}).get(name)
        if (level.get("level") if isinstance(level, dict) else level) != "forbid":
            out.append(Violation("seam.lints", "Cargo.toml", f'[workspace.lints.{group}] {name} must be "forbid"'))
    return out


@rule("seam.clippy-conf", "seam", append("crates/ng-record/clippy.toml", "\n"))
def one_clippy_conf(ws: Workspace) -> list[Violation]:
    found = {f for f in ws.files if pathlib.PurePosixPath(f).name in ("clippy.toml", ".clippy.toml")}
    for m in ws.members.values():
        for d in (pathlib.PurePosixPath(m.dir), *pathlib.PurePosixPath(m.dir).parents):
            found |= {(d / n).as_posix() for n in ("clippy.toml", ".clippy.toml") if (ws.root / d / n).exists()}
    return [
        Violation(
            "seam.clippy-conf",
            f,
            "clippy reads only the nearest clippy.toml, so this one drops the root bans; delete it",
        )
        for f in sorted(found - {"clippy.toml"})
    ]


@rule("seam.cargo-config", "seam", append(".cargo/config.toml", "[build]\nrustflags = []\n"))
def no_cargo_config(ws: Workspace) -> list[Violation]:
    found = {f for f in ws.files if re.fullmatch(r"(?:.*/)?\.cargo/config(?:\.toml)?", f)}
    places = (".cargo", *mutate_py().cargo_configs_in(ws.root))
    found |= {f"{d}/{n}" for d in places for n in ("config", "config.toml") if (ws.root / d / n).exists()}
    return [
        Violation(
            "seam.cargo-config", f, "a Cargo config can cap lints or swap rustc under every cargo call; delete it"
        )
        for f in sorted(found)
    ]


def _closing(code: tuple[Token, ...], opening: int) -> int:
    depth = 0
    for k in range(opening, len(code)):
        if code[k].value == "{":
            depth += 1
        elif code[k].value == "}":
            depth -= 1
            if depth == 0:
                return k
    return len(code) - 1


def _impl_target(head: tuple[Token, ...]) -> tuple[str, bool]:
    values = [t.value for t in head]
    start = 0
    if values[:1] == ["<"]:
        depth = 0
        for start, v in enumerate(values):
            depth += (v == "<") - (v == ">")
            if depth == 0:
                break
        start += 1
    rest = values[start:]
    if "where" in rest:
        rest = rest[: rest.index("where")]
    seal = False
    if "for" in rest:
        at = rest.index("for")
        seal = "Seal" in rest[:at]
        rest = rest[at + 1 :]
    path = rest[: rest.index("<")] if "<" in rest else rest
    return next((v for v in reversed(path) if v[:1].isalpha() or v[:1] == "_"), "?"), seal


def _opens_identity(body: tuple[Token, ...]) -> bool:
    for k in range(len(body) - 3):
        if body[k + 1].value != "::":
            continue
        if body[k].value == "Canonical" and body[k + 2].value == "new":
            return True
        constructor = body[k + 2].value in ("of_canonical", "for_record")
        if body[k].value == "Digest" and constructor and body[k + 3].value == "(":
            if k + 4 < len(body) and body[k + 4].kind != "literal":
                return True
    return False


def _signature_end(code: tuple[Token, ...], start: int) -> int:
    depth = 0
    for k in range(start, len(code)):
        v = code[k].value
        if v in ("(", "["):
            depth += 1
        elif v in (")", "]"):
            depth -= 1
        elif depth == 0 and v in ("{", ";"):
            return k
    return len(code)


def _is_test_fn(code: tuple[Token, ...], start: int) -> bool:
    k = start - 1
    while k >= 0:
        v = code[k].value
        if v in ("pub", "const", "async", "unsafe", "extern") or code[k].kind == "literal":
            k -= 1
        elif v == ")":
            depth = 1
            k -= 1
            while k >= 0 and depth > 0:
                depth += (code[k].value == ")") - (code[k].value == "(")
                k -= 1
        else:
            break
    while k >= 0 and code[k].value == "]":
        depth, close = 1, k
        k -= 1
        while k >= 0 and depth > 0:
            depth += (code[k].value == "]") - (code[k].value == "[")
            k -= 1
        if k < 0 or code[k].value != "#":
            break
        inner = [t.value for t in code[k + 2 : close]]
        if inner == ["test"] or inner[-2:] == ["::", "test"]:
            return True
        k -= 1
    return False


def seal_scopes(src: Source) -> list[tuple[str, tuple[Token, ...]]]:
    code, stem = src.code, pathlib.PurePosixPath(src.path).stem
    items: list[tuple[int, int, int, str, bool, bool]] = []
    for i, t in enumerate(code):
        if t.kind != "ident":
            continue
        an_impl = t.value == "impl"
        named_fn = t.value == "fn" and i + 1 < len(code) and code[i + 1].kind == "ident"
        if not (an_impl or named_fn):
            continue
        j = _signature_end(code, i + 1)
        if j == len(code) or code[j].value == ";":
            continue
        if an_impl:
            items.append((i, j, _closing(code, j), *_impl_target(code[i + 1 : j]), True))
        else:
            items.append((i, j, _closing(code, j), code[i + 1].value, False, False))
    out = []
    for start, opening, close, name, _, is_impl in items:
        if is_impl or _is_test_fn(code, start):
            continue
        around = [item for item in items if item[1] < start <= item[2]]
        owner = max(around, key=lambda item: item[1], default=None)
        impl = owner if owner is not None and owner[5] else None
        inner = [item for item in items if opening < item[0] <= close]
        own = tuple(
            code[k] for k in range(start, close + 1) if not any(item[0] <= k <= item[2] for item in inner)
        )
        if (impl is not None and impl[4] and name == "seal") or _opens_identity(own):
            out.append(("::".join([stem, *([impl[3]] if impl is not None else []), name]), own))
    return out


def _split_top(tokens: tuple[Token, ...] | list[Token], sep: str) -> list[list[Token]]:
    parts, cur, depth = [], [], 0
    for tok in tokens:
        if tok.value in ("(", "[", "{"):
            depth += 1
            cur.append(tok)
        elif tok.value in (")", "]", "}"):
            depth -= 1
            cur.append(tok)
        elif depth == 0 and tok.value == sep:
            parts.append(cur)
            cur = []
        else:
            cur.append(tok)
    if cur:
        parts.append(cur)
    return parts


def seal_holes(body: tuple[Token, ...]) -> list[tuple[int, str]]:
    out = []
    n = len(body)
    for k in range(n - 2):
        a, b, c = body[k], body[k + 1], body[k + 2]
        if a.value == "." and b.value == "." and c.value == "}":
            out.append((a.line, ".."))
        elif a.kind == "ident" and b.value == ":" and c.value == "_" and k + 3 < n:
            if body[k + 3].value in (",", "}"):
                out.append((a.line, a.value))
        elif a.kind == "ident" and a.value[:1].isupper() and b.value == "(":
            if k > 0 and body[k - 1].value in (".", "fn", "struct", "enum", "trait", "type"):
                continue
            depth, end = 0, None
            for j in range(k + 1, n):
                v = body[j].value
                if v in ("(", "[", "{"):
                    depth += 1
                elif v in (")", "]", "}"):
                    depth -= 1
                    if depth == 0:
                        end = j
                        break
            if end is None:
                continue
            for idx, arg in enumerate(_split_top(body[k + 2 : end], ",")):
                for branch in _split_top(arg, "|"):
                    i = 0
                    while i < len(branch) and branch[i].value in ("&", "mut", "ref"):
                        i += 1
                    core = branch[i:]
                    if len(core) == 1 and core[0].value == "_":
                        out.append((core[0].line, f"{a.value}.{idx}"))
                    elif len(core) == 2 and core[0].value == "." and core[1].value == ".":
                        out.append((core[0].line, ".."))
    return out


@rule(
    "seam.seal",
    "seam",
    edit("crates/ng-contract/src/body.rs", r"^            judged,$", "            judged: _,"),
    edit(
        "crates/ng-contract/src/law.rs",
        r"^            Where::MarkOn\(sites, landmark\) => \{\n                out\.number\(8\);\n                sites\.seal\(out\);",
        "            Where::MarkOn(_, landmark) => {\n                out.number(8);",
    ),
)
def seals_name_every_field(ws: Workspace) -> list[Violation]:
    """A destructure makes a new field E0027 until a seal names it, and `_` in a struct or tuple pattern drops it."""
    code, out = "seam.seal", []
    for m in sorted(ws.members.values(), key=lambda m: m.name):
        row = ws.registry.row(m.name)
        listed = {(s.item, s.field) for s in row.seal_skip} if row else set()
        seen: set[tuple[str, str]] = set()
        for src in m.sources:
            if not src.path.startswith(f"{m.dir}/src/"):
                continue
            for item, body in seal_scopes(src):
                for line, hole in seal_holes(body):
                    if hole == "..":
                        out.append(
                            Violation(code, f"{src.path}:{line}", f"`..` leaves fields out of {item}; name each one")
                        )
                        continue
                    seen.add((item, hole))
                    if (item, hole) not in listed:
                        dropped = f"`{hole}`" if "." in hole else f"`{hole}: _`"
                        out.append(
                            Violation(
                                code,
                                f"{src.path}:{line}",
                                f"{dropped} leaves a field out of {item}; seal it, move it out of what is sealed, "
                                f"or list it as a seal_skip of {m.name} in {PATHS} with its reason",
                            )
                        )
        out += [
            Violation(code, f"{item} {field} in {m.name}", "the seal_skip entry matches no field left out; drop it")
            for item, field in sorted(listed - seen)
        ]
    return out


MUST_FAIL_HEADER = "| Must-fail core or model | Rejected by |"


@dataclasses.dataclass(frozen=True)
class Doctest:
    path: str
    code: str
    text: str


@dataclasses.dataclass(frozen=True)
class MustFailRow:
    core: str
    mutants: tuple[str, ...]
    doctests: tuple[Doctest, ...]


def must_fail_rows(text: str) -> list[str]:
    lines = text.splitlines()
    heads = [i for i, line in enumerate(lines) if line.strip() == MUST_FAIL_HEADER]
    if len(heads) != 1:
        raise GateError(f"{CONTRACT}: expected one must-fail table headed {MUST_FAIL_HEADER!r}, found {len(heads)}")
    rows, i = [], heads[0] + 2
    while i < len(lines) and lines[i].startswith("|"):
        cells = [c.strip() for c in lines[i].strip().strip("|").split("|")]
        if len(cells) != 2 or not cells[0]:
            raise GateError(f"{CONTRACT}:{i + 1}: a must-fail row has two cells")
        rows.append(cells[0])
        i += 1
    return rows


def parse_must_fail(text: str) -> list[MustFailRow]:
    try:
        raw = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise GateError(f"{MUST_FAIL}: {e}") from None
    _table(raw, MUST_FAIL, {"row"})
    out = []
    for i, r in enumerate(raw["row"]):
        where = f"{MUST_FAIL}: row {i + 1}"
        _table(r, where, {"core"}, {"mutants", "doctests"})
        if not isinstance(r["core"], str) or not r["core"]:
            raise GateError(f"{where}: core is the row's first cell")
        doctests = []
        for j, d in enumerate(r.get("doctests", [])):
            d = _table(d, f"{where}: doctest {j + 1}", {"path", "code", "text"})
            if not all(isinstance(d[k], str) and d[k] for k in ("path", "code", "text")) or not re.fullmatch(
                r"E\d{4}", d["code"]
            ):
                raise GateError(f"{where}: doctest {j + 1}: a path, an error code such as E0599 and a line it holds")
            doctests.append(Doctest(d["path"], d["code"], d["text"]))
        out.append(MustFailRow(r["core"], _strings(r.get("mutants", []), f"{where}: mutants"), tuple(doctests)))
    return out


def mutant_tests(root: pathlib.Path) -> dict[str, str]:
    folder = root / MUTANTS
    if not folder.is_dir():
        raise GateError(f"{folder}: expected a directory of *.toml mutant tables")
    entries = sorted(folder.iterdir(), key=lambda child: child.name)
    if bad := [child.name for child in entries if child.is_symlink() or not child.is_file() or child.suffix != ".toml"]:
        raise GateError(f"{folder}: non-regular or non-TOML entries: {bad[:3]}")
    if not entries:
        raise GateError(f"{folder}: has no .toml file")
    out: dict[str, str] = {}
    for path in entries:
        table = _toml(path)
        for m in table.get("mutant", []):
            name = m["name"]
            if name in out:
                raise GateError(f"{path}: duplicate mutant row {name!r}")
            out[name] = m.get("test", table.get("test"))
    return out


def _attrs_before(code: tuple[Token, ...], k: int) -> list[list[str]]:
    out, j = [], k - 1
    while j >= 0 and _punct(code, j, "]"):
        depth, i = 0, j
        while i >= 0:
            depth += _punct(code, i, "]") - _punct(code, i, "[")
            if depth == 0:
                break
            i -= 1
        out.append([t.value for t in code[i + 1 : j]])
        j = i - 2
    return out


def declares_test(src: Source, name: str) -> bool:
    code = src.code
    return any(
        code[k].value == "fn" and code[k + 1].value == name and ["test"] in _attrs_before(code, k)
        for k in range(len(code) - 1)
    )


def missing_test(ws: Workspace, test: str) -> str | None:
    args = test.split()
    valued = {"-p", "--package", "--test"}
    crates = [b for a, b in zip(args, args[1:]) if a in ("-p", "--package")]
    targets = [b for a, b in zip(args, args[1:]) if a == "--test"]
    names = [a for k, a in enumerate(args) if not a.startswith("-") and (k == 0 or args[k - 1] not in valued)]
    if len(crates) != 1 or len(targets) + ("--lib" in args) != 1 or len(names) != 1:
        return "name one crate with -p, one target with --test or --lib, and one test"
    m = ws.members.get(crates[0])
    if m is None:
        return f"{crates[0]} is no workspace member"
    module, _, name = names[0].rpartition("::")
    if targets:
        target = next((t for t in m.targets if t.name == targets[0] and "test" in t.kinds), None)
        files = [_rel(ws.root, target.src)] if target else []
    elif module:
        top = module.split("::")[0]
        files = [f"{m.dir}/src/{top}.rs", f"{m.dir}/src/{top}/mod.rs"]
    else:
        files = [f"{m.dir}/src/lib.rs"]
    if not any(declares_test(s, name) for s in m.sources if s.path in files):
        return f"no #[test] fn {name} in {' or '.join(files) or f'a test target {targets[0]} of {m.name}'}"
    return None


def missing_doctest(ws: Workspace, d: Doctest) -> str | None:
    src = next((s for m in ws.members.values() for s in m.sources if s.path == d.path), None)
    if src is None:
        return "names no Rust source of a workspace member"
    held = [
        line
        for line, _, block, fences in src.docblocks
        if {"compile_fail", d.code} <= set(_fence_words(fences.split("\n")[0].lstrip("`~"))) and d.text in block
    ]
    if len(held) != 1:
        return f"{len(held)} compile_fail,{d.code} doctests hold {d.text!r}; quote a line only one of them holds"
    return None


@rule(
    "seam.must-fail",
    "seam",
    edit(CONTRACT, r"^(\| An orphan pool \|)", r"| A core no test builds | Nothing |\n\1"),
)
def must_fail_rows_are_paired(ws: Workspace) -> list[Violation]:
    code = "seam.must-fail"
    rows = must_fail_rows(_read(ws.root / CONTRACT))
    entries = parse_must_fail(_read(ws.root / MUST_FAIL))
    mutants = mutant_tests(ws.root)
    named = [e.core for e in entries]
    out = []
    for row in dict.fromkeys(rows):
        if (n := named.count(row)) != 1 or rows.count(row) != 1:
            what = "no [[row]]" if n == 0 else f"{n} [[row]] entries" if n > 1 else "a second row of the table"
            out.append(Violation(code, row, f"{what} of {MUST_FAIL} names it; give it one, naming what rejects it"))
    for e in entries:
        if e.core not in rows:
            out.append(Violation(code, e.core, f"names no row of the must-fail table in {CONTRACT}; copy its first cell"))
        if not e.mutants and not e.doctests:
            out.append(Violation(code, e.core, "names no mutant and no compile_fail doctest"))
        out += [Violation(code, name, f"names no [[mutant]] of {MUTANTS}") for name in e.mutants if name not in mutants]
    return out


@rule(
    "seam.must-fail-test",
    "seam",
    edit("crates/ng-validate/tests/replay.rs", r"^fn a_core_that_reads_the_host_clock_fails_pace\(", "fn renamed("),
)
def must_fail_tests_exist(ws: Workspace) -> list[Violation]:
    code, out = "seam.must-fail-test", []
    mutants = mutant_tests(ws.root)
    for e in parse_must_fail(_read(ws.root / MUST_FAIL)):
        for name in e.mutants:
            if (test := mutants.get(name)) and (why := missing_test(ws, test)):
                out.append(Violation(code, f"{name}: {test}", why))
        out += [
            Violation(code, f"{d.path} {d.code}", why) for d in e.doctests if (why := missing_doctest(ws, d))
        ]
    return out


def full_skip_entries() -> list[tuple[str, str]]:
    return [(row.name, s.test) for row in parse_registry(_read(ROOT / PATHS)).crates for s in row.full_skip]


def listed(text: str, where: str) -> collections.Counter[str]:
    names: collections.Counter[str] = collections.Counter()
    since: collections.Counter[str] = collections.Counter()
    binaries = 0
    for n, line in enumerate(text.split("\n"), 1):
        if m := re.fullmatch(r"(.+): (test|benchmark)", line):
            names[m[1]] += 1
            since[m[2]] += 1
        elif m := re.fullmatch(r"([0-9]+) tests?, ([0-9]+) benchmarks?", line):
            if [int(m[1]), int(m[2])] != [since["test"], since["benchmark"]]:
                raise GateError(f"{where}:{n}: {line!r} after {since['test']} tests and {since['benchmark']} benchmarks")
            since, binaries = collections.Counter(), binaries + 1
        elif re.fullmatch(r"all doctests ran in [0-9]+\.[0-9]+s; merged doctests compilation took [0-9]+\.[0-9]+s", line):
            continue  # rustdoc prints it on stdout after a crate whose doctests all merge
        elif line:
            raise GateError(f"{where}:{n}: {line!r} is no line of a test listing")
    if since or not binaries:
        raise GateError(f"{where}: a listing holds one binary at least, each closed by its count line")
    return names


def full_skips_left_out(
    entries: Sequence[tuple[str, str]],
    crates: Sequence[str],
    every: collections.Counter[str],
    skipped: collections.Counter[str],
    ignored: collections.Counter[str],
) -> list[Violation]:
    """Under `--exact`, a `--skip` takes every test whose whole name is the entry, in every binary of the call."""
    code, taken = "full-skips", every - skipped
    names = sorted({e for _, e in entries})
    out = [
        Violation(
            code,
            name,
            f"{which} lists it {listing[name]} time(s) and the listing of every test {every[name]}; the three "
            "listings must agree",
        )
        for which, listing in (("the skip's listing", skipped), ("the ignored listing", ignored))
        for name in sorted(listing - every)
    ]
    for crate, e in entries:
        if crate not in crates:
            if not taken[e]:
                continue
            fix = (
                f"this run lists no test of {crate}, yet the skip takes {taken[e]} listed test(s) of this whole name; "
                "rename it"
            )
        elif taken[e] == 0:
            fix = "the skip takes no listed test; an entry is a test's whole name as --list prints it"
        elif taken[e] > 1:
            fix = f"the skip takes {taken[e]} tests of this whole name; rename all but the entry's own"
        elif not ignored[e]:
            fix = (
                "the skip takes a test that is not ignored, and only an ignored test is the full run's alone to "
                "leave out"
            )
        elif ignored[e] > 1:
            fix = f"the ignored listing holds {ignored[e]} tests of this whole name; rename all but the entry's own"
        else:
            continue
        out.append(Violation(code, e, fix))
    out += [
        Violation(code, name, "the skip takes it and no entry names it") for name in sorted(taken) if name not in names
    ]
    out += [
        Violation(
            code,
            name,
            f"still runs after the skip and ends in the entry `{e}`; rename it, or keep its file out of another test "
            "file's mod",
        )
        for name in sorted(skipped)
        for e in names
        if name.endswith(f"::{e}")
    ]
    return out


def full_skips(every: str, skipped: str, ignored: str, crates: Sequence[str]) -> int:
    lists = [listed(_read(pathlib.Path(p), newline=""), p) for p in (every, skipped, ignored)]
    entries = full_skip_entries()
    if found := full_skips_left_out(entries, crates, *lists):
        raise Violations(found)
    taken = lists[0] - lists[1]
    unlisted = ", ".join(f"{e} ({crate})" for crate, e in entries if crate not in crates)
    print(
        f"10-rust: the skip leaves out {taken.total()} of {lists[0].total()} listed tests, each an entry's ignored "
        f"test: {', '.join(sorted(taken)) or 'none'}"
        + (f"; entries whose crate this run does not list: {unlisted}" if unlisted else "")
    )
    return 0


PROBE_COPY = (
    "Cargo.toml",
    "Cargo.lock",
    "clippy.toml",
    "rustfmt.toml",
    "rust-toolchain.toml",
    PATHS,
    CONTRACT,
    MUST_FAIL,
)


def _copy(ws: Workspace, dest: pathlib.Path) -> None:
    for f in sorted(set(PROBE_COPY) | {f for f in ws.files if f.startswith(("crates/", f"{MUTANTS}/"))}):
        if os.path.lexists(ws.root / f):
            (dest / f).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ws.root / f, dest / f, follow_symlinks=False)
    (dest / STEPS).mkdir(parents=True, exist_ok=True)
    for s in ws.steps:
        (dest / STEPS / f"{s}.sh").touch()


def run_probes(ws: Workspace, tree_passes: bool) -> tuple[list[Violation], int]:
    out, bites = [], 0
    with tempfile.TemporaryDirectory(prefix="gate-probes-") as tmp:
        clean = pathlib.Path(tmp) / "clean/ws"
        _copy(ws, clean)
        try:
            copy_ws = load(clean)
        except GateError as e:
            return [
                Violation("probe", "the copy of the tree", f"does not load, so no probe ran: {str(e).splitlines()[0]}")
            ], 0
        if tree_passes:
            out += [
                Violation("probe", "the unmutated copy", f"fails {v}")
                for v in check(copy_ws, "registration") + check(copy_ws, "seam")
            ]
        for r in RULES:
            for idx, probe in enumerate(r.probes):
                root = pathlib.Path(tmp) / f"{r.code}-{idx}" / "ws"
                _copy(ws, root)
                try:
                    probe.apply(root)
                    fired = any(v.code == r.code for v in r.check(load(root)))
                except GateError as e:
                    out.append(Violation("probe", r.code, f"{probe.describe}: the mutated copy does not load: {e}"))
                    continue
                if fired:
                    bites += 1
                else:
                    out.append(Violation("probe", r.code, f"{probe.describe}: the rule does not fire on it"))
    return out, bites


@dataclasses.dataclass(frozen=True)
class Plan:
    mode: Mode
    scope: Scope
    base: str | None
    reason: str
    crates: tuple[str, ...]
    smoke: tuple[str, ...]
    steps: tuple[str, ...]
    first: tuple[str, ...] = ()
    rest: tuple[str, ...] = ()

    def lines(self) -> str:
        return "\n".join(
            [
                f"mode={self.mode}",
                f"scope={self.scope}",
                f"base={self.base or '-'}",
                f"reason={self.reason}",
                f"crates={' '.join(self.crates)}",
                f"smoke={' '.join(self.smoke)}",
                f"first={' '.join(self.first)}",
                f"rest={' '.join(self.rest)}",
                f"steps={' '.join(self.steps)}",
            ]
        )


Modes = tuple[str | None, str | None]


def everything(ws: Workspace, mode: Mode, base: str | None, reason: str) -> Plan:
    smoke = () if mode == "changed" else tuple(f"{r.name}:{t}" for r in ws.registry.crates for t in r.smoke)
    return Plan(mode, "everything", base, reason, tuple(sorted(ws.members)), smoke, tuple(sorted(ws.steps)))


def reverse_closure(ws: Workspace, crates: set[str]) -> set[str]:
    dependents: dict[str, set[str]] = {}
    for m in ws.members.values():
        for d in m.deps:
            if d.member:
                dependents.setdefault(d.member, set()).add(m.name)
    seen, todo = set(crates), list(crates)
    while todo:
        for user in dependents.get(todo.pop(), ()):
            if user not in seen:
                seen.add(user)
                todo.append(user)
    return seen


def plan_changes(ws: Workspace, mode: Mode, base: str | None, changes: Mapping[str, Modes]) -> Plan:
    if not changes:
        return everything(ws, mode, base, "no change against the base")
    owners: set[str] = set()
    steps = set(ws.registry.always)
    docs_only = True
    for path in sorted(changes):
        r = ws.registry.rule_for(path)
        if r is None:
            return everything(ws, mode, base, f"{path}: no rule in {PATHS}")
        if r.run == "everything":
            return everything(ws, mode, base, f"{path}: runs everything")
        if r.docs_only and any(m != REGULAR for m in changes[path] if m is not None):
            return everything(ws, mode, base, f"{path}: a docs-only path that is not a regular file")
        docs_only &= r.docs_only
        if r.run == "crate":
            owner = ws.owner(path)
            if owner is None:
                return everything(ws, mode, base, f"{path}: no member owns it")
            owners.add(owner)
        else:
            steps |= set(r.run)
    crates = reverse_closure(ws, owners) if mode == "merge" else owners
    if crates:
        steps |= set(ws.registry.crate_steps)
    smoke = tuple(f"{r.name}:{t}" for r in ws.registry.crates for t in r.smoke) if mode == "merge" and crates else ()
    shown = sorted(changes)
    reason = (
        shown[0]
        if len(shown) == 1
        else f"{len(shown)} changed paths: {' '.join(shown[:3])}" + (" ..." if len(shown) > 3 else "")
    )
    return Plan(
        mode, "docs-only" if docs_only else "affected", base, reason, tuple(sorted(crates)), smoke, tuple(sorted(steps))
    )


def split_tests(ws: Workspace, p: Plan, changes: Mapping[str, Modes]) -> Plan:
    """`--test NAME` runs NAME in every planned crate that has one."""
    if p.mode != "merge":
        return p
    members = [ws.members[c] for c in p.crates]
    tests = [t for m in members for t in m.targets if t.kinds == {"test"}]

    def edited(t: Target) -> bool:
        src = _rel(ws.root, t.src)
        home = posixpath.dirname(src) + "/" if posixpath.basename(src) == "main.rs" else None
        return any(path == src or (home is not None and path.startswith(home)) for path in changes)

    first = {t.name for t in tests if edited(t)}
    splittable = all(
        any(t.kinds == {"lib"} for t in m.targets)
        and all(t.test and (t.kinds == {"test"} or (t.kinds == {"lib"} and t.doctest)) for t in m.targets)
        for m in members
    )
    if not first or not splittable:
        return p
    return dataclasses.replace(p, first=tuple(sorted(first)), rest=tuple(sorted({t.name for t in tests} - first)))


def resolve_base(root: pathlib.Path, arg: str | None) -> tuple[str | None, str]:
    if arg is not None:
        if (sha := git(root, "rev-parse", "--verify", "--quiet", f"{arg}^{{commit}}")) is None:
            raise GateError(f"--base {arg}: not a commit")
        return sha, f"--base {arg}"
    main = git(root, "rev-parse", "--verify", "--quiet", "refs/remotes/origin/main^{commit}")
    if main is None:
        return None, "no base: refs/remotes/origin/main is absent"
    base = git(root, "merge-base", "HEAD", main)
    if base is None:
        return None, "no base: HEAD shares no history with origin/main"
    if base == git(root, "rev-parse", "HEAD"):
        parents = (git(root, "rev-list", "--parents", "-n", "1", "HEAD") or "").split()[1:]
        if len(parents) > 1:
            return parents[0], "HEAD is a merge already on origin/main; base HEAD^1"
        return None, "no base: HEAD is already on origin/main"
    return base, "merge-base with origin/main"


def _lstat_mode(path: pathlib.Path) -> str:
    st = os.lstat(path)
    if stat.S_ISLNK(st.st_mode):
        return "120000"
    if stat.S_ISREG(st.st_mode):
        return "100755" if st.st_mode & 0o111 else REGULAR
    return "040000"


def changed_paths(root: pathlib.Path, base: str) -> dict[str, Modes]:
    out: dict[str, Modes] = {}
    raw = _git_z(root, "diff", "--raw", "-z", "--no-renames", base)
    for meta, path in zip(raw[::2], raw[1::2], strict=True):
        old, new = meta.lstrip(":").split()[:2]
        out[path] = (None if old == "000000" else old, None if new == "000000" else new)
    for path in _git_z(root, "ls-files", "-z", "--others", "--exclude-standard"):
        out[path.rstrip("/")] = (None, _lstat_mode(root / path))
    return out


def plan(ws: Workspace, mode: Mode, base_arg: str | None) -> Plan:
    if found := check(ws, "registration"):
        raise Violations(found)
    if mode == "full":
        return everything(ws, mode, None, "the full run covers everything")
    base, why = resolve_base(ws.root, base_arg)
    if base is None:
        return everything(ws, mode, None, why)
    changes = changed_paths(ws.root, base)
    return split_tests(ws, plan_changes(ws, mode, base, changes), changes)


@dataclasses.dataclass(frozen=True)
class PlanCase:
    mode: Mode
    path: str
    scope: Scope
    crates: frozenset[str] | None = None
    reaches: frozenset[str] = frozenset()
    steps: frozenset[str] = frozenset()
    forbids: frozenset[str] = frozenset()
    modes: Modes = (REGULAR, REGULAR)
    first: tuple[str, ...] = ()


RECORD_USERS = frozenset({"ng-record", "ng-observe", "ng-validate"})
PLAN_CASES = (
    PlanCase("merge", "docs/srs.md", "docs-only", frozenset(), steps=frozenset({"10-docs"})),
    PlanCase("merge", ".scratch/foundation/map.md", "docs-only", frozenset(), steps=frozenset({"30-data"})),
    PlanCase("merge", "data/closure.jsonl", "affected", frozenset(), steps=frozenset({"30-data"})),
    PlanCase("merge", "clinical-workspace/src/chart.ts", "affected", frozenset(), steps=frozenset({"50-workspace"})),
    PlanCase(
        "merge",
        "tools/generative-physiology/gp.py",
        "affected",
        frozenset(),
        steps=frozenset({"10-docs", "10-rust"}),
        forbids=frozenset({"40-mutants"}),
    ),
    PlanCase(
        "merge",
        "tools/generative-physiology/driver/src/main.rs",
        "affected",
        frozenset(),
        steps=frozenset({"10-docs", "10-rust"}),
        forbids=frozenset({"40-mutants"}),
    ),
    PlanCase(
        "merge",
        "tools/generative-physiology/notes.md",
        "affected",
        frozenset(),
        steps=frozenset({"10-docs", "10-rust"}),
        forbids=frozenset({"40-mutants"}),
    ),
    PlanCase("merge", "tools/generative-physiology/.cargo/config.toml", "everything"),
    PlanCase("merge", "tools/generative-physiology/driver/clippy.toml", "everything"),
    PlanCase(
        "merge",
        "tools/bench/run.py",
        "affected",
        frozenset(),
        steps=frozenset({"10-docs", "10-rust"}),
        forbids=frozenset({"40-mutants"}),
    ),
    PlanCase(
        "merge",
        "tools/bench/src/main.rs",
        "affected",
        frozenset(),
        steps=frozenset({"10-docs", "10-rust"}),
        forbids=frozenset({"40-mutants"}),
    ),
    PlanCase("merge", "tools/bench/.cargo/config.toml", "everything"),
    PlanCase("merge", "tools/bench/clippy.toml", "everything"),
    PlanCase(
        "merge",
        "tools/gate/mutants.d/body-13a.toml",
        "affected",
        frozenset(),
        steps=frozenset({"05-seam", "10-docs", "40-mutants"}),
        forbids=frozenset({"10-rust", "15-f64", "20-sketch", "30-data", "50-workspace"}),
    ),
    PlanCase("merge", "tools/gate/mutants.d/nested/row.toml", "everything"),
    PlanCase("merge", "tools/gate/mutants.d/extra.py", "everything"),
    PlanCase("merge", "tools/gate/mutants.d/.cargo/config.toml", "everything"),
    PlanCase("merge", "tools/gate/must-fail.toml", "everything"),
    PlanCase("merge", "AGENTS.md", "docs-only", frozenset(), steps=frozenset({"10-docs"})),
    PlanCase("merge", ".agents/skills/verify-nightingale/SKILL.md", "docs-only", frozenset(), steps=frozenset({"10-docs"})),
    PlanCase("merge", ".agents/skills/verify-nightingale/SKILL.md", "everything", modes=(REGULAR, "100755")),
    PlanCase("merge", ".agents/skills/verify-nightingale/prove.sh", "everything"),
    PlanCase(
        "merge",
        ".agents/skills/verify-clinical-workspace/walk.sh",
        "affected",
        frozenset(),
        steps=frozenset({"10-docs", "50-workspace"}),
    ),
    PlanCase("merge", CONTRACT, "docs-only", frozenset(), steps=frozenset({"05-seam", "10-docs", "20-sketch"})),
    PlanCase(
        "merge", "docs/atlas/coupling-map.md", "docs-only", frozenset(), steps=frozenset({"10-docs", "20-sketch"})
    ),
    PlanCase("merge", "crates/ng-record/src/lib.rs", "affected", RECORD_USERS),
    PlanCase("changed", "crates/ng-record/src/lib.rs", "affected", frozenset({"ng-record"})),
    PlanCase("merge", "crates/ng-contract/src/lib.rs", "affected", reaches=RECORD_USERS | {"ng-contract"}),
    PlanCase(
        "merge", "crates/ng-validate/tests/window.rs", "affected", reaches=frozenset({"ng-validate"}), first=("window",)
    ),
    PlanCase("changed", "crates/ng-validate/tests/window.rs", "affected", frozenset({"ng-validate"})),
    PlanCase("merge", "crates/ng-validate/tests/replay_cores/mod.rs", "affected", reaches=frozenset({"ng-validate"})),
    PlanCase("merge", "crates/ng-contract/src/catalog.rs", "everything"),
    PlanCase("merge", "crates/ng-contract/src/system.rs", "everything"),
    PlanCase("merge", "Cargo.lock", "everything"),
    PlanCase("merge", "tools/verify", "everything"),
    PlanCase("merge", "notes.txt", "everything"),
    PlanCase("merge", "docs/srs.md", "everything", modes=(REGULAR, "100755")),
    PlanCase("merge", "AGENTS.md", "everything", modes=(REGULAR, "120000")),
)


def plan_cases(ws: Workspace) -> list[Violation]:
    out = []
    for c in PLAN_CASES:
        changes = {c.path: c.modes}
        p = split_tests(ws, plan_changes(ws, c.mode, "base", changes), changes)
        subject = f"{c.mode} {c.path}" + ("" if c.modes == (REGULAR, REGULAR) else f" ({c.modes[1]})")
        crates, steps = set(p.crates), set(p.steps)
        exact = set(ws.members) if c.scope == "everything" else c.crates
        if p.scope != c.scope:
            out.append(Violation("plan", subject, f"scope {p.scope}, the run semantics say {c.scope}"))
        if exact is not None and crates != exact:
            got, want = " ".join(sorted(crates)) or "none", " ".join(sorted(exact)) or "none"
            out.append(Violation("plan", subject, f"crates {got}, expected {want}"))
        if missing := c.reaches - crates:
            out.append(Violation("plan", subject, f"does not reach {' '.join(sorted(missing))}"))
        if missing := (ws.steps if c.scope == "everything" else c.steps) - steps:
            out.append(Violation("plan", subject, f"does not select {' '.join(sorted(missing))}"))
        if forbidden := c.forbids & steps:
            out.append(Violation("plan", subject, f"selects {' '.join(sorted(forbidden))}"))
        if c.scope == "docs-only" and steps & set(ws.registry.crate_steps) - c.steps:
            out.append(Violation("plan", subject, "a docs-only plan selects a crate step"))
        if p.first != c.first:
            got, want = " ".join(p.first) or "none", " ".join(c.first) or "none"
            out.append(Violation("plan", subject, f"first {got}, expected {want}"))
        tests = {t.name for n in p.crates for t in ws.members[n].targets if t.kinds == {"test"}}
        if p.rest != (tuple(sorted(tests - set(c.first))) if c.first else ()):
            want = "every other test target of the planned crates" if c.first else "none"
            out.append(Violation("plan", subject, f"rest {' '.join(p.rest) or 'none'}, expected {want}"))
    combined = {
        "crates/ng-validate/tests/window.rs": (REGULAR, REGULAR),
        "tools/gate/mutants.d/body-13a.toml": (REGULAR, REGULAR),
    }
    cp = split_tests(ws, plan_changes(ws, "merge", "base", combined), combined)
    if cp.scope != "affected" or set(cp.crates) != {"ng-validate"} or cp.first != ("window",):
        out.append(
            Violation(
                "plan",
                "merge crate + mutants.d",
                f"got scope={cp.scope} crates={cp.crates} first={cp.first}; expected affected ng-validate first=window",
            )
        )
    if forbidden := {"20-sketch", "30-data", "50-workspace"} & set(cp.steps):
        out.append(Violation("plan", "merge crate + mutants.d", f"selects {' '.join(sorted(forbidden))}"))
    return out


HOST, INCLUDE, CFG = frozenset({"seam.host"}), frozenset({"seam.include"}), frozenset({"seam.cfg"})
SCAN_CASES: tuple[tuple[str, frozenset[str]], ...] = (
    ("use std::fs;", HOST),
    ("// std::fs\n/* std /* nested */ std::fs */\nfn f() {}", frozenset()),
    ('const S: &str = "std::fs \\" std";', frozenset()),
    ('const S: &str = r#"std::fs " std"#;', frozenset()),
    ('const B: &[u8] = br##"std"##;', frozenset()),
    ("fn f<'a>(x: &'a str) -> char { 'a' }", frozenset()),
    ("const Q: char = '\\''; const S: &str = \"std\";", frozenset()),
    ('const C: u8 = b\'"\'; const S: &str = "std";', frozenset()),
    ("fn f() { let r#std = 1; }", HOST),
    ("use core::env as e;", HOST),
    ("use core::sync as s; fn f() -> usize { s::atomic::AtomicUsize::new(0).into_inner() }", HOST),
    ('macro_rules! r { ($r:ident) => { $r::fs::read("x") }; }\nfn f() { let _ = r!(std); }', HOST),
    ("thread_local! { static X: u8 = 0; }", HOST),
    ('fn f() -> bool { is_x86_feature_detected!("avx") }', HOST),
    ('/// ```\n/// std::fs::read("x").unwrap();\n/// ```\npub fn f() {}', HOST),
    ("/// ```no_run\n/// # use std::fs;\n/// ```\npub fn f() {}", HOST),
    ("/// ```text\n/// std::fs\n/// ```\npub fn f() {}", frozenset()),
    ('/// ```editionfoo\n/// std::fs::read("x");\n/// ```\npub fn f() {}', HOST),
    ('/// ```rust2021\n/// std::fs::read("x");\n/// ```\npub fn f() {}', HOST),
    ('#[doc = "```\\nstd::fs::read(\\"x\\");\\n```"]\npub fn f() {}', HOST),
    ('//! Text.\n//!\n//!     let _ = std::fs::read("x");\npub fn f() {}', HOST),
    ('/// Text.\n///     std::fs::read("x");\npub fn f() {}', frozenset()),
    ('///     std::fs::read("x");\npub fn f() {}', frozenset()),
    ('/**\n * Text.\n *\n *     std::fs::read("x");\n */\npub fn f() {}', HOST),
    ('#[doc = "Text.\\n\\n    std::fs::read(\\"x\\");"]\npub fn f() {}', HOST),
    ('const S: &str = include_str!("x");', INCLUDE),
    ("use core::include_str as i;", INCLUDE),
    ('#[cfg_attr(test, path = "x.rs")]\nmod x;', INCLUDE),
    ('/// ```\n/// #[path = "../x.rs"] mod external;\n/// ```\npub fn f() {}', INCLUDE),
    ('/// ```\n/// # #[path = "../x.rs"]\n/// # mod external;\n/// ```\npub fn f() {}', INCLUDE),
    ('/// ```\n/// #[cfg_attr(all(), path = "../x.rs")] mod external;\n/// ```\npub fn f() {}', INCLUDE),
    ('#[doc = "```\\n#[path = \\"../x.rs\\"] mod external;\\n```"]\npub fn f() {}', INCLUDE),
    ('/// ```text\n/// #[path = "../x.rs"] mod external;\n/// ```\npub fn f() {}', frozenset()),
    ('fn f() { expect_test::expect_file!["../../../docs/x.txt"].assert_eq(""); }', INCLUDE),
    ('fn f() { expect_file!["/tmp/x.txt"].assert_eq(""); }', INCLUDE),
    ('fn f() { expect_file![r"..\\..\\..\\x.txt"].assert_eq(""); }', INCLUDE),
    ("fn f() { expect_file![P].assert_eq(\"\"); }", INCLUDE),
    ("use expect_test::expect_file as e;", INCLUDE),
    ('/// ```\n/// expect_test::expect_file!["x.txt"];\n/// ```\npub fn f() {}', INCLUDE),
    ('fn f() { expect_file!["../tests/x.txt"].assert_eq(""); }', frozenset()),
    ("#[cfg(test)]\nmod t {}\n#[cfg(not(test))]\nfn f() {}\n#[cfg_attr(test, derive(Debug))]\nstruct S;", frozenset()),
    ('#[cfg(feature = "x")]\nfn f() {}', CFG),
    ("#[cfg_attr(test, cfg(any()))]\nfn f() {}", CFG),
    ("fn f() -> bool { cfg!(debug_assertions) }", CFG),
)


def scan_cases() -> list[Violation]:
    out = []
    for text, want in SCAN_CASES:
        src = parse_source("crates/ng-case/src/case.rs", text)
        got = {
            code
            for code, hits in (
                ("seam.host", host_hits(src)),
                ("seam.include", include_hits(src, "crates/ng-case")),
                ("seam.cfg", cfg_hits(src)),
            )
            if hits
        }
        if got != want:
            out.append(
                Violation(
                    "scan",
                    repr(text[:50]),
                    f"found {sorted(got) or 'nothing'}, the rules say {sorted(want) or 'nothing'}",
                )
            )
    return out


SEAL_CASES: tuple[tuple[str, frozenset[str]], ...] = (
    (
        "impl Seal for T { fn seal(&self, out: &mut Canonical) { let Self { a, b: _ } = self; a.seal(out); } }",
        frozenset({"case::T::seal b"}),
    ),
    (
        'impl T { fn digest(&self) -> D { let Self { a, .. } = self; let o = Canonical::new("t"); o.digest() } }',
        frozenset({"case::T::digest .."}),
    ),
    (
        "impl<K: P> Q<K> where for<'a> K: R<'a> { fn hash(&self) -> H { let Self { kind: _, x } = self; "
        'Canonical::new("q"); } }',
        frozenset({"case::Q::hash kind"}),
    ),
    (
        "impl S { fn case(&self) -> D { let Self { a, b: _ } = self; Digest::of_canonical(&bytes) } }",
        frozenset({"case::S::case b"}),
    ),
    (
        "impl S { fn case(&self) -> D { let Self { a, b: _ } = self; Digest::for_record(&bytes, hash) } }",
        frozenset({"case::S::case b"}),
    ),
    ('fn tag(d: D) -> Digest { let D { key: _, v } = d; Digest::for_record(b"tag", hash) }', frozenset()),
    ('fn digest(&self) -> D { let o = Canonical::new("t"); let x = T { a, ..base }; o.digest() }', frozenset()),
    ("fn copy(d: D) -> S { let D { key: _, value } = d; S { value } }", frozenset()),
    (
        "struct F { read: fn(&R) -> bool }\nimpl Seal for G { fn seal(&self, out: &mut Canonical) { "
        "let Self { a: _ } = self; } }",
        frozenset({"case::G::seal a"}),
    ),
    (
        'fn digest(t: &T, salt: &[u8; 32]) -> D { let T { a, .. } = t; let o = Canonical::new("t"); o.digest() }',
        frozenset({"case::digest .."}),
    ),
    (
        'fn digest(T { a, b: _ }: T) -> D { let o = Canonical::new("t"); a.seal(&mut o); o.digest() }',
        frozenset({"case::digest b"}),
    ),
    (
        "fn make() -> impl Seal { struct L { a: u64, b: u64 } impl Seal for L { fn seal(&self, out: &mut Canonical) "
        "{ let Self { a, b: _ } = self; } } L { a: 1, b: 2 } }",
        frozenset({"case::L::seal b"}),
    ),
    (
        'fn read(t: &T) -> (u64, D) { fn tag() -> D { Canonical::new("t").digest() } '
        "let T { a, .. } = t; (*a, tag()) }",
        frozenset(),
    ),
    ('fn digest(&self) -> impl Sized { let Self { a: _ } = self; Canonical::new("t") }', frozenset({"case::digest a"})),
    ('fn tag(d: D) -> Digest { let D { key: _, v } = d; Digest::of_canonical(b"tag") }', frozenset()),
    ("impl R { fn seal(&mut self, d: D) { let D { a: _, b } = d; self.b = b; } }", frozenset()),
    (
        "fn outer() -> u8 { fn inner(d: D) -> Digest { let D { k: _, v } = d; Digest::of_canonical(&v) } 0 }",
        frozenset({"case::inner k"}),
    ),
    (
        "impl Seal for Where { fn seal(&self, out: &mut Canonical) { match *self { "
        "Where::Mark(landmark) | Where::MarkOn(_, landmark) => out.number(landmark as u64) } } }",
        frozenset({"case::Where::seal MarkOn.0"}),
    ),
    (
        "impl Seal for Where { fn seal(&self, out: &mut Canonical) { match *self { "
        "Where::MarkOn(set, _) => set.seal(out) } } }",
        frozenset({"case::Where::seal MarkOn.1"}),
    ),
    (
        "impl Seal for Where { fn seal(&self, out: &mut Canonical) { match *self { "
        "Where::MarkOn(..) => out.number(8) } } }",
        frozenset({"case::Where::seal .."}),
    ),
    (
        "impl Seal for Where { fn seal(&self, out: &mut Canonical) { match *self { "
        "Where::DownIn(_) => out.number(7) } } }",
        frozenset({"case::Where::seal DownIn.0"}),
    ),
    (
        "impl Seal for Pair { fn seal(&self, out: &mut Canonical) { let Self(a, _) = self; a.seal(out); } }",
        frozenset({"case::Pair::seal Self.1"}),
    ),
    (
        "impl Seal for T { fn seal(&self, out: &mut Canonical) { if let Op::Input(Input::Read(_, Where::DownIn(set))) = self { set.seal(out); } } }",
        frozenset({"case::T::seal Read.0"}),
    ),
    (
        "#[test]\nfn check() { let mut o = Canonical::new(\"t\"); if let Op::Input(Input::Read(_, x)) = op { x.seal(&mut o); } }",
        frozenset(),
    ),
    (
        "impl Seal for T { fn seal(&self, out: &mut Canonical) { let _ = (a, b); match x { Some((u, _)) => u.seal(out), _ => {} } } }",
        frozenset(),
    ),
)


def seal_cases() -> list[Violation]:
    out = []
    for text, want in SEAL_CASES:
        src = parse_source("crates/ng-case/src/case.rs", text)
        got = frozenset(f"{item} {hole}" for item, body in seal_scopes(src) for _, hole in seal_holes(body))
        if got != want:
            out.append(
                Violation(
                    "scan",
                    repr(text[:50]),
                    f"found {sorted(got) or 'nothing'}, the seal rule says {sorted(want) or 'nothing'}",
                )
            )
    return out


def _key(t: Token) -> tuple[str, str, bool]:
    return t.kind, t.written or t.value, t.joint


def _first_moved(was: list[Token] | tuple[Token, ...], now: list[Token] | tuple[Token, ...]) -> tuple[int, str] | None:
    for a, b in zip(was, now):
        if _key(a)[:2] != _key(b)[:2]:
            return b.line, f"`{_key(a)[1][:40]}` became `{_key(b)[1][:40]}`"
        if a.joint != b.joint:
            return b.line, f"the spacing after `{_key(b)[1][:40]}` changed"
    if len(now) > len(was):
        return now[len(was)].line, f"`{_key(now[len(was)])[1][:40]}` added"
    if len(was) > len(now):
        return (now[-1].line if now else 1), f"`{_key(was[len(now)])[1][:40]}` removed"
    return None


def _compiled(line: str) -> str:
    """rustdoc compiles a hidden `# ` line without its mark, a lone `#` as nothing, and `##` as `#`."""
    trimmed = line.strip()
    if trimmed.startswith("##"):
        return trimmed[1:]
    return trimmed[2:] if trimmed.startswith("# ") or trimmed == "#" else line


def _doctest_code(block: tuple[int, int, str, str]) -> list[Token] | str:
    code = "\n".join(_compiled(line) for line in block[2].split("\n"))
    try:
        return lex(code, block[1])[0]
    except LexError:
        return code


def comment_changes(was: Source, now: Source) -> list[tuple[str, int, str]]:
    out = []
    if moved := _first_moved(was.code, now.code):
        out.append(("code token", *moved))
    pairs = list(zip(was.docblocks, now.docblocks))
    if len(was.docblocks) != len(now.docblocks):
        line = next((b[0] for a, b in pairs if a[2:] != b[2:]), now.docblocks[-1][0] if now.docblocks else 1)
        return out + [("doctests", line, f"{len(was.docblocks)} doctests became {len(now.docblocks)}")]
    if fence := next(((b[0], f"{a[3]!r} became {b[3]!r}") for a, b in pairs if a[3] != b[3]), None):
        out.append(("doctest fence", *fence))
    for a, b in pairs:
        x, y = _doctest_code(a), _doctest_code(b)
        if isinstance(x, list) and isinstance(y, list):
            moved = _first_moved(x, y)
        else:
            moved = None if x == y else (b[0], "changed, and it does not lex, so its text was compared")
        if moved:
            out.append(("doctest code", *moved))
            break
    return out


MOVED_CODE, MOVED_DOCTEST, MOVED_FENCE, MOVED_COUNT = (
    frozenset({"code token"}),
    frozenset({"doctest code"}),
    frozenset({"doctest fence"}),
    frozenset({"doctests"}),
)
COMMENT_CASES: tuple[tuple[str, str, frozenset[str]], ...] = (
    ("// why\nfn f() {}", "// another why\nfn f() {}", frozenset()),
    ("/* a /* nested */ */ fn f() {}", "fn f() {}", frozenset()),
    ("/// Doc.\npub fn f() {}", "pub fn f() {}", frozenset()),
    ("fn f() { let x = 1; }", "fn f() {\n    let x = 1;\n}", frozenset()),
    (
        "/// ```\n/// // a\n/// let x = 1;\n/// ```\npub fn f() {}",
        "/// ```\n/// let x = 1;\n/// ```\npub fn f() {}",
        frozenset(),
    ),
    ("fn f() -> u8 { 1 }", "fn f() -> u8 { 2 }", MOVED_CODE),
    ('const S: &str = "// a";', 'const S: &str = "// b";', MOVED_CODE),
    ('fn f() -> usize { "a".len() }', 'fn f() -> usize { b"a".len() }', MOVED_CODE),
    ('fn f() -> usize { "\\n".len() }', 'fn f() -> usize { r"\\n".len() }', MOVED_CODE),
    ('#[doc = "a"]\npub fn f() {}', '#[doc = "b"]\npub fn f() {}', MOVED_CODE),
    (
        '/// ```compile_fail,E0308\n/// let _: u8 = "x";\n/// ```\npub fn f() {}',
        '/// ```compile_fail,E0277\n/// let _: u8 = "x";\n/// ```\npub fn f() {}',
        MOVED_FENCE,
    ),
    (
        "/// ```\n/// let x = 1;\n/// ```\npub fn f() {}",
        "/// ```\n/// let x = 2;\n/// ```\npub fn f() {}",
        MOVED_DOCTEST,
    ),
    (
        "/// Doc.\n///\n/// ```\n/// let x = 1;\n/// ```\npub fn f() {}",
        "/// Doc.\npub fn f() {}",
        MOVED_COUNT,
    ),
    (
        "/// ```\n/// let x = 1;\n/// ```\npub fn f() {}",
        "/// ```text\n/// let x = 1;\n/// ```\npub fn f() {}",
        MOVED_COUNT,
    ),
    ("fn f(a: bool, b: bool) -> bool { a && b }", "fn f(a: bool, b: bool) -> bool { a & &b }", MOVED_CODE),
    ("fn f() { x.iter().map(g); }", "fn f() {\n    x.iter()\n        .map(g);\n}", frozenset()),
    ('fn f() { m!("a"tag); }', 'fn f() { m!("a" tag); }', MOVED_CODE),
    ('fn f() { m!("a"℘); }', 'fn f() { m!("a" ℘); }', MOVED_CODE),
    ("fn f() { m!('r#foo); }", "fn f() { m!('r #foo); }", MOVED_CODE),
    ("/// ```\n/// #x\n/// ```\npub fn f() {}", "/// ```\n/// # x\n/// ```\npub fn f() {}", MOVED_DOCTEST),
    (
        "/// ```\n/// # // why\n/// let x = 1;\n/// ```\npub fn f() {}",
        "/// ```\n/// let x = 1;\n/// ```\npub fn f() {}",
        frozenset(),
    ),
    (
        "/**\n```\nlet b = &1;\nlet r =\n*b;\n```\n*/\npub fn f() {}",
        "/**\n```\nlet b = &1;\nlet r =\nb;\n```\n*/\npub fn f() {}",
        MOVED_DOCTEST,
    ),
    ("fn f() { m!(1.); }", "fn f() { m!(1 .); }", MOVED_CODE),
    ("fn f() -> u32 { 1.max(2) }", "fn f() -> u32 {\n    1\n        .max(2)\n}", frozenset()),
    (
        "/// ```\n/// let x = 1;\n/// ```\npub fn f() {}",
        "/// ```\n/// let x = 1;\n/// ````\npub fn f() {}",
        MOVED_FENCE,
    ),
    ("fn f(a: u8) -> u8 { a >/* c */>= 1 }", "fn f(a: u8) -> u8 { a >>= 1 }", MOVED_CODE),
    (
        "/// ```\n/// let x = 1;\n/// assert_eq!(x, 1);\n/// ```\n///\n/// ```\n/// let y = 2;\n/// ```\npub fn f() {}",
        "/// ```\n/// let x = 1;\n/// ```\n///\n/// ```\n/// assert_eq!(x, 1);\n/// let y = 2;\n/// ```\npub fn f() {}",
        MOVED_DOCTEST,
    ),
    (
        '/// ```compile_fail\n/// let x = 1; let s = "\n/// ```\npub fn f() {}',
        '/// ```compile_fail\n/// let x = 2; let s = "\n/// ```\npub fn f() {}',
        MOVED_DOCTEST,
    ),
)


def comment_cases() -> list[Violation]:
    out = []
    for old, new, want in COMMENT_CASES:
        path = "crates/ng-case/src/case.rs"
        got = {kind for kind, _, _ in comment_changes(parse_source(path, old), parse_source(path, new))}
        if got != want:
            out.append(
                Violation(
                    "comments",
                    f"{old[:30]!r} to {new[:30]!r}",
                    f"found {sorted(got) or 'nothing'}, the rules say {sorted(want) or 'nothing'}",
                )
            )
    return out


def _blob(rev: str, path: str) -> str:
    r = subprocess.run(["git", "-C", str(ROOT), "cat-file", "blob", f"{rev}:{path}"], capture_output=True)
    if r.returncode != 0:
        raise GateError(f"{rev}:{path}: {r.stderr.decode(errors='replace').strip()}")
    return r.stdout.decode("utf-8")


def comments_only(base_arg: str | None) -> int:
    base = resolve_base(ROOT, base_arg)[0] if base_arg else git(ROOT, "merge-base", "HEAD", "refs/remotes/origin/main")
    if base is None:
        raise GateError("no base: HEAD shares no history with origin/main; name one with --base")
    changes = changed_paths(ROOT, base)
    found = []
    if not changes:
        found.append(Violation("comments-only", base, "nothing changed; name the commit the change starts from"))
    rust = doctests = 0
    for path, (was, now) in sorted(changes.items()):
        if not path.endswith(".rs"):
            found.append(Violation("comments-only", path, "not a Rust file; the token proof covers .rs files only"))
        elif (was, now) != (REGULAR, REGULAR):
            found.append(
                Violation("comments-only", path, f"mode {was or 'absent'} became {now or 'absent'}; a comment edit "
                          "changes a file in place")
            )
        else:
            old, new = parse_source(path, _blob(base, path)), parse_source(path, _read(ROOT / path))
            found += [Violation("comments-only", f"{path}:{line}", f"{kind} {what}") for kind, line, what in
                      comment_changes(old, new)]
            rust, doctests = rust + 1, doctests + len(new.docblocks)
    for v in found:
        print(v)
    print(f"comments-only: {len(changes)} changed paths against {base}; {rust} Rust files compared, {doctests} "
          "doctests in them")
    return 1 if found else 0


PROBE_LOCK = (
    "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n"
)


def write_probe(name: str, source: str) -> pathlib.Path:
    """A throwaway crate under target/gate/, its own workspace, beneath the root so clippy finds clippy.toml.
    It carries the pinned toolchain itself, because `codes` copies it to CARGO_TARGET_DIR, outside the root."""
    d = ROOT / "target/gate" / name
    (d / "src").mkdir(parents=True, exist_ok=True)
    shutil.copyfile(ROOT / "rust-toolchain.toml", d / "rust-toolchain.toml")
    (d / "Cargo.toml").write_text(
        f'[package]\nname = "gate-{name}"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n\n[workspace]\n',
        encoding="utf-8",
    )
    (d / "Cargo.lock").write_text(
        PROBE_LOCK + f'\n[[package]]\nname = "gate-{name}"\nversion = "0.0.0"\n', encoding="utf-8"
    )
    (d / "src/lib.rs").write_text(source, encoding="utf-8")
    return d


# The stable f64 and f32 methods clippy.toml leaves allowed: predicates, bit and byte conversions, and
# IEEE 754 operations every host rounds the same way. A stable method on neither list fails the bans probe,
# so a toolchain that stabilizes another libm method (erf and gamma are unstable on 1.98.1) cannot slip in.
EXACT_FLOAT_METHODS = frozenset(
    {
        "abs",
        "abs_sub",
        "ceil",
        "clamp",
        "classify",
        "copysign",
        "div_euclid",
        "floor",
        "fract",
        "from_be_bytes",
        "from_bits",
        "from_le_bytes",
        "from_ne_bytes",
        "is_finite",
        "is_infinite",
        "is_nan",
        "is_normal",
        "is_sign_negative",
        "is_sign_positive",
        "is_subnormal",
        "midpoint",
        "next_down",
        "next_up",
        "recip",
        "rem_euclid",
        "round",
        "round_ties_even",
        "signum",
        "sqrt",
        "to_be_bytes",
        "to_bits",
        "to_degrees",
        "to_int_unchecked",
        "to_le_bytes",
        "to_ne_bytes",
        "to_radians",
        "total_cmp",
        "trunc",
    }
)


def _stable_methods(toks: list[Token], ty: str) -> set[str]:
    names, i = set(), 0
    while i < len(toks):
        if not (toks[i].value == "impl" and i + 2 < len(toks) and toks[i + 1].value == ty and _punct(toks, i + 2, "{")):
            i += 1
            continue
        depth, k, attrs = 1, i + 3, []
        while k < len(toks) and depth:
            t = toks[k]
            if t.kind == "punct" and t.value in ("(", "[", "{"):
                depth += 1
            elif t.kind == "punct" and t.value in (")", "]", "}"):
                depth -= 1
            elif depth == 1 and _punct(toks, k, "#") and _punct(toks, k + 1, "["):
                attrs.append(toks[k + 2].value)
            elif depth == 1 and t.value == ";":
                attrs = []
            elif depth == 1 and t.value == "fn":
                j = k - 1
                while toks[j].value in ("const", "unsafe"):
                    j -= 1
                if toks[j].value == "pub" and "stable" in attrs:
                    names.add(toks[k + 1].value)
                attrs = []
            k += 1
        i = k
    return names


def stable_float_methods() -> dict[str, frozenset[str]]:
    sysroot = subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True).stdout.strip()
    lib = pathlib.Path(sysroot) / "lib/rustlib/src/rust/library"
    out = {}
    for ty in ("f64", "f32"):
        names: set[str] = set()
        for crate in ("core", "std"):
            path = lib / crate / "src/num" / f"{ty}.rs"
            if not path.is_file():
                raise GateError(f"{path} is missing: rust-src is not installed; run ensure-prereqs.sh")
            names |= _stable_methods(lex(_read(path))[0], ty)
        out[ty] = frozenset(names)
    return out


def float_gaps(methods: Mapping[str, frozenset[str]], banned: set[str]) -> list[str]:
    return sorted(
        f"{ty}::{m}"
        for ty, names in methods.items()
        for m in names
        if f"{ty}::{m}" not in banned and m not in EXACT_FLOAT_METHODS
    )


def bans() -> int:
    conf = _toml(ROOT / "clippy.toml")
    entries = {}
    lines = ["#![allow(unused_imports)]"]
    for kind, form in (
        ("disallowed-types", "use {} as _T{};"),
        ("disallowed-methods", "fn _m{1}() {{ let _ = {0}; }}"),
    ):
        for i, e in enumerate(conf.get(kind, [])):
            path = e["path"] if isinstance(e, dict) else e
            lines.append(form.format(path, i))
            entries[len(lines)] = path
    probe = write_probe("bans-probe", "\n".join(lines) + "\n")
    r = subprocess.run(
        [
            "cargo",
            "clippy",
            "--locked",
            "--offline",
            "--message-format=json",
            "--",
            "-F",
            "clippy::disallowed_methods",
            "-F",
            "clippy::disallowed_types",
        ],
        cwd=probe,
        capture_output=True,
        text=True,
    )
    named: dict[int, set[str]] = {}
    errors = []
    for out in r.stdout.splitlines():
        msg = json.loads(out).get("message") if out.startswith("{") else None
        if not msg:
            continue
        code = (msg.get("code") or {}).get("code")
        if code in ("clippy::disallowed_methods", "clippy::disallowed_types"):
            for span in (sp for sp in msg["spans"] if sp["is_primary"]):
                named.setdefault(span["line_start"], set()).update(re.findall(r"`([^`]+)`", msg["message"]))
        elif msg["level"] == "error":
            errors.append(Violation("bans", "probe", (msg.get("rendered") or msg["message"]).strip().splitlines()[0]))
    unnamed = [e for line, e in entries.items() if e not in named.get(line, set())]
    if r.returncode == 0:
        found = [Violation("bans", "probe", "clippy accepted it: a lint cap or a lowered level is in effect")]
    elif errors:
        found = errors[:5] + [
            Violation("bans", "probe", "it did not compile, so clippy checked no entry; fix the entry named")
        ]
    else:
        found = [Violation("bans", e, "clippy did not reject its probe line") for e in unnamed]
    methods = stable_float_methods()
    banned = {e["path"] if isinstance(e, dict) else e for e in conf.get("disallowed-methods", [])}
    gaps = float_gaps(methods, banned)
    found += [
        Violation(
            "bans",
            m,
            "a stable method clippy.toml does not ban and EXACT_FLOAT_METHODS does not name; ban it, "
            "or name it there if IEEE 754 makes its result the same on every host",
        )
        for m in gaps
    ]
    found += [
        Violation("bans", m, "EXACT_FLOAT_METHODS names no stable f64 or f32 method; drop it")
        for m in sorted(EXACT_FLOAT_METHODS - methods["f64"] - methods["f32"])
    ]
    found += [
        Violation("bans", m, "dropping its ban leaves no gap the check reports")
        for m in sorted(banned)
        if m.split("::")[-1] in methods.get(m.split("::")[0], ()) and m not in float_gaps(methods, banned - {m})
    ]
    for v in found:
        print(v)
    rejected = len(entries) - len(unnamed)
    print(
        f"10-rust: bans probe: {len(entries)} clippy.toml entries, {rejected} rejected on their own line; "
        f"{sum(map(len, methods.values()))} stable f64 and f32 methods, "
        + (f"{len(gaps)} neither banned nor exact" if gaps else "each banned or exact")
    )
    return 1 if found else 0


RUSTDOC_FORMAT = 60
F64_PROBE = """\
pub struct Pressure(f64);

pub fn leak_param(_x: f64) {}

pub fn leak_return() -> f32 {
    0.0
}

pub struct LeakField {
    pub value: f64,
}

pub struct LeakTuple(pub f64);

pub enum LeakVariant {
    Raw(f64),
    Named { value: f64 },
}

pub use core::primitive::f64 as LeakReexport;

pub use core::primitive::f32;

pub use core::primitive as leak_primitive;

pub trait LeakTrait {
    fn leak_method(&self) -> f64;
}

pub struct LeakFrom(f64);

impl From<f64> for LeakFrom {
    fn from(x: f64) -> Self {
        LeakFrom(x)
    }
}

pub const LEAK_CONST: f64 = 0.0;

pub type LeakAlias = f64;

impl Pressure {
    pub fn leak_inherent(&self) -> f64 {
        self.0
    }

    pub fn ok_typed(&self) -> &Pressure {
        self
    }

    fn ok_private(&self) -> f64 {
        self.0
    }
}

pub struct OkPrivateField {
    value: f64,
}

pub(crate) fn ok_crate_visible(x: f64) -> f64 {
    x
}

mod ok_private_module {
    pub fn ok_unreachable(x: f64) -> f64 {
        x
    }
}

#[doc(hidden)]
pub fn leak_hidden(_x: f64) {}

#[doc(hidden)]
pub mod hidden {
    pub fn leak_in_hidden_module(_x: f64) {}
}

pub trait LeakBlanket {
    type Unit;

    fn number(&self) -> Self::Unit;
}

impl<T> LeakBlanket for T {
    type Unit = f64;

    fn number(&self) -> f64 {
        0.0
    }
}
"""
F64_PROBE_LEAKS = frozenset(
    {
        "leak_param",
        "leak_return",
        "LeakField.value",
        "LeakTuple.0",
        "LeakVariant::Raw.0",
        "LeakVariant::Named.value",
        "LeakTrait::leak_method",
        "<LeakFrom as From>::from",
        "LEAK_CONST",
        "LeakAlias",
        "LeakReexport",
        "f32",
        "leak_primitive",
        "Pressure::leak_inherent",
        "leak_hidden",
        "hidden::leak_in_hidden_module",
        "<T as LeakBlanket>::Unit",
        "<T as LeakBlanket>::number",
    }
)


def _has_float(x: object) -> bool:
    if isinstance(x, dict):
        return x.get("primitive") in ("f64", "f32") or any(_has_float(v) for v in x.values())
    return isinstance(x, list) and any(_has_float(v) for v in x)


def _reexports_float(it: dict, paths: dict) -> bool:
    """A `use` of a primitive has no item to resolve, so its source path names it; `core::primitive` hands
    out every float under any alias."""
    if "use" not in it["inner"]:
        return False
    use = it["inner"]["use"]
    target = paths.get(str(use["id"])) if use["id"] is not None else None
    if target and target["kind"] == "module" and target["path"][1:] == ["primitive"]:
        return True
    return use["source"].split("::")[-1] in ("f64", "f32")


def float_items(doc: dict) -> set[str]:
    index, paths = doc["index"], doc["paths"]

    def path_of(i: object) -> str | None:
        p = paths.get(str(i))
        return "::".join(p["path"][1:]) if p and p["crate_id"] == 0 else None

    def type_name(t: dict) -> str:
        if "resolved_path" in t:
            return path_of(t["resolved_path"]["id"]) or t["resolved_path"]["path"].split("::")[-1]
        if "primitive" in t:
            return t["primitive"]
        if "borrowed_ref" in t:
            return "&" + type_name(t["borrowed_ref"]["type"])
        if "slice" in t:
            return f"[{type_name(t['slice'])}]"
        return t.get("generic", "_")

    parent: dict[str, tuple[str, str]] = {}
    for i, it in index.items():
        ((kind, body),) = it["inner"].items()
        shape = body.get("kind") if isinstance(body, dict) else None
        fields = []
        if isinstance(shape, dict):
            fields = (
                shape.get("tuple")
                or shape.get("plain", {}).get("fields")
                or shape.get("struct", {}).get("fields")
                or []
            )
        if kind == "union":
            fields = body["fields"]
        parent |= {str(f): ("field", i) for f in fields if f is not None}
        if kind in ("trait", "impl"):
            original = kind == "trait" or (not body["is_synthetic"] and body["blanket_impl"] is None)
            parent |= {str(m): (kind, i) for m in body["items"] if original or str(m) not in parent}

    def name(i: str) -> str:
        it = index[i]
        if i not in parent:
            return path_of(i) or it["name"] or ("use" in it["inner"] and it["inner"]["use"]["name"]) or f"item {i}"
        how, p = parent[i]
        if how == "field":
            return f"{name(p)}.{it['name']}"
        if how == "trait":
            return f"{name(p)}::{it['name']}"
        imp = index[p]["inner"]["impl"]
        if imp["trait"] is None:
            return f"{type_name(imp['for'])}::{it['name']}"
        return f"<{type_name(imp['for'])} as {imp['trait']['path'].split('::')[-1]}>::{it['name']}"

    def in_api_impl(i: str) -> bool:
        if i not in parent or parent[i][0] != "impl":
            return True
        imp = index[parent[i][1]]["inner"]["impl"]
        return not imp["is_synthetic"] and imp["blanket_impl"] is None

    return {
        name(i)
        for i, it in index.items()
        if it["crate_id"] == 0
        and "impl" not in it["inner"]
        and (_has_float(it["inner"]) or _reexports_float(it, paths))
        and in_api_impl(i)
    }


def rustdoc(cwd: pathlib.Path, crate: str | None) -> dict:
    target = (ROOT / (os.environ.get("CARGO_TARGET_DIR") or "target")).resolve() / "gate/rustdoc"
    package = ["-p", crate] if crate else []
    r = subprocess.run(
        [
            "cargo",
            "rustdoc",
            *package,
            "--lib",
            "--locked",
            "--target-dir",
            str(target),
            "--",
            "-Z",
            "unstable-options",
            "--document-hidden-items",
            "--output-format",
            "json",
        ],
        cwd=cwd,
        env={**os.environ, "RUSTC_BOOTSTRAP": "1"},
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        raise GateError(f"cargo rustdoc {crate or cwd.name}: {r.stderr.strip()}")
    lib = crate or tomllib.loads(_read(cwd / "Cargo.toml"))["package"]["name"]
    doc = json.loads(_read(target / "doc" / f"{lib.replace('-', '_')}.json"))
    if doc.get("format_version") != RUSTDOC_FORMAT:
        rustc = subprocess.run(["rustc", "--version"], capture_output=True, text=True).stdout.strip()
        raise GateError(
            f"rustdoc JSON format_version {doc.get('format_version')} under {rustc}; the f64 scan "
            f"reads {RUSTDOC_FORMAT}, so update it with the toolchain"
        )
    return doc


def f64() -> int:
    ws = load(ROOT)
    crates = os.environ["NG_GATE_CRATES"].split() if "NG_GATE_CRATES" in os.environ else sorted(ws.members)
    found, allowed = [], 0
    for crate in crates:
        items = float_items(rustdoc(ROOT, crate))
        row = ws.registry.row(crate)
        allow = {a.item for a in row.f64_allow} if row else set()
        allowed += len(items & allow)
        found += [
            Violation(
                "f64",
                f"{item} in {crate}",
                "a bare f64 or f32 crosses the crate boundary; use a dimensioned "
                "type, or allow the item in the crate's [[crate]] row with a reason",
            )
            for item in sorted(items - allow)
        ]
        found += [
            Violation("f64", f"{item} in {crate}", "the f64_allow entry matches no public item; drop it")
            for item in sorted(allow - items)
        ]
    summary = f"15-f64: {len(crates)} crates, {allowed} allowed items with a bare f64 or f32"
    if os.environ.get("NG_GATE_MODE") != "changed":
        flagged = float_items(rustdoc(write_probe("f64-probe", F64_PROBE), None))
        found += [
            Violation("f64", f"{item} in the probe", "flagged, but the probe declares it private or typed")
            for item in sorted(flagged - F64_PROBE_LEAKS)
        ]
        found += [
            Violation("f64", f"{item} in the probe", "a public bare f64 the scan no longer flags")
            for item in sorted(F64_PROBE_LEAKS - flagged)
        ]
        summary += (
            f"; probe: {len(flagged & F64_PROBE_LEAKS)} of {len(F64_PROBE_LEAKS)} leaks flagged, "
            f"{len(flagged - F64_PROBE_LEAKS)} other items"
        )
    for v in found:
        print(v)
    print(summary)
    return 1 if found else 0


DOCTEST_PROBE = """\
//! ```
//! let _ = 1;
//! ```

/// ```edition2021
/// let _ = 2;
/// ```
pub fn fenced() {}

/// Text.
///
///     let _ = 3;
pub fn indented() {}

#[doc = concat!("```\\n", "let _ = 4;\\n", "```")]
pub fn concatenated() {}

macro_rules! documented {
    ($d:literal) => {
        #[doc = $d]
        pub fn generated() {}
    };
}

documented!("```\\nlet _ = 5;\\n```");
"""


def listed_doctests(cwd: pathlib.Path, crates: list[str]) -> list[tuple[str, str, int]]:
    r = subprocess.run(
        ["cargo", "test", "--doc", "--locked", *(a for c in crates for a in ("-p", c)), "--", "--list"],
        cwd=cwd,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    if r.returncode != 0:
        raise GateError(f"cargo test --doc -- --list: {r.stdout.strip()}")
    crate, out = "", []
    for line in r.stdout.splitlines():
        if m := re.fullmatch(r"\s*Doc-tests (\S+)", line):
            crate = m.group(1).replace("_", "-")
        elif m := re.fullmatch(r"(\S+) - .*\(line (\d+)\): test", line):
            out.append((crate, m.group(1), int(m.group(2))))
    return out


def unread(src: Source | None, line: int) -> bool:
    """rustdoc reports a block comment's fence one line early."""
    return src is None or not {line, line + 1} & set(src.blocks)


def doctests() -> int:
    ws = load(ROOT)
    crates = os.environ["NG_GATE_CRATES"].split() if "NG_GATE_CRATES" in os.environ else sorted(ws.members)
    listed = listed_doctests(ROOT, crates) if crates else []
    found = []
    for crate, file, line in listed:
        m = ws.members.get(crate)
        src = next((s for s in m.sources if s.path in (f"{m.dir}/{file}", file)), None) if m else None
        if unread(src, line):
            found.append(
                Violation(
                    "doctest",
                    f"{src.path if src else file}:{line}",
                    "rustdoc runs a doctest here that the host scan cannot read, such as one a macro or concat! "
                    "builds; write it as a /// code block",
                )
            )
    summary = f"10-rust: doctests: {len(listed)} listed by rustdoc, {len(listed) - len(found)} read by the host scan"
    if os.environ.get("NG_GATE_MODE") != "changed":
        src = parse_source("src/lib.rs", DOCTEST_PROBE)
        got = {
            line for _, _, line in listed_doctests(write_probe("doctest-probe", DOCTEST_PROBE), []) if unread(src, line)
        }
        want = {
            n
            for n, text in enumerate(DOCTEST_PROBE.splitlines(), 1)
            if text.startswith(("#[doc = concat!", "documented!("))
        }
        if got != want:
            found.append(
                Violation(
                    "doctest",
                    "the probe",
                    f"unread doctests at lines {sorted(got)}; the probe has them at {sorted(want)}",
                )
            )
        summary += f"; probe: {len(want)} unreadable doctests flagged"
    for v in found:
        print(v)
    print(summary)
    return 1 if found else 0


DOC_FENCE = re.compile(r"^(\s*//[/!] ?\s*)(```+|~~~+)(.*)$")
FAILURE = re.compile(r"^---- (\S+) - .*\(line (\d+)\) stdout ----$", re.M)
CODES_PROBE = """\
//! ```compile_fail,E0308
//! let _: u8 = "text";
//! ```
//! ```compile_fail,E0599
//! let _: u8 = "text";
//! ```
//! ```compile_fail,E0308
//! let _: u8 = 1;
//! ```
//! ```compile_fail
//! let _: u8 = "text";
//! ```
"""
CODES_PROBE_FLAGGED = {4, 7, 10}


def _fence_words(info: str) -> list[str]:
    return [w for w in re.split(r"[\s,]+", info) if w]


def compile_fail_codes(
    root: pathlib.Path, cwd: str, sources: list[str], packages: list[str]
) -> tuple[list[Violation], int, int]:
    """Stable rustdoc runs a compile_fail doctest without checking its code, so the doctests run again in a
    copy of the tree with the markers removed, and each must fail with the code its marker declares."""
    base = (ROOT / (os.environ.get("CARGO_TARGET_DIR") or "target")).resolve() / "gate/codes"
    tree = base / "tree"
    base.mkdir(parents=True, exist_ok=True)
    # An absolute CARGO_TARGET_DIR, as on the integrate gate, shares this tree between checkouts, so runs
    # take turns: otherwise one run's doctests could build from another checkout's copy.
    with open(base / "lock", "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        shutil.rmtree(tree, ignore_errors=True)
        for rel in list_files(root):
            if (root / rel).is_file() and not (root / rel).is_symlink():
                (tree / rel).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(root / rel, tree / rel)
        declared: dict[tuple[str, int], str | None] = {}
        for rel in sources:
            lines = _read(root / rel).split("\n")
            for n, line in enumerate(lines, 1):
                m = DOC_FENCE.match(line)
                if m and "compile_fail" in (words := _fence_words(m.group(3))):
                    codes = [w for w in words if re.fullmatch(r"E\d{4}", w)]
                    declared[(rel, n)] = codes[0] if len(codes) == 1 else None
                    kept = [w for w in words if w != "compile_fail" and not re.fullmatch(r"E\d{4}", w)]
                    lines[n - 1] = m.group(1) + m.group(2) + ",".join(kept)
            (tree / rel).write_text("\n".join(lines), encoding="utf-8")
        r = subprocess.run(
            ["cargo", "test", "--doc", "--locked", "--no-fail-fast", *(a for p in packages for a in ("-p", p)),
             "--target-dir", str(base / "target")],
            cwd=tree / cwd,
            env={**os.environ, "RUSTFLAGS": "", "RUSTDOCFLAGS": ""},
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )
    if r.returncode != 0 and "Doc-tests" not in r.stdout:
        raise GateError(f"cargo test --doc in {cwd} built no doctests: {r.stdout.strip()[-2000:]}")
    sections = FAILURE.split(r.stdout)
    got = {
        (posixpath.normpath(posixpath.join(cwd, sections[i])), int(sections[i + 1])): set(
            re.findall(r"error\[(E\d{4})\]", sections[i + 2])
        )
        for i in range(1, len(sections), 3)
    }
    found, passed = [], 0
    for (rel, line), code in sorted(declared.items()):
        failed_with = got.pop((rel, line), set())
        if code is None:
            found.append(Violation("codes", f"{rel}:{line}", "declare the one error code the doctest fails with, "
                                   "as in compile_fail,E0308"))
        elif code not in failed_with:
            what = f"fails with {', '.join(sorted(failed_with))}" if failed_with else "compiles"
            found.append(Violation("codes", f"{rel}:{line}", f"declares {code} but {what} without the marker"))
        else:
            passed += 1
    found += [
        Violation("codes", f"{rel}:{line}", "a doctest fails here that the scan read no compile_fail marker for; "
                  "write it as a /// block")
        for rel, line in sorted(got)
    ]
    return found, len(declared), passed


def codes(sketch: str | None) -> int:
    if sketch is not None:
        sources = sorted(_rel(ROOT, p) for p in (ROOT / sketch / "src").rglob("*.rs"))
        found, count, passed = compile_fail_codes(ROOT, sketch, sources, [])
        if not count:
            found.append(Violation("codes", sketch, "no compile_fail doctests; the sketch's type rules are gone"))
        summary = f"codes: {sketch}: {count} compile_fail doctests, {passed} fail with their code"
    else:
        ws = load(ROOT)
        crates = os.environ["NG_GATE_CRATES"].split() if "NG_GATE_CRATES" in os.environ else sorted(ws.members)
        sources = sorted(
            s.path for c in crates for s in ws.members[c].sources if s.path.startswith(f"{ws.members[c].dir}/src/")
        )
        found, count, passed = compile_fail_codes(ROOT, ".", sources, crates) if crates else ([], 0, 0)
        summary = f"codes: {len(crates)} crates, {count} compile_fail doctests, {passed} fail with their code"
    if os.environ.get("NG_GATE_MODE") != "changed":
        flagged, _, _ = compile_fail_codes(write_probe("codes-probe", CODES_PROBE), ".", ["src/lib.rs"], [])
        lines = {int(v.subject.rsplit(":", 1)[1]) for v in flagged}
        if lines != CODES_PROBE_FLAGGED:
            found.append(
                Violation("codes", "the probe", f"flagged lines {sorted(lines)}; its bad codes are at "
                          f"{sorted(CODES_PROBE_FLAGGED)}")
            )
        summary += f"; probe: {len(lines & CODES_PROBE_FLAGGED)} of {len(CODES_PROBE_FLAGGED)} bad codes flagged"
    for v in found:
        print(v)
    print(summary)
    return 1 if found else 0


def _state_path() -> pathlib.Path:
    return pathlib.Path.home() / ".local/state/nightingale/nightly.json"


def nightly_state() -> dict | None:
    try:
        state = json.loads(_state_path().read_text(encoding="utf-8"))
    except FileNotFoundError:
        return None
    except (OSError, ValueError) as e:
        raise GateError(f"{_state_path()}: {e}") from None
    if not isinstance(state, dict):
        raise GateError(f"{_state_path()}: not a JSON object")
    return state


def nightly_record(status: int, log: pathlib.Path) -> int:
    sha = git(ROOT, "rev-parse", "HEAD")
    try:
        last_green = (nightly_state() or {}).get("last_green")
    except GateError:
        last_green = None
    state = {
        "sha": sha,
        "result": "passed" if status == 0 else "failed",
        "finished_utc": datetime.datetime.now(datetime.UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "log": str(log.resolve()),
        "log_sha256": hashlib.sha256(log.read_bytes()).hexdigest(),
        "last_green": sha if status == 0 else last_green,
    }
    path = _state_path()
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=path.parent, prefix=".nightly-", suffix=".json")
    with os.fdopen(fd, "w", encoding="utf-8") as out:
        json.dump(state, out, indent=2)
        out.write("\n")
    os.replace(tmp, path)
    print(f"nightly: {state['result']} on {sha}, recorded in {path}")
    return 0


def changed_run_warning() -> None:
    try:
        state = nightly_state()
    except GateError as e:
        print(f"gate: warning: the nightly state is unreadable ({e})", file=sys.stderr)
        return
    if state and state.get("result") == "failed":
        print(
            f"gate: warning: the last nightly full run failed on {state.get('sha')} (log {state.get('log')}); "
            "tools/verify --full fails until main is fixed",
            file=sys.stderr,
        )


@dataclasses.dataclass(frozen=True)
class SweepParts:
    first: tuple[str, ...]
    rest: tuple[str, ...]


@functools.cache
def mutate_py():
    spec = importlib.util.spec_from_file_location("mutate", ROOT / MUTATE)
    if spec is None or spec.loader is None:
        raise GateError(f"{MUTATE} does not load")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def sweep_parts(
    mode: str, scope: str, base: str | None, rows: Sequence[dict], base_rows: Sequence[dict], changed: Set[str]
) -> SweepParts:
    if mode == "changed":
        return SweepParts((), ())
    whole = mode == "full" or scope == "everything" or base is None
    was = {r["name"]: r for r in base_rows}
    edited = {r["name"] for r in rows if base is not None and was.get(r["name"]) != r}
    bin_cache: dict = {}
    pool = [r for r in rows if whole or r["name"] in edited or mutate_py().touched(r, changed, _bin_cache=bin_cache)]
    first = {r["name"] for r in pool if base is not None and (r["path"] in changed or r["name"] in edited)}
    return SweepParts(
        tuple(r["name"] for r in pool if r["name"] in first), tuple(r["name"] for r in pool if r["name"] not in first)
    )


def _rows_from_toml(text: str, where: str) -> list[dict]:
    try:
        table = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise GateError(f"{where}: {e}") from None
    return [{**row, "test": row.get("test", table.get("test"))} for row in table.get("mutant", [])]


def rows_at(rev: str) -> list[dict]:
    files = sorted(
        p for p in _git_z(ROOT, "ls-tree", "-r", "-z", "--name-only", rev, "--", MUTANTS) if p.endswith(".toml")
    )
    if files:
        return [row for path in files for row in _rows_from_toml(_blob(rev, path), f"{rev}:{path}")]
    if _git_z(ROOT, "ls-tree", "-z", "--name-only", rev, "--", LEGACY_MUTANTS):
        return _rows_from_toml(_blob(rev, LEGACY_MUTANTS), f"{rev}:{LEGACY_MUTANTS}")
    return []


VERDICTS = frozenset({"CAUGHT", "CAUGHT at build", "SURVIVED", "NOT APPLIED", "UNCLEAR"})
VERDICT_LINE = re.compile(r"(.{15})  (\S+)  \d+ s(?:  |$)")


def first_stop(lines: Iterable[str], names: Sequence[str], later: int) -> tuple[tuple[str, str] | None, int]:
    judged = set()
    for line in lines:
        if (m := VERDICT_LINE.match(line)) and (verdict := m[1].rstrip()) in VERDICTS:
            judged.add(m[2])
            if verdict not in ("CAUGHT", "CAUGHT at build"):
                return (m[2], verdict), len(set(names) - judged) + later
    return None, len(set(names) - judged) + later


def sweep(argv: list[str], names: Sequence[str], later: int) -> int:
    def echoed(stream: Iterable[bytes]) -> Iterable[str]:
        for raw in stream:
            line = raw.decode(errors="replace")
            sys.stdout.write(line)
            sys.stdout.flush()
            yield line.rstrip("\n")

    with subprocess.Popen(argv, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as child:
        stop, left = first_stop(echoed(child.stdout), names, later)
        if stop is not None:
            if "--stop-on-fail" in argv:
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    child.kill()
            else:
                child.kill()
    if stop is not None:
        print(f"40-mutants: the sweep stops at {stop[0]}, {stop[1]}. Rows not run: {left}", flush=True)
        return 1
    if child.returncode != 0:
        print(f"40-mutants: the sweep failed. Rows not run: {left}", flush=True)
        return 1
    return 0


def mutants(part: str | None) -> int:
    mode = os.environ.get("NG_GATE_MODE") or "full"
    scope = os.environ.get("NG_GATE_SCOPE") or "everything"
    base = os.environ.get("NG_GATE_BASE") or "-"
    base = None if base == "-" else base
    command = [sys.executable, "-I", MUTATE, MUTANTS]
    rows = mutate_py().load_rows(ROOT / MUTANTS, [])
    changed: set[str] = set()
    base_rows: list[dict] = []
    if mode != "changed" and base is not None:
        changed, base_rows = set(_git_z(ROOT, "diff", "--name-only", "--no-renames", "-z", base, "HEAD")), rows_at(base)
    parts = sweep_parts(mode, scope, base, rows, base_rows, changed)
    if part != "rest" and sweep([*command, "--check"], (*parts.first, *parts.rest), 0):
        return 1
    if part != "rest":
        named = f"{len(parts.first)} rows: {' '.join(parts.first)}" if parts.first else "no row"
        print(f"40-mutants: first part, {named}", flush=True)
        if parts.first and sweep([*command, "--stop-on-fail", "--only", *parts.first], parts.first, len(parts.rest)):
            return 1
    if part != "first" and mode != "changed":
        print(f"40-mutants: rest part, {len(parts.rest)} rows", flush=True)
        only = [] if len(parts.rest) == len(rows) else ["--only", *parts.rest]
        tested = ["--tested", str(ROOT / TESTED)] if part == "rest" and mode != "full" else []
        if parts.rest and sweep([*command, "--stop-on-fail", *tested, *only], parts.rest, 0):
            return 1
    return 0


LIB_KINDS = frozenset({"lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"})


def _harness_off(manifest: Mapping[str, object]) -> tuple[bool, frozenset[str]]:
    lib = manifest.get("lib")
    lib_off = isinstance(lib, dict) and lib.get("harness") is False
    tests = manifest.get("test", [])
    tests_off = frozenset(
        entry["name"]
        for entry in (tests if isinstance(tests, list) else [])
        if isinstance(entry, dict) and entry.get("harness") is False and isinstance(entry.get("name"), str)
    )
    return lib_off, tests_off


def _ran_targets(root: pathlib.Path, args: list[str]) -> dict[str, list[str]]:
    if "--" in args and args[args.index("--") + 1 :] != ["--include-ignored"]:
        return {}
    selected = mutate_py().selection(args[: args.index("--")] if "--" in args else args, filters=False)
    if selected is None or not (root / "Cargo.toml").is_file():
        return {}
    crates, kinds = selected
    r = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps", "--offline", "--locked"],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        raise GateError(f"cargo metadata: {r.stderr.strip()}")
    meta = json.loads(r.stdout)
    ids = set(meta["workspace_members"])
    packages = {p["name"]: p for p in meta["packages"] if p["id"] in ids}
    ran: dict[str, list[str]] = {}
    for crate in crates:
        pkg = packages.get(crate)
        if pkg is None:
            continue
        manifest = _toml(pathlib.Path(pkg["manifest_path"]))
        lib_off, tests_off = _harness_off(manifest)
        found: list[str] = []
        for t in pkg["targets"]:
            if t.get("required-features"):
                continue
            target_kinds = set(t["kind"])
            if target_kinds & LIB_KINDS:
                if not lib_off and ("lib" in kinds or ("all" in kinds and t["test"])):
                    found.append("lib")
            elif target_kinds == {"test"}:
                named = f"test {t['name']}"
                if t["name"] not in tests_off and (named in kinds or ("all" in kinds and t["test"])):
                    found.append(named)
        if found:
            ran[crate] = sorted(set(found))
    return ran


def tested(args: list[str], root: pathlib.Path = ROOT) -> int:
    record = root / TESTED
    if args == ["--reset"]:
        record.unlink(missing_ok=True)
        return 0
    if unextracted := [
        *(e for e in _git_z(root, *UNEXTRACTED) if e[:3] != "!! " or e[3:] not in CLONE_BUILD_OUTPUTS),
        *_git_z(root, "ls-files", "-z", "--", ":(attr:export-ignore)", ":(attr:export-subst)"),
        *mutate_py().unseen(root),
    ]:
        print(f"10-rust: the sweep's extract would lack {unextracted[:3]}, so the sweep runs every baseline")
        return 0
    entry = {
        "commit": git(root, "rev-parse", "HEAD"),
        "settings": mutate_py().build_settings(os.environ),
        "args": args,
        "targets": _ran_targets(root, args),
    }
    record.parent.mkdir(parents=True, exist_ok=True)
    with record.open("a", encoding="utf-8") as file:
        file.write(json.dumps(entry) + "\n")
    return 0


PART_ROWS = (
    {"name": "added", "path": "crates/ng-a/src/one.rs", "old": "a", "new": "b", "test": "-p ng-a --test alpha"},
    {"name": "pathed", "path": "crates/ng-b/src/two.rs", "old": "a", "new": "b", "test": "-p ng-b --test beta"},
    {"name": "edited", "path": "crates/ng-a/src/three.rs", "old": "a", "new": "c", "test": "-p ng-a --test alpha"},
    {"name": "idle", "path": "crates/ng-b/src/four.rs", "old": "a", "new": "b", "test": "-p ng-b --test beta"},
    {"name": "tested", "path": "crates/ng-a/src/five.rs", "old": "a", "new": "b", "test": "-p ng-a --test alpha"},
    {"name": "added_alone", "path": "crates/ng-c/src/seven.rs", "old": "a", "new": "b", "test": "-p ng-c --test gamma"},
    {"name": "edited_alone", "path": "crates/ng-c/src/eight.rs", "old": "a", "new": "c", "test": "-p ng-c --test gamma"},
)
PART_BASE = (
    PART_ROWS[1],
    {**PART_ROWS[2], "new": "b"},
    *PART_ROWS[3:5],
    {**PART_ROWS[6], "new": "b"},
    {"name": "gone", "path": "crates/ng-a/src/six.rs", "old": "a", "new": "b", "test": "-p ng-a --test alpha"},
)
PART_CHANGED = frozenset({"crates/ng-b/src/two.rs", "crates/ng-a/tests/alpha.rs"})
EVERY_ROW = frozenset(r["name"] for r in PART_ROWS)
PART_CASES: tuple[tuple[str, str, str | None, frozenset[str], tuple[str, ...]], ...] = (
    ("changed", "affected", "base", frozenset(), ()),
    ("full", "everything", None, EVERY_ROW, ()),
    ("merge", "everything", None, EVERY_ROW, ()),
    ("merge", "everything", "base", EVERY_ROW, ("added", "pathed", "edited", "added_alone", "edited_alone")),
    ("merge", "affected", "base", EVERY_ROW - {"idle"}, ("added", "pathed", "edited", "added_alone", "edited_alone")),
)


def part_cases() -> list[Violation]:
    out = []
    for mode, scope, base, pool, first in PART_CASES:
        rest = tuple(r["name"] for r in PART_ROWS if r["name"] in pool - set(first))
        got = sweep_parts(mode, scope, base, PART_ROWS, PART_BASE, PART_CHANGED)
        if got != SweepParts(first, rest):
            out.append(
                Violation(
                    "sweep",
                    f"{mode} {scope} base {base or '-'}",
                    f"first {' '.join(got.first) or 'none'} and rest {' '.join(got.rest) or 'none'}; the pool splits "
                    f"into first {' '.join(first) or 'none'} and rest {' '.join(rest) or 'none'}",
                )
            )
    return out


SWEEP_OF = "sweep of 0123abc, 3 rows, a row's limit 2 times its baseline and at least 420 s, a baseline's 1680 s"
BASELINE = "baseline  12 s  cargo test -p ng-a --test alpha"
LINE_CASES: tuple[tuple[tuple[str, ...], tuple[str, str] | None, int], ...] = (
    (
        (
            SWEEP_OF,
            BASELINE,
            f"{'CAUGHT':<15}  a  3 s  alpha::x",
            f"{'CAUGHT at build':<15}  b  1 s  error[E0308]: mismatched types",
            f"{'CAUGHT':<15}  c  4 s  alpha::y",
            "summary: 2 CAUGHT, 1 CAUGHT at build, of 3 rows at 0123abc",
        ),
        None,
        2,
    ),
    (
        (
            SWEEP_OF,
            BASELINE,
            f"{'CAUGHT':<15}  a  3 s  alpha::x",
            f"{'SURVIVED':<15}  b  3 s",
            f"{'CAUGHT':<15}  c  4 s  alpha::y",
        ),
        ("b", "SURVIVED"),
        3,
    ),
    ((SWEEP_OF, BASELINE, f"{'UNCLEAR':<15}  a  420 s  limit 420 s  over 420 s"), ("a", "UNCLEAR"), 4),
    ((SWEEP_OF, f"{'NOT APPLIED':<15}  c  0 s  0 matches in crates/ng-a/src/one.rs"), ("c", "NOT APPLIED"), 4),
    (("no row is touched after 0123abc",), None, 5),
    ((SWEEP_OF, "mutate: `cargo test -p ng-a --test alpha` must pass some test on the unmutated tree"), None, 5),
)


def line_cases() -> list[Violation]:
    out = []
    for lines, stop, left in LINE_CASES:
        got = first_stop(lines, ("a", "b", "c"), 2)
        if got != (stop, left):
            out.append(
                Violation(
                    "sweep",
                    repr(lines[-1][:40]),
                    f"stops at {got[0]} with {got[1]} rows not run; the driver's rule says {stop} with {left}",
                )
            )
    return out


FAKE_SWEEP = """\
import os, time
print(f"sweep of {os.getpid()}, 3 rows, budget 1 s", flush=True)
print(f"{'CAUGHT':<15}  a  1 s  alpha::x", flush=True)
print(f"{'SURVIVED':<15}  b  1 s", flush=True)
time.sleep(60)
"""
FAILED_SWEEP = """\
print("sweep of 0123abc, 3 rows, budget 1 s", flush=True)
print("baseline  1 s  cargo test -p ng-a --test alpha", flush=True)
raise SystemExit("mutate: another sweep is running; no sweep")
"""


def survivor_case() -> list[Violation]:
    log = io.StringIO()
    began = time.monotonic()
    with contextlib.redirect_stdout(log):
        code = sweep([sys.executable, "-I", "-c", FAKE_SWEEP], ("a", "b", "c"), 0)
    took = time.monotonic() - began
    out = []
    if code != 1 or took >= 10:
        out.append(Violation("sweep", "a fake sweep", f"returned {code} after {took:.0f} s; a SURVIVED row stops it"))
    if "40-mutants: the sweep stops at b, SURVIVED. Rows not run: 1" not in log.getvalue().splitlines():
        out.append(Violation("sweep", "a fake sweep", "no line reports b SURVIVED with 1 row not run"))
    if found := re.search(r"^sweep of (\d+),", log.getvalue(), re.M):
        with contextlib.suppress(ProcessLookupError):
            os.kill(int(found[1]), 0)
            out.append(Violation("sweep", "a fake sweep", "the fake still ran after the driver returned"))
    else:
        out.append(Violation("sweep", "a fake sweep", "the driver did not echo the fake's lines"))
    return out


def failed_sweep_case() -> list[Violation]:
    log = io.StringIO()
    with contextlib.redirect_stdout(log):
        code = sweep([sys.executable, "-I", "-c", FAILED_SWEEP], ("a", "b", "c"), 2)
    if code != 1 or "40-mutants: the sweep failed. Rows not run: 5" not in log.getvalue().splitlines():
        return [Violation("sweep", "a sweep that dies", f"returned {code}; it fails with 5 rows not run")]
    return []


def check_case() -> list[Violation]:
    out = []
    with tempfile.TemporaryDirectory(prefix="gate-sweep-") as tmp:
        table = pathlib.Path(tmp) / "mutants.toml"
        rows = [f'[[mutant]]\nname = "{n}"\npath = "crates/ng-none/src/{n}.rs"\nold = "x"\nnew = "y"\n' for n in "ab"]
        table.write_text("\n".join(['test = "-p ng-none --test none"\n', *rows]), encoding="utf-8")
        log = io.StringIO()
        with contextlib.redirect_stdout(log):
            code = sweep([sys.executable, "-I", MUTATE, str(table), "--check"], ("a", "b"), 0)
    stopped = "40-mutants: the sweep stops at a, NOT APPLIED. Rows not run: 1" in log.getvalue().splitlines()
    if code != 1 or not stopped:
        out.append(Violation("sweep", f"{MUTATE} --check", "the driver misses mutate.py's own NOT APPLIED line"))
    return out


SHA, OTHER_SHA = "1" * 40, "2" * 40
SETTINGS = {"RUSTFLAGS": ""}
TESTED_RECORD: tuple[tuple[str, dict[str, str], list[str], dict[str, list[str]] | None], ...] = (
    (
        SHA,
        SETTINGS,
        ["-p", "ng-a", "-p", "ng-b", "--", "--include-ignored"],
        {"ng-a": ["lib", "test alpha"], "ng-b": ["lib", "test alpha"]},
    ),
    (SHA, SETTINGS, ["-p", "ng-c", "--lib", "--test", "beta"], {"ng-c": ["lib", "test beta"]}),
    (SHA, SETTINGS, ["-p", "ng-f", "--test", "alpha", "only_this_one"], {"ng-f": ["test alpha"]}),
    (OTHER_SHA, SETTINGS, ["-p", "ng-d"], {"ng-d": ["lib", "test alpha"]}),
    (SHA, {"RUSTFLAGS": "-Cdebug-assertions=off"}, ["-p", "ng-e"], {"ng-e": ["lib", "test alpha"]}),
    (SHA, SETTINGS, ["-p", "ng-g", "--", "--ignored"], {"ng-g": ["lib", "test alpha"]}),
    (SHA, SETTINGS, ["-p", "ng-h", "--", "--skip", "slow"], {"ng-h": ["lib", "test alpha"]}),
    (SHA, SETTINGS, ["-p", "ng-i", "--", "only_this_one"], {"ng-i": ["lib", "test alpha"]}),
    (SHA, SETTINGS, ["-p", "ng-j", "--", "--include-ignored", "--skip", "slow"], {"ng-j": ["lib", "test alpha"]}),
    (SHA, SETTINGS, ["-p", "ng-k"], {"ng-k": ["test alpha"]}),
    (SHA, SETTINGS, ["-p", "ng-l"], None),
)
TESTED_CASES: tuple[tuple[str, bool, str], ...] = (
    ("-p ng-a --test alpha a_filter", True, "a target 10-rust ran in a default call"),
    ("-p ng-b --lib a_filter", True, "the library 10-rust ran in a default call"),
    ("--package=ng-a -png-b --test=alpha", True, "two crates spelled the other ways"),
    ("-p ng-c --test beta a_filter", True, "a test target 10-rust named"),
    ("-p ng-c --lib", True, "the library 10-rust named"),
    ("-p ng-a --test disabled a_filter", False, "a target omitted from a default call's recorded targets"),
    ("-p ng-k --lib a_filter", False, "a library omitted from a default call's recorded targets"),
    ("-p ng-l --test alpha", False, "a record entry with no recorded targets"),
    ("-p ng-a a_filter", False, "a mutant row that names no target"),
    ("--release -p ng-a --test alpha", False, "a --release baseline"),
    ("--doc -p ng-a Thing", False, "a doctest, which only a run builds"),
    ("-p ng-a --test alpha -- --ignored", False, "a test's own runner flags"),
    ("-p ng-c --test gamma", False, "a test target 10-rust did not name"),
    ("-p ng-a -p ng-c --test gamma", False, "two crates, one of them short of the target"),
    ("-p ng-z --test alpha", False, "a crate the plan did not test"),
    ("-p ng-d --test alpha", False, "a record from another commit"),
    ("-p ng-e --test alpha", False, "a record from other build settings"),
    ("-p ng-f --test alpha", False, "a call that ran only some tests"),
    ("-p ng-g --test alpha", False, "a call that ran only ignored tests"),
    ("-p ng-h --test alpha", False, "a call that skipped some tests"),
    ("-p ng-i --test alpha", False, "a call with a name filter after --"),
    ("-p ng-j --test alpha", False, "a call that ran the ignored tests and skipped some"),
)


def tested_cases() -> list[Violation]:
    out = []
    mutate = mutate_py()
    with tempfile.TemporaryDirectory(prefix="gate-tested-") as tmp:
        record = pathlib.Path(tmp) / "tested.jsonl"
        missing = mutate.passed_calls(str(record), SHA, SETTINGS)
        lines = [
            json.dumps({"commit": c, "settings": s, "args": a, **({"targets": t} if t is not None else {})})
            for c, s, a, t in TESTED_RECORD
        ]
        record.write_text("\n".join(lines) + "\n", encoding="utf-8")
        calls = mutate.passed_calls(str(record), SHA, SETTINGS)
    for test, skips, what in TESTED_CASES:
        if mutate.covered(test, calls) != skips:
            out.append(Violation("baseline", what, f"`{test}` {'runs' if skips else 'skips'} its baseline"))
    if missing or mutate.covered(TESTED_CASES[0][0], missing):
        out.append(Violation("baseline", "a missing record", "it skips a baseline"))
    named = {"CARGO_HOME": "h", "RUSTFLAGS": "", "RUSTUP_TOOLCHAIN": "t", "UPDATE_EXPECT": "1"}
    got = mutate.build_settings({**named, "CARGO_TARGET_DIR": "x", "PATH": "/bin", "NG_GATE_MODE": "merge"})
    if got != named:
        out.append(Violation("baseline", "the build settings", f"{MUTATE} compares {got}; want {named}"))
    return out


ARGV_CASES: tuple[tuple[str | None, str | None, tuple[bool, ...]], ...] = (
    ("merge", "rest", (True,)),
    (None, "rest", (False,)),
    ("full", "rest", (False,)),
    ("merge", "first", (False, False)),
    ("merge", None, (False, False, False)),
)


def argv_cases() -> list[Violation]:
    out = []
    this = sys.modules[__name__]
    for mode, part, want in ARGV_CASES:
        seen: list[bool] = []
        env = {"NG_GATE_MODE": mode or "", "NG_GATE_SCOPE": "everything", "NG_GATE_BASE": "-"}
        with (
            mock.patch.dict(os.environ, env),
            mock.patch.object(this, "sweep", lambda argv, names, later: seen.append("--tested" in argv) or 0),
            mock.patch.object(this, "sweep_parts", lambda *_: SweepParts(("a",), ("b",))),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            mutants(part)
        if tuple(seen) != want:
            out.append(Violation("baseline", f"a {mode or 'hand'} run, part {part}", f"hands the record to {seen}; want {want}"))
    return out


COMMIT = ("-c", "user.name=gate", "-c", "user.email=gate@invalid", "-c", "commit.gpgsign=false", "commit", "-q", "-m")
SWEEP_TABLE = """\
[[mutant]]
name = "covered"
path = "crates/ng-a/src/one.rs"
old = "a"
new = "b"
test = "-p ng-a --test alpha"

[[mutant]]
name = "uncovered"
path = "crates/ng-a/src/one.rs"
old = "a"
new = "c"
test = "-p ng-b --test beta"
"""


def _commit(root: pathlib.Path, path: str, text: str) -> None:
    (root / path).parent.mkdir(parents=True, exist_ok=True)
    (root / path).write_text(text, encoding="utf-8")
    _git_z(root, "add", path)
    _git_z(root, *COMMIT, path)


@contextlib.contextmanager
def _scratch_git() -> Iterable[None]:
    # A git hook's GIT_DIR would aim the scratch repository's commands at this one.
    with mock.patch.dict(os.environ):
        for key in [k for k in os.environ if k.startswith("GIT_")]:
            del os.environ[key]
        yield


FIXTURE_LOCK = (
    PROBE_LOCK
    + '\n[[package]]\nname = "ng-a"\nversion = "0.0.0"\n'
    + '\n[[package]]\nname = "ng-b"\nversion = "0.0.0"\n'
)


def _fixture(tmp: pathlib.Path) -> pathlib.Path:
    root = tmp / "repo"
    (root / "tools").mkdir(parents=True)
    shutil.copyfile(ROOT / MUTATE, root / MUTATE)
    shutil.copyfile(ROOT / ".gitignore", root / ".gitignore")
    shutil.copyfile(ROOT / "rust-toolchain.toml", root / "rust-toolchain.toml")
    (root / "Cargo.toml").write_text('[workspace]\nmembers = ["crates/ng-a", "crates/ng-b"]\nresolver = "3"\n', encoding="utf-8")
    (root / "Cargo.lock").write_text(FIXTURE_LOCK, encoding="utf-8")
    for crate, test_name in (("ng-a", "alpha"), ("ng-b", "beta")):
        (root / f"crates/{crate}/src").mkdir(parents=True)
        (root / f"crates/{crate}/tests").mkdir(parents=True)
        (root / f"crates/{crate}/Cargo.toml").write_text(
            f'[package]\nname = "{crate}"\nversion = "0.0.0"\nedition = "2024"\n', encoding="utf-8"
        )
        (root / f"crates/{crate}/src/lib.rs").write_text("pub fn v() -> u32 { 1 }\n", encoding="utf-8")
        (root / f"crates/{crate}/tests/{test_name}.rs").write_text("#[test] fn ok() {}\n", encoding="utf-8")
    (root / "crates/ng-a/src/one.rs").write_text("a\n", encoding="utf-8")
    (root / "mutants.toml").write_text(SWEEP_TABLE, encoding="utf-8")
    _git_z(root, "init", "-q")
    _git_z(root, "-c", "core.hooksPath=/dev/null", "add", "-A")
    _git_z(root, "-c", "core.hooksPath=/dev/null", *COMMIT, "fixture")
    return root


def _touch(root: pathlib.Path, *paths: str) -> None:
    for path in paths:
        (root / path).parent.mkdir(parents=True, exist_ok=True)
        (root / path).write_text("x\n", encoding="utf-8")


def _hidden(root: pathlib.Path, mark: str) -> None:
    _git_z(root, "update-index", mark, "crates/ng-a/src/one.rs")
    _touch(root, "crates/ng-a/src/one.rs")


WRITER_CASES: tuple[tuple[str, Callable[[pathlib.Path], object], bool], ...] = (
    ("a clean checkout", lambda r: None, True),
    ("the paths a proof's clone holds", lambda r: _touch(r, *(f"{p}x" for p in CLONE_BUILD_OUTPUTS)), True),
    ("an untracked file", lambda r: _touch(r, "crates/ng-a/src/two.rs"), False),
    (
        "an untracked file git status is set to hide",
        lambda r: (_git_z(r, "config", "status.showUntrackedFiles", "no"), _touch(r, "crates/ng-a/src/two.rs")),
        False,
    ),
    ("an ignored file a test can read", lambda r: _touch(r, "crates/ng-a/tests/reference/probe.txt"), False),
    ("a changed file", lambda r: _touch(r, "crates/ng-a/src/one.rs"), False),
    ("a changed file marked assume-unchanged", lambda r: _hidden(r, "--assume-unchanged"), False),
    ("a changed file marked skip-worktree", lambda r: _hidden(r, "--skip-worktree"), False),
    ("a Cargo config under target/", lambda r: _touch(r, "target/.cargo/config.toml"), False),
    ("a Cargo config beside the sweep's tree", lambda r: _touch(r, "target/mutate/.cargo/config.toml"), False),
    ("a Cargo config beside the sweep's lanes", lambda r: _touch(r, "target/mutate/lanes/.cargo/config.toml"), False),
    ("a Cargo config inside a sweep lane", lambda r: _touch(r, "target/mutate/lanes/lane-1/.cargo/config.toml"), False),
    ("a path git archive leaves out", lambda r: _commit(r, ".gitattributes", "/mutants.toml export-ignore\n"), False),
    ("a file git archive rewrites", lambda r: _commit(r, ".gitattributes", "/mutants.toml export-subst\n"), False),
)


def writer_cases() -> list[Violation]:
    out = []
    with _scratch_git():
        for what, change, writes in WRITER_CASES:
            with tempfile.TemporaryDirectory(prefix="gate-writer-") as tmp:
                root = _fixture(pathlib.Path(tmp))
                change(root)
                with contextlib.redirect_stdout(io.StringIO()):
                    tested(["-p", "ng-a"], root)
                if (root / TESTED).exists() != writes:
                    out.append(Violation("baseline", what, f"10-rust {'writes no' if writes else 'writes a'} record"))
                tested(["--reset"], root)
                if (root / TESTED).exists():
                    out.append(Violation("baseline", what, "`tested --reset` leaves the record"))
    return out


PASSES = "echo 'test t ... ok'\n"
NAMES_NO_TEST = (
    "case \"$*\" in *--no-run*) exit 0 ;; *ng-b*) echo 'test t ... ok'; exit 0 ;; esac\n"
    "grep -q b crates/ng-a/src/one.rs && { echo 'error[E0308]: mismatched types'; exit 101; }\n"
    "echo 'running 0 tests'\n"
)
ROWS_RUN = ("-p ng-a --test alpha", "-p ng-b --test beta")
SKIPS = ("-p ng-b --test beta", "--no-run -p ng-a --test alpha")
SWEEP_CALLS: tuple[tuple[str, Callable[[pathlib.Path], object], Callable[[pathlib.Path], object], str, tuple, str], ...] = (
    ("a clean checkout", lambda r: None, lambda r: None, PASSES, (*SKIPS, *ROWS_RUN), ""),
    (
        "an ignored file a test can read",
        lambda r: _touch(r, "crates/ng-a/tests/reference/probe.txt"),
        lambda r: None,
        PASSES,
        (*ROWS_RUN, *ROWS_RUN),
        "",
    ),
    (
        "a tracked file changed after the record",
        lambda r: None,
        lambda r: _touch(r, "crates/ng-a/src/one.rs"),
        PASSES,
        (*ROWS_RUN, *ROWS_RUN),
        "",
    ),
    (
        "a tracked file marked assume-unchanged after the record",
        lambda r: None,
        lambda r: _hidden(r, "--assume-unchanged"),
        PASSES,
        (*ROWS_RUN, *ROWS_RUN),
        "",
    ),
    (
        "a directory git archive leaves out",
        lambda r: _commit(r, ".gitattributes", "/crates export-ignore\n"),
        lambda r: None,
        PASSES,
        (),
        "the extract lacks",
    ),
    (
        "a row caught at build whose filter names no test",
        lambda r: None,
        lambda r: None,
        NAMES_NO_TEST,
        (*SKIPS, "-p ng-a --test alpha", "-p ng-a --test alpha"),
        "must pass some test",
    ),
)


def sweep_case() -> list[Violation]:
    out = []
    real_cargo = shutil.which("cargo") or "cargo"
    with _scratch_git():
        for what, before, after, behaves, want, refusal in SWEEP_CALLS:
            with tempfile.TemporaryDirectory(prefix="gate-sweep-") as tmp:
                root = _fixture(pathlib.Path(tmp))
                calls, stub = pathlib.Path(tmp) / "calls", pathlib.Path(tmp) / "bin"
                stub.mkdir()
                (stub / "cargo").write_text(
                    f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n"
                    f"echo \"$*\" >>'{calls}'\n{behaves}",
                    encoding="utf-8",
                )
                (stub / "cargo").chmod(0o755)
                before(root)
                with mock.patch.dict(os.environ, {"PATH": f"{stub}:{os.environ['PATH']}"}):
                    os.environ.pop("UPDATE_EXPECT", None)
                    os.environ.pop("NG_MUTATE_JOBS", None)
                    with contextlib.redirect_stdout(io.StringIO()):
                        tested(["-p", "ng-a"], root)
                    after(root)
                    argv = [sys.executable, "-I", MUTATE, "mutants.toml", "--tested", str(root / TESTED)]
                    run = subprocess.run(argv, cwd=root, capture_output=True, text=True, env=dict(os.environ))
                said = _read(calls).splitlines() if calls.exists() else []
                ran = tuple(re.sub(r"^test --manifest-path \S+ ", "", c) for c in said)
                if ran != want:
                    out.append(Violation("baseline", f"a sweep after {what}", f"ran cargo test {ran}; want {want}"))
                if refusal and (run.returncode == 0 or refusal not in run.stderr):
                    out.append(Violation("baseline", f"a sweep after {what}", f"exit {run.returncode}; want {refusal!r}"))
    return out


def disabled_target_case() -> list[Violation]:
    out = []
    with _scratch_git(), tempfile.TemporaryDirectory(prefix="gate-f16-") as tmp:
        root = _fixture(pathlib.Path(tmp))
        (root / "crates/ng-a/Cargo.toml").write_text(
            '[package]\nname = "ng-a"\nversion = "0.0.0"\nedition = "2024"\n\n'
            "[lib]\ntest = false\n\n"
            '[[test]]\nname = "beta"\ntest = false\n\n'
            '[[test]]\nname = "custom"\nharness = false\n\n'
            '[[test]]\nname = "req"\nrequired-features = ["extra"]\n',
            encoding="utf-8",
        )
        (root / "crates/ng-a/src/lib.rs").write_text(
            "pub fn val() -> u32 { 7 }\n#[test] fn lib_fail() { assert_eq!(0, 1); }\n", encoding="utf-8"
        )
        (root / "crates/ng-a/tests/alpha.rs").write_text(
            "#[test] fn alpha_ok() { assert_eq!(ng_a::val(), 7); }\n", encoding="utf-8"
        )
        (root / "crates/ng-a/tests/beta.rs").write_text("#[test] fn beta_fail() { assert_eq!(0, 1); }\n", encoding="utf-8")
        (root / "crates/ng-a/tests/custom.rs").write_text(
            "fn main() { if std::env::args().len() > 1 { std::process::abort(); } }\n", encoding="utf-8"
        )
        (root / "crates/ng-a/tests/req.rs").write_text("#[test] fn req_fail() { assert_eq!(0, 1); }\n", encoding="utf-8")
        (root / "crates/ng-b/Cargo.toml").write_text(
            '[package]\nname = "ng-b"\nversion = "0.0.0"\nedition = "2024"\nautotests = false\n', encoding="utf-8"
        )
        (root / "crates/ng-b/tests/auto_off.rs").write_text(
            "#[test] fn auto_fail() { assert_eq!(0, 1); }\n", encoding="utf-8"
        )
        tables = {
            "pass_alpha.toml": "-p ng-a --test alpha",
            "fail_test_false.toml": "-p ng-a --test beta",
            "fail_lib_false.toml": "-p ng-a --lib",
            "fail_harness_false.toml": "-p ng-a --test custom some_filter",
            "fail_req_features.toml": "-p ng-a --test req",
            "fail_autotests_false.toml": "-p ng-b --test auto_off",
        }
        for fname, test_arg in tables.items():
            (root / fname).write_text(
                f'[[mutant]]\nname = "row"\npath = "crates/ng-a/src/lib.rs"\nold = "7"\nnew = "9"\ntest = "{test_arg}"\n',
                encoding="utf-8",
            )
        _git_z(root, "add", "-A")
        _git_z(root, *COMMIT, "disabled targets")
        env = dict(os.environ)
        env.pop("UPDATE_EXPECT", None)
        env.pop("NG_MUTATE_JOBS", None)
        target = str(pathlib.Path(tmp) / "target")
        env["CARGO_TARGET_DIR"] = target
        env["CARGO_BUILD_BUILD_DIR"] = target
        r = subprocess.run(["cargo", "test", "--locked", "-p", "ng-a", "-p", "ng-b"], cwd=root, capture_output=True, text=True, env=env)
        if r.returncode != 0:
            return [Violation("baseline", "f16 fixture", f"default cargo test failed ({r.returncode}): {r.stderr[-300:]}")]
        with mock.patch.dict(os.environ, env, clear=True), contextlib.redirect_stdout(io.StringIO()):
            tested(["-p", "ng-a", "-p", "ng-b"], root)
        entries = [json.loads(line) for line in _read(root / TESTED).splitlines()]
        got_targets = entries[0].get("targets") if entries else None
        want_targets = {"ng-a": ["test alpha"], "ng-b": ["lib"]}
        if got_targets != want_targets:
            out.append(Violation("baseline", "f16 recorded targets", f"recorded {got_targets}; want {want_targets}"))
        pos = subprocess.run(
            [sys.executable, "-I", MUTATE, "pass_alpha.toml", "--tested", str(root / TESTED)],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
        )
        if pos.returncode != 0 or "baselines skipped: 1" not in pos.stdout:
            out.append(Violation("baseline", "f16 passing target", f"exit {pos.returncode}; expected skipped baseline + CAUGHT"))
        for fname in (
            "fail_test_false.toml",
            "fail_lib_false.toml",
            "fail_harness_false.toml",
            "fail_req_features.toml",
            "fail_autotests_false.toml",
        ):
            neg = subprocess.run(
                [sys.executable, "-I", MUTATE, fname, "--tested", str(root / TESTED)],
                cwd=root,
                capture_output=True,
                text=True,
                env=env,
            )
            if neg.returncode == 0 or "baselines skipped:" in neg.stdout:
                out.append(
                    Violation(
                        "baseline",
                        f"f16 {fname}",
                        f"exit {neg.returncode}, stdout={neg.stdout.strip()!r}; must run and refuse baseline",
                    )
                )
    return out


LIMIT_TABLE = """\
[[mutant]]
name = "slow"
path = "crates/ng-a/src/one.rs"
old = "a"
new = "b"
test = "-p ng-a --test alpha"

[[mutant]]
name = "stuck"
path = "crates/ng-a/src/one.rs"
old = "a"
new = "c"
test = "-p ng-a --test alpha"

[[mutant]]
name = "unseen"
path = "crates/ng-a/src/one.rs"
old = "a"
new = "d"
test = "-p ng-b --test beta"
"""
TAKES = (
    "case \"$*\" in *--no-run*) exit 0 ;; esac\n"
    "case $(cat crates/ng-a/src/one.rs) in\n"
    "  a) sleep 2; echo 'test t ... ok' ;;\n"
    "  c) sleep 8 ;;\n"
    "  *) sleep 2.5; echo 'test t ... FAILED'; exit 101 ;;\n"
    "esac\n"
)
LIMITS = {"slow": "CAUGHT", "stuck": "UNCLEAR", "unseen": "CAUGHT"}


def limit_case() -> list[Violation]:
    out = []
    real_cargo = shutil.which("cargo") or "cargo"
    with _scratch_git(), tempfile.TemporaryDirectory(prefix="gate-limit-") as tmp:
        root = _fixture(pathlib.Path(tmp))
        _commit(root, "mutants.toml", LIMIT_TABLE)
        stub = pathlib.Path(tmp) / "bin"
        stub.mkdir()
        (stub / "cargo").write_text(
            f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n{TAKES}",
            encoding="utf-8",
        )
        (stub / "cargo").chmod(0o755)
        with mock.patch.dict(os.environ, {"PATH": f"{stub}:{os.environ['PATH']}"}):
            os.environ.pop("UPDATE_EXPECT", None)
            os.environ.pop("NG_MUTATE_JOBS", None)
            with contextlib.redirect_stdout(io.StringIO()):
                tested(["-p", "ng-b"], root)
            argv = [sys.executable, "-I", MUTATE, "mutants.toml", "--budget", "1", "--tested", str(root / TESTED)]
            run = subprocess.run(argv, cwd=root, capture_output=True, text=True, env=dict(os.environ))
            budget_toml = (
                '[[mutant]]\nname = "sized"\npath = "crates/ng-a/src/one.rs"\n'
                'old = "a"\nnew = "d"\ntest = "-p ng-b --test beta"\nbudget = 5\n'
            )
            sized_path = pathlib.Path(tmp) / "sized.toml"
            sized_path.write_text(budget_toml, encoding="utf-8")
            sized = subprocess.run(
                [sys.executable, "-I", MUTATE, str(sized_path), "--budget", "1", "--tested", str(root / TESTED)],
                cwd=root,
                capture_output=True,
                text=True,
                env=dict(os.environ),
            )
            for bad in ("0", "-5", "true", '"5"'):
                bad_path = pathlib.Path(tmp) / "bad.toml"
                bad_path.write_text(
                    '[[mutant]]\nname = "bad"\npath = "crates/ng-a/src/one.rs"\n'
                    f'old = "a"\nnew = "b"\ntest = "-p ng-a --test alpha"\nbudget = {bad}\n',
                    encoding="utf-8",
                )
                try:
                    mutate_py().load_rows(bad_path, [])
                    out.append(Violation("sweep", f"bad budget {bad}", "load_rows accepted invalid budget"))
                except SystemExit:
                    pass
    lines = run.stdout.splitlines()
    for name, verdict in LIMITS.items():
        said = [line for line in lines if (m := VERDICT_LINE.match(line)) and m[2] == name]
        given = re.search(r"  limit (\d+) s", said[0]) if said else None
        if not given or VERDICT_LINE.match(said[0])[1].rstrip() != verdict or int(given[1]) < 4:
            out.append(
                Violation("sweep", f"a row {name}", f"reads {said}; want {verdict} with twice its 2 s baseline as its limit")
            )
    if run.returncode != 1:
        out.append(Violation("sweep", "a row over twice its baseline", f"exit {run.returncode}; it fails the sweep"))
    if sized.returncode != 0 or "limit 5 s" not in sized.stdout or "over " in sized.stdout or "baseline  " in sized.stdout:
        out.append(
            Violation(
                "sweep",
                "a row naming its own budget",
                f"exit {sized.returncode}, stdout={sized.stdout!r}; expected CAUGHT at limit 5 s without running skipped baseline",
            )
        )
    return out


def cargo_config_case() -> list[Violation]:
    out = []
    with _scratch_git():
        for place in (*mutate_py().CARGO_CONFIGS, "target/mutate/lanes/lane-1/.cargo"):
            with tempfile.TemporaryDirectory(prefix="gate-config-") as tmp:
                root = _fixture(pathlib.Path(tmp))
                _touch(root, f"{place}/config.toml")
                if not no_cargo_config(Workspace(root, frozenset(), frozenset(), None, {}, {}, {})):
                    out.append(Violation("seam.cargo-config", place, "05-seam does not see it"))
                stub = pathlib.Path(tmp) / "bin"
                stub.mkdir()
                (stub / "cargo").write_text(f"#!/bin/sh\necho \"$*\" >>'{tmp}/calls'\n{PASSES}", encoding="utf-8")
                (stub / "cargo").chmod(0o755)
                env = {**os.environ, "PATH": f"{stub}:{os.environ['PATH']}"}
                env.pop("NG_MUTATE_JOBS", None)
                run = subprocess.run([sys.executable, "-I", MUTATE, "mutants.toml"], cwd=root, capture_output=True, text=True, env=env)
                if run.returncode == 0 or (pathlib.Path(tmp) / "calls").exists() or place not in run.stderr:
                    out.append(Violation("baseline", place, f"{MUTATE} sweeps beside it, exit {run.returncode}"))
    return out


HOOK_CHILD = (
    "import importlib.util, sys\n"
    "spec = importlib.util.spec_from_file_location('gate', sys.argv[1])\n"
    "gate = importlib.util.module_from_spec(spec); sys.modules['gate'] = gate; spec.loader.exec_module(gate)\n"
    "for v in gate.writer_cases() + gate.sweep_case(): print(v)\n"
)


def _git_state(git_dir: pathlib.Path) -> dict[str, bytes]:
    return {
        p.relative_to(git_dir).as_posix(): p.read_bytes()
        for p in sorted(git_dir.rglob("*"))
        if p.is_file() and (p.name in ("config", "HEAD", "packed-refs") or "refs" in p.relative_to(git_dir).parts)
    }


def hook_env_case() -> list[Violation]:
    with _scratch_git(), tempfile.TemporaryDirectory(prefix="gate-hook-") as tmp:
        repo = _fixture(pathlib.Path(tmp))
        _git_z(repo, "worktree", "add", "-q", "-b", "linked", str(pathlib.Path(tmp) / "linked"))
        before = _git_state(repo / ".git")
        env = {**os.environ, "GIT_DIR": str(repo / ".git/worktrees/linked")}
        argv = [sys.executable, "-I", "-B", "-c", HOOK_CHILD, str(ROOT / "tools/gate/gate.py")]
        run = subprocess.run(argv, cwd=ROOT, env=env, capture_output=True, text=True)
        after = _git_state(repo / ".git")
    if after != before:
        changed = sorted(k for k in before.keys() | after.keys() if before.get(k) != after.get(k))
        return [Violation("baseline", "a pre-push hook's GIT_DIR", f"the scratch cases wrote to its repository: {changed}")]
    if run.returncode != 0 or run.stdout.strip():
        return [Violation("baseline", "a pre-push hook's GIT_DIR", f"exit {run.returncode}: {run.stdout + run.stderr}")]
    return []


def step_cases() -> list[Violation]:
    out = []
    for step in ("10-rust", "40-mutants"):
        lines = _read(ROOT / STEPS / f"{step}.sh").splitlines()
        runs = [i for i, line in enumerate(lines) if re.search(r"\b(python3|cargo|phase|tested|exec)\b", line)]
        if f". {SCRUB}" not in lines or (runs and lines.index(f". {SCRUB}") > runs[0]):
            out.append(Violation("baseline", f"{STEPS}/{step}.sh", f"source {SCRUB} before any command"))
    lines = _read(ROOT / STEPS / "10-rust.sh").splitlines()
    calls = [i for i, line in enumerate(lines) if re.match(r"\s*tested ", line)]
    if TESTED_RESET not in lines or not calls or lines.index(TESTED_RESET) > calls[0]:
        out.append(Violation("baseline", f"{STEPS}/10-rust.sh", f"run `{TESTED_RESET}` before its first test call"))
    text = "\n".join(lines) + "\n"
    wrapper = text[text.find("phase() {") : text.find(TESTED_RESET)]
    with tempfile.TemporaryDirectory(prefix="gate-wrapper-") as tmp:
        (pathlib.Path(tmp) / "tools/gate").mkdir(parents=True)
        (pathlib.Path(tmp) / "tools/gate/gate.py").write_text("import sys\nprint(*sys.argv[1:])\n", encoding="utf-8")
        stub = pathlib.Path(tmp) / "bin"
        stub.mkdir()
        for nextest, expected_ran in (
            ("0", "test --locked -p ng-a"),
            ("1", f"{NEXTEST_RUN} -p ng-a"),
        ):
            if nextest == "1":
                (stub / "cargo-nextest").write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
                (stub / "cargo-nextest").chmod(0o755)
            for code, want in ((0, ["tested -- -p ng-a", "after"]), (101, [])):
                (stub / "cargo").write_text(f"#!/bin/sh\necho \"$*\" >'{tmp}/ran'\nexit {code}\n", encoding="utf-8")
                (stub / "cargo").chmod(0o755)
                env = {**os.environ, "PATH": f"{stub}:{os.environ['PATH']}", "NG_GATE_NEXTEST": nextest}
                env.pop("NG_GATE_TIMES", None)
                script = f"set -euo pipefail\n{wrapper}\ntested test -p ng-a\necho after\n"
                run = subprocess.run(["bash", "-c", script], cwd=tmp, env=env, capture_output=True, text=True)
                got = [line for line in run.stdout.splitlines() if not line.startswith("time: ")]
                ran = _read(pathlib.Path(tmp) / "ran").strip()
                if got != want or (run.returncode == 0) != (code == 0) or ran != expected_ran:
                    out.append(
                        Violation(
                            "baseline",
                            f"10-rust.sh's test wrapper (nextest={nextest})",
                            f"cargo {ran!r} exit {code} gave {got}; want {expected_ran!r} / {want}",
                        )
                    )
    scrub_env = {
        **os.environ,
        "RUSTFLAGS": "--cap-lints allow",
        "RUSTC_WRAPPER": "sccache",
        "RUSTC_WORKSPACE_WRAPPER": "sccache",
        "NEXTEST_PROFILE": "filtered",
        "NEXTEST_CONFIG_FILE": "/tmp/bad.toml",
    }
    scrub_run = subprocess.run(
        [
            "bash",
            "-c",
            '. "$1" && printf "%s\\n%s\\n%s\\n%s\\n%s\\n" "$RUSTFLAGS" "${RUSTC_WRAPPER+set:$RUSTC_WRAPPER}" '
            '"${RUSTC_WORKSPACE_WRAPPER+set:$RUSTC_WORKSPACE_WRAPPER}" "${NEXTEST_PROFILE+set}" "${NEXTEST_CONFIG_FILE+set}"',
            "scrub",
            str(ROOT / SCRUB),
        ],
        env=scrub_env,
        capture_output=True,
        text=True,
    )
    scrub_lines = scrub_run.stdout.splitlines()
    if (
        scrub_run.returncode != 0
        or len(scrub_lines) != 5
        or "--cap-lints" in scrub_lines[0]
        or scrub_lines[1:] != ["set:", "set:", "", ""]
    ):
        out.append(
            Violation(
                "baseline",
                SCRUB,
                f"scrub did not clear host flags/wrappers cleanly: rc={scrub_run.returncode}, lines={scrub_lines!r}",
            )
        )
    return out


DRIVER_TEST = "test --locked --manifest-path tools/generative-physiology/driver/Cargo.toml"
NEXTEST_RUN = "nextest run --locked --config-file /dev/null --user-config-file none --profile default --no-tests=pass"
SKIPPED = "-- --include-ignored --exact --skip slow_one --skip slow_two"
LISTED = (
    "test --locked -p ng-a -- --list",
    f"test --locked -p ng-a {SKIPPED} --list",
    "test --locked -p ng-a -- --list --ignored",
)
BUILT = "test --locked -p ng-a --no-run"
SKIP_CASES: tuple[tuple[str, str, bool, tuple[str, ...]], ...] = (
    ("full", "", True, (BUILT, *LISTED, f"test --locked -p ng-a {SKIPPED}", f"{DRIVER_TEST} -- --include-ignored")),
    (
        "full",
        "alpha",
        True,
        (
            BUILT,
            *LISTED,
            f"test --locked -p ng-a --test alpha {SKIPPED}",
            f"test --locked -p ng-a --lib --test beta {SKIPPED}",
            f"test --locked -p ng-a --doc {SKIPPED}",
            f"{DRIVER_TEST} -- --include-ignored",
        ),
    ),
    ("merge", "", True, ("test --locked -p ng-a", *LISTED, DRIVER_TEST)),
    ("changed", "", True, ("test --locked -p ng-a",)),
    ("full", "", False, ()),
    ("merge", "", False, ()),
)


NEXTEST_SKIP_CASES: tuple[tuple[str, str, bool, tuple[str, ...]], ...] = (
    ("full", "", True, (BUILT, *LISTED, f"test --locked -p ng-a {SKIPPED}", f"{DRIVER_TEST} -- --include-ignored")),
    ("merge", "", True, (f"{NEXTEST_RUN} -p ng-a", "test --locked -p ng-a --doc", *LISTED, DRIVER_TEST)),
    (
        "merge",
        "alpha",
        True,
        (
            f"{NEXTEST_RUN} -p ng-a --test alpha",
            f"{NEXTEST_RUN} -p ng-a --lib --test beta",
            "test --locked -p ng-a --doc",
            *LISTED,
            DRIVER_TEST,
        ),
    ),
    ("changed", "", True, (f"{NEXTEST_RUN} -p ng-a", "test --locked -p ng-a --doc")),
)


def skip_cases() -> list[Violation]:
    out = []
    for nextest, cases in (("0", SKIP_CASES), ("1", NEXTEST_SKIP_CASES)):
        for mode, first, helper_passes, want in cases:
            with tempfile.TemporaryDirectory(prefix="gate-skip-") as tmp:
                root = pathlib.Path(tmp)
                (root / STEPS).mkdir(parents=True)
                (root / SCRUB).parent.mkdir(parents=True)
                shutil.copyfile(ROOT / STEPS / "10-rust.sh", root / STEPS / "10-rust.sh")
                shutil.copyfile(ROOT / SCRUB, root / SCRUB)
                stub = root / "bin"
                stub.mkdir()
                names = "printf 'slow_one\\nslow_two\\n'" if helper_passes else "echo 'gate: refused'; exit 2"
                (stub / "python3").write_text(f'#!/bin/sh\ncase "$*" in *full-skips) {names} ;; esac\n', encoding="utf-8")
                (stub / "cargo").write_text(f"#!/bin/sh\necho \"$*\" >>'{tmp}/ran'\n", encoding="utf-8")
                if nextest == "1":
                    (stub / "cargo-nextest").write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
                for f in stub.iterdir():
                    f.chmod(0o755)
                env = {
                    **os.environ,
                    "PATH": f"{stub}:{os.environ['PATH']}",
                    "NG_GATE_MODE": mode,
                    "NG_GATE_CRATES": "ng-a",
                    "NG_GATE_FIRST": first,
                    "NG_GATE_REST": "beta" if first else "",
                    "NG_GATE_SMOKE": "",
                    "NG_GATE_NEXTEST": nextest,
                }
                env.pop("NG_GATE_TIMES", None)
                run = subprocess.run(["bash", str(root / STEPS / "10-rust.sh")], env=env, capture_output=True, text=True)
                ran = _read(root / "ran").splitlines() if (root / "ran").exists() else []
            got = tuple(line for line in ran if line.startswith(("test ", "nextest ")))
            if got != want or (run.returncode == 0) != helper_passes:
                what = (
                    f"a {mode} run (nextest={nextest})"
                    + (" with a first target" if first else "")
                    + ("" if helper_passes else ", refused")
                )
                out.append(
                    Violation(
                        "full-skips",
                        f"10-rust.sh in {what}",
                        f"exit {run.returncode}, cargo test {list(got)}; want {list(want)}",
                    )
                )
    return out


@dataclasses.dataclass(frozen=True)
class ListCase:
    what: str
    entry: str
    files: Mapping[str, str]
    want: tuple[str, ...]
    mode: Literal["full", "merge"] = "full"
    crate: str = "ng-a"
    lib: str = ""
    overlap: str = ""


LIST_DAY = '#[test]\n#[ignore = "a day"]\nfn a_day() {}\n'
LIST_FOLD = "#![allow(non_snake_case, uncommon_codepoints)]\n"
LIST_CASES: tuple[ListCase, ...] = (
    ListCase(
        "the entry's ignored test, taken once",
        "a_day",
        {"day.rs": LIST_DAY + "#[test]\nfn an_hour() {}\n"},
        ("10-rust: the skip leaves out 1 of 2 listed tests, each an entry's ignored test: a_day",),
    ),
    ListCase(
        "an entry that names no listed test",
        "a_week",
        {"day.rs": LIST_DAY + "#[test]\nfn an_hour() {}\n"},
        ("full-skips: a_week: the skip takes no listed test",),
    ),
    ListCase(
        "an entry whose test is not ignored",
        "a_day",
        {"day.rs": "#[test]\nfn a_day() {}\n"},
        ("full-skips: a_day: the skip takes a test that is not ignored",),
    ),
    ListCase(
        "a second test of the entry's whole name, made by a macro in another binary",
        "a_day",
        {"day.rs": LIST_DAY, "hour.rs": "macro_rules! made { ($n:ident) => { #[test] fn $n() {} }; }\nmade!(a_day);\n"},
        ("full-skips: a_day: the skip takes 2 tests of this whole name",),
    ),
    ListCase(
        "an inner #![ignore] before an ordinary test",
        "a_day",
        {"day.rs": "#![allow(unused_attributes)]\n#![ignore]\n\n#[test]\nfn a_day() {}\n"},
        ("full-skips: a_day: the skip takes a test that is not ignored",),
    ),
    ListCase(
        "a raw identifier",
        "type",
        {"day.rs": '#[test]\n#[ignore = "a day"]\nfn r#type() {}\n'},
        ("full-skips: type: the skip takes no listed test",),
    ),
    ListCase(
        "a character the compiler folds",
        "a_day_in_K",
        {
            "day.rs": LIST_FOLD + '#[test]\n#[ignore = "a day"]\nfn a_day_in_K() {}\n',
            "hour.rs": LIST_FOLD + "#[test]\nfn a_day_in_\u212a() {}\n",
        },
        ("full-skips: a_day_in_K: the skip takes 2 tests of this whole name",),
    ),
    ListCase(
        "a tests file another test file takes in with mod",
        "a_day",
        {"day.rs": LIST_DAY, "week.rs": "mod day;\n"},
        ("full-skips: day::a_day: still runs after the skip and ends in the entry `a_day`",),
    ),
    ListCase(
        "a crate whose doctests all merge, so rustdoc adds its timing line to each listing",
        "a_day",
        {"day.rs": LIST_DAY + "#[test]\nfn an_hour() {}\n"},
        ("10-rust: the skip leaves out 1 of 3 listed tests, each an entry's ignored test: a_day",),
        lib="/// ```\n/// assert!(true);\n/// ```\npub fn one() {}\n",
    ),
    ListCase(
        "an ordinary a_day in ng-b, with a merge run over ng-a alone in the same checkout between this run's "
        "listings and its comparison",
        "a_day",
        {"day.rs": LIST_DAY},
        (
            "10-rust: the skip leaves out 1 of 1 listed tests, each an entry's ignored test: a_day",
            "full-skips: a_day: the skip takes 2 tests of this whole name",
        ),
        overlap="#[test]\nfn a_day() {}\n",
    ),
    ListCase(
        "the entry's ignored test, taken once",
        "a_day",
        {"day.rs": LIST_DAY + "#[test]\nfn an_hour() {}\n"},
        ("10-rust: the skip leaves out 1 of 2 listed tests, each an entry's ignored test: a_day",),
        "merge",
    ),
    ListCase(
        "an entry that names no listed test",
        "a_week",
        {"day.rs": LIST_DAY + "#[test]\nfn an_hour() {}\n"},
        ("full-skips: a_week: the skip takes no listed test",),
        "merge",
    ),
    ListCase(
        "an entry of a crate the run does not list, and a listed test of its whole name",
        "a_day",
        {"day.rs": "#[test]\nfn a_day() {}\n"},
        ("full-skips: a_day: this run lists no test of ng-b, yet the skip takes 1 listed test(s) of this whole name",),
        "merge",
        "ng-b",
    ),
    ListCase(
        "an entry of a crate the run does not list, and no listed test of its whole name",
        "a_day",
        {"day.rs": "#[test]\nfn an_hour() {}\n"},
        (
            "10-rust: the skip leaves out 0 of 1 listed tests, each an entry's ignored test: none; entries whose crate "
            "this run does not list: a_day (ng-b)",
        ),
        "merge",
        "ng-b",
    ),
)


def list_cases() -> list[Violation]:
    out, cargo = [], shutil.which("cargo")
    for case in LIST_CASES:
        with tempfile.TemporaryDirectory(prefix="gate-list-") as tmp:
            base = pathlib.Path(tmp)
            root, stub, target = base / "repo", base / "bin", str(base / "target")
            for f in (f"{STEPS}/10-rust.sh", SCRUB, "tools/gate/gate.py", "rust-toolchain.toml"):
                (root / f).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(ROOT / f, root / f)
            (root / PATHS).write_text(
                f'schema = 1\nalways = []\ncrate_steps = []\n\n[[crate]]\nname = "{case.crate}"\n\n'
                f'[[crate.full_skip]]\ntest = "{case.entry}"\nreason = "a day"\n',
                encoding="utf-8",
            )
            libs = {"ng-a": case.lib} | ({"ng-b": case.overlap} if case.overlap else {})
            (root / "Cargo.toml").write_text(
                f"[workspace]\nmembers = {json.dumps([f'crates/{c}' for c in libs])}\nresolver = \"3\"\n",
                encoding="utf-8",
            )
            (root / "Cargo.lock").write_text(
                PROBE_LOCK + "".join(f'\n[[package]]\nname = "{c}"\nversion = "0.0.0"\n' for c in libs),
                encoding="utf-8",
            )
            for c, lib in libs.items():
                (root / f"crates/{c}/src").mkdir(parents=True)
                (root / f"crates/{c}/Cargo.toml").write_text(
                    f'[package]\nname = "{c}"\nversion = "0.0.0"\nedition = "2024"\n', encoding="utf-8"
                )
                (root / f"crates/{c}/src/lib.rs").write_text(lib, encoding="utf-8")
            (root / "crates/ng-a/tests").mkdir()
            for name, text in case.files.items():
                (root / "crates/ng-a/tests" / name).write_text(text, encoding="utf-8")
            stub.mkdir()
            (stub / "cargo").write_text(
                f"#!/bin/sh\necho \"$*\" >>'{tmp}/ran'\n"
                f"case \" $* \" in *' --list '* | *' --no-run '*) exec '{cargo}' \"$@\" ;; esac\n",
                encoding="utf-8",
            )
            merge_between = (
                f'case "$NG_GATE_MODE $*" in "full "*"gate.py full-skips "*) NG_GATE_MODE=merge NG_GATE_CRATES=ng-a '
                f"bash {STEPS}/10-rust.sh ;; esac\n"
            )
            (stub / "python3").write_text(
                "#!/bin/sh\n"
                + (merge_between if case.overlap else "")
                + f"case \"$*\" in *'gate.py full-skips'*) exec '{sys.executable}' \"$@\" ;; esac\n",
                encoding="utf-8",
            )
            for f in stub.iterdir():
                f.chmod(0o755)
            env = {
                **os.environ,
                "PATH": f"{stub}:{os.environ['PATH']}",
                "NG_GATE_MODE": case.mode,
                "NG_GATE_CRATES": " ".join(libs),
                "NG_GATE_FIRST": "",
                "NG_GATE_REST": "",
                "NG_GATE_SMOKE": "",
                "CARGO_TARGET_DIR": target,
                "CARGO_BUILD_BUILD_DIR": target,
            }
            env.pop("NG_GATE_TIMES", None)
            run = subprocess.run(["bash", str(root / STEPS / "10-rust.sh")], env=env, capture_output=True, text=True)
            ran = _read(base / "ran").splitlines() if (base / "ran").exists() else []
        passes = case.want[-1].startswith("10-rust: ")
        got = [line for line in run.stdout.splitlines() if line.startswith(("full-skips: ", "10-rust: the skip "))]
        pkgs = " ".join(f"-p {c}" for c in libs)
        if case.mode == "full":
            calls = (f"test --locked {pkgs} -- --include-ignored --exact --skip {case.entry}",)
        elif shutil.which("cargo-nextest") and os.environ.get("NG_GATE_NEXTEST", "1") != "0":
            calls = (f"{NEXTEST_RUN} {pkgs}", f"test --locked {pkgs} --doc")
        else:
            calls = (f"test --locked {pkgs}",)
        tests_before_check = case.mode == "merge"
        test_ran, want_ran = all(c in ran for c in calls), passes or tests_before_check
        if (
            len(got) != len(case.want)
            or not all(g == w if passes else g.startswith(w) for g, w in zip(got, case.want))
            or (run.returncode == 0) != passes
            or test_ran != want_ran
        ):
            out.append(
                Violation(
                    "full-skips",
                    f"10-rust.sh's {case.mode} run on {case.what}",
                    f"exit {run.returncode}, the test call {'ran' if test_ran else 'did not run'}, printed {got}, "
                    f"stderr ends {run.stderr.splitlines()[-1:]}; want {list(case.want)}, exit "
                    f"{'0' if passes else 'not 0'} and the test call {'run' if want_ran else 'not run'}",
                )
            )
    return out


@dataclasses.dataclass(frozen=True)
class ListingCase:
    what: str
    every: str
    skipped: str
    ignored: str
    want: tuple[str, ...]


def _listing(*binaries: tuple[str, ...]) -> str:
    return "".join(
        "".join(f"{name}: test\n" for name in names)
        + ("\n" if names else "")
        + f"{len(names)} test{'' if len(names) == 1 else 's'}, 0 benchmarks\n"
        for names in binaries
    )


LISTING_DOC = "src/lib.rs - one (line 1)"
LISTING_SEPARATED = (
    "all doctests ran in 0.12s; merged doctests compilation took 0.12s\u2028a_day: test\u20281 test, 0 benchmarks"
    "\u2028note.rs - note::one (line 1)"
)
LISTING_WIDE = "all doctests ran in \uff10.\uff11\uff12s; merged doctests compilation took \uff10.\uff11\uff11s\n"
LISTING_WIDE_COUNT = "\uff10 tests, \uff10 benchmarks\n"
LISTING_RETURNED = LISTING_SEPARATED.replace("\u2028", "\r")
LISTING_CASES: tuple[ListingCase, ...] = (
    ListingCase(
        "the entry's ignored test beside a doctest, taken once",
        _listing((), ("a_day", "an_hour"), (LISTING_DOC,)),
        _listing((), ("an_hour",), (LISTING_DOC,)),
        _listing((), ("a_day",), ()),
        ("10-rust: the skip leaves out 1 of 3 listed tests, each an entry's ignored test: a_day",),
    ),
    ListingCase(
        "a name listed more often under the skip than without it, which a build that changes between the calls "
        "can print",
        _listing(("a_day", "an_hour")),
        _listing(("an_hour",), ("an_hour",)),
        _listing(("a_day",)),
        ("full-skips: an_hour: the skip's listing lists it 2 time(s) and the listing of every test 1",),
    ),
    ListingCase(
        "an ignored test the listing of every test does not hold, which a build that changes between the calls "
        "can print",
        _listing(("a_day", "an_hour")),
        _listing(("an_hour",)),
        _listing(("a_day", "a_week")),
        ("full-skips: a_week: the ignored listing lists it 1 time(s) and the listing of every test 0",),
    ),
    ListingCase(
        "a second ignored test of the entry's name in the ignored listing alone, as a build that changes between "
        "the calls printed it",
        _listing((), ("a_day",), ()),
        _listing((), (), ()),
        _listing((), ("a_day",), ("a_day",)),
        (
            "full-skips: a_day: the ignored listing lists it 2 time(s) and the listing of every test 1",
            "full-skips: a_day: the ignored listing holds 2 tests of this whole name",
        ),
    ),
    ListingCase(
        "an ordinary a_day beside an ignored doctest in a file whose name holds U+2028 and listing text, as rustdoc "
        "lists it",
        _listing((), ("a_day",), (LISTING_SEPARATED,)),
        _listing((), (), (LISTING_SEPARATED,)),
        _listing((), (), (LISTING_SEPARATED,)),
        ("full-skips: a_day: the skip takes a test that is not ignored",),
    ),
    ListingCase(
        "an ordinary a_day beside an ignored doctest in a file whose name holds U+000D and listing text, as rustdoc "
        "lists it",
        _listing((), ("a_day",), (LISTING_RETURNED,)),
        _listing((), (), (LISTING_RETURNED,)),
        _listing((), (), (LISTING_RETURNED,)),
        ("full-skips: a_day: the skip takes a test that is not ignored",),
    ),
    ListingCase(
        "rustdoc's timing line in fullwidth digits, as a proc macro prints it while rustdoc lists the doctests",
        _listing((), ("a_day", "an_hour")) + LISTING_WIDE + _listing(("lib.rs - one (line 4)",)),
        _listing((), ("an_hour",)) + LISTING_WIDE + _listing(("lib.rs - one (line 4)",)),
        _listing((), ("a_day",)) + LISTING_WIDE + _listing(()),
        (f"gate: every:6: {LISTING_WIDE.strip()!r} is no line of a test listing",),
    ),
    ListingCase(
        "a count line in fullwidth digits, as a proc macro can print it while rustdoc lists the doctests",
        _listing((), ("a_day", "an_hour")) + LISTING_WIDE_COUNT + _listing(("lib.rs - one (line 4)",)),
        _listing((), ("an_hour",)) + LISTING_WIDE_COUNT + _listing(("lib.rs - one (line 4)",)),
        _listing((), ("a_day",)) + LISTING_WIDE_COUNT + _listing(()),
        (f"gate: every:6: {LISTING_WIDE_COUNT.strip()!r} is no line of a test listing",),
    ),
    ListingCase(
        "an entry ignored twice and taken once, which no stable build prints: for the comparison alone",
        _listing(("a_day",), ("a_day",)),
        _listing((), ("a_day",)),
        _listing(("a_day",), ("a_day",)),
        ("full-skips: a_day: the ignored listing holds 2 tests of this whole name",),
    ),
    ListingCase(
        "a taken test no entry names, which under --exact no stable build prints: for the comparison alone",
        _listing(("a_day", "an_hour")),
        _listing(()),
        _listing(("a_day",)),
        ("full-skips: an_hour: the skip takes it and no entry names it",),
    ),
    ListingCase(
        "a count line that does not add up: for the parser alone",
        "a_day: test\n\n2 tests, 0 benchmarks\n",
        _listing(()),
        _listing(("a_day",)),
        ("gate: every:3: '2 tests, 0 benchmarks' after 1 tests and 0 benchmarks",),
    ),
    ListingCase(
        "a line of cargo's own, which it prints on stderr: for the parser alone",
        "   Compiling ng-a v0.0.0\n" + _listing(("a_day",)),
        _listing(()),
        _listing(("a_day",)),
        ("gate: every:1: '   Compiling ng-a v0.0.0' is no line of a test listing",),
    ),
    ListingCase(
        "rustdoc's timing line with more after it: for the parser alone",
        _listing(("a_day",)) + "all doctests ran in 0.13s; merged doctests compilation took 0.13s, and more\n",
        _listing(()),
        _listing(("a_day",)),
        (
            "gate: every:4: 'all doctests ran in 0.13s; merged doctests compilation took 0.13s, and more' is no line "
            "of a test listing",
        ),
    ),
    ListingCase(
        "an empty listing: for the parser alone",
        "",
        _listing(()),
        _listing(("a_day",)),
        ("gate: every: a listing holds one binary at least, each closed by its count line",),
    ),
    ListingCase(
        "a name no count line closes: for the parser alone",
        _listing(("a_day",)) + "an_hour: test\n",
        _listing(()),
        _listing(("a_day",)),
        ("gate: every: a listing holds one binary at least, each closed by its count line",),
    ),
)


def listing_cases() -> list[Violation]:
    out = []
    with tempfile.TemporaryDirectory(prefix="gate-listing-") as tmp:
        root = pathlib.Path(tmp)
        (root / "tools/gate").mkdir(parents=True)
        shutil.copyfile(ROOT / "tools/gate/gate.py", root / "tools/gate/gate.py")
        (root / PATHS).write_text(
            'schema = 1\nalways = []\ncrate_steps = []\n\n[[crate]]\nname = "ng-a"\n\n'
            '[[crate.full_skip]]\ntest = "a_day"\nreason = "a day"\n',
            encoding="utf-8",
        )
        for case in LISTING_CASES:
            for name in ("every", "skipped", "ignored"):
                (root / name).write_text(getattr(case, name), encoding="utf-8")
            run = subprocess.run(
                [sys.executable, "-I", "tools/gate/gate.py", "full-skips", "every", "skipped", "ignored", "ng-a"],
                cwd=root,
                capture_output=True,
                text=True,
            )
            got = run.stdout.splitlines()
            code = 0 if case.want[0].startswith("10-rust: ") else 2 if case.want[0].startswith("gate: ") else 1
            if (
                run.returncode != code
                or len(got) != len(case.want)
                or not all(g.startswith(w) for g, w in zip(got, case.want))
            ):
                out.append(
                    Violation(
                        "full-skips",
                        f"the command fed the listings of {case.what}",
                        f"exit {run.returncode}, printed {got}; want exit {code} and {list(case.want)}",
                    )
                )
    return out


def mutants_dir_case() -> list[Violation]:
    out = []
    mutate = mutate_py()
    with _scratch_git(), tempfile.TemporaryDirectory(prefix="gate-mutants-dir-") as tmp:
        root = _fixture(pathlib.Path(tmp))
        folder = root / "tools/gate/mutants.d"
        folder.mkdir(parents=True)
        (folder / "00-base.toml").write_text(
            'test = "-p ng-a --test alpha"\n\n'
            '[[mutant]]\nname = "base-row"\npath = "crates/ng-a/src/one.rs"\nold = "a"\nnew = "b"\n',
            encoding="utf-8",
        )
        _git_z(root, "add", "tools/gate/mutants.d/00-base.toml")
        _git_z(root, *COMMIT, "base mutants dir")
        base_branch = git(root, "rev-parse", "--abbrev-ref", "HEAD") or "main"
        _git_z(root, "checkout", "-q", "-b", "branch-a")
        _commit(
            root,
            "tools/gate/mutants.d/branch-a.toml",
            '[[mutant]]\nname = "from-a"\npath = "crates/ng-a/src/one.rs"\nold = "a"\nnew = "c"\ntest = "-p ng-a --test alpha"\n',
        )
        _git_z(root, "checkout", "-q", base_branch)
        _git_z(root, "checkout", "-q", "-b", "branch-b")
        _commit(
            root,
            "tools/gate/mutants.d/branch-b.toml",
            '[[mutant]]\nname = "from-b"\npath = "crates/ng-a/src/one.rs"\nold = "a"\nnew = "d"\ntest = "-p ng-b --test beta"\n',
        )
        merged = subprocess.run(
            ["git", "-C", str(root), "-c", "user.name=gate", "-c", "user.email=gate@invalid", "-c", "commit.gpgsign=false",
             "merge", "--no-edit", "branch-a"],
            capture_output=True,
            text=True,
        )
        if merged.returncode != 0:
            return [Violation("sweep", "mutants.d merge", f"two branches conflicted: {merged.stdout + merged.stderr}")]
        rows = mutate.load_rows(folder, [])
        got_names = [r["name"] for r in rows]
        if got_names != ["base-row", "from-a", "from-b"]:
            out.append(Violation("sweep", "mutants.d order", f"loaded {got_names}; want ['base-row', 'from-a', 'from-b']"))
        checked = subprocess.run(
            [sys.executable, "-I", MUTATE, "tools/gate/mutants.d", "--check"],
            cwd=root,
            capture_output=True,
            text=True,
        )
        if checked.returncode != 0 or "3 of 3 rows apply" not in checked.stdout:
            out.append(Violation("sweep", "mutants.d --check", f"exit {checked.returncode}: {checked.stdout + checked.stderr}"))
        dup = pathlib.Path(tmp) / "dup"
        dup.mkdir()
        (dup / "00.toml").write_text(
            '[[mutant]]\nname = "same"\npath = "a"\nold = "x"\nnew = "y"\ntest = "-p ng-a --test alpha"\n', encoding="utf-8"
        )
        (dup / "01.toml").write_text(
            '[[mutant]]\nname = "same"\npath = "b"\nold = "x"\nnew = "y"\ntest = "-p ng-a --test alpha"\n', encoding="utf-8"
        )
        try:
            mutate.load_rows(dup, [])
            out.append(Violation("sweep", "mutants.d duplicate", "accepted duplicate row name across files"))
        except SystemExit:
            pass
        junk = pathlib.Path(tmp) / "junk"
        junk.mkdir()
        (junk / "notes.txt").write_text("hi\n", encoding="utf-8")
        try:
            mutate.load_rows(junk, [])
            out.append(Violation("sweep", "mutants.d non-TOML", "accepted non-.toml entry in directory"))
        except SystemExit:
            pass
        link_root = pathlib.Path(tmp) / "link_repo"
        link_dir = link_root / MUTANTS
        link_dir.mkdir(parents=True)
        (link_dir / "link.toml").symlink_to(folder / "00-base.toml")
        try:
            mutate.load_rows(link_dir, [])
            out.append(Violation("sweep", "mutants.d symlink", "load_rows accepted a symlinked .toml entry"))
        except SystemExit:
            pass
        try:
            mutant_tests(link_root)
            out.append(Violation("sweep", "mutants.d symlink", "mutant_tests accepted a symlinked .toml entry"))
        except GateError:
            pass
        empty = pathlib.Path(tmp) / "empty"
        empty.mkdir()
        try:
            mutate.load_rows(empty, [])
            out.append(Violation("sweep", "mutants.d empty", "accepted empty directory"))
        except SystemExit:
            pass
    return out


def touched_cases() -> list[Violation]:
    out = []
    mutate = mutate_py()
    with tempfile.TemporaryDirectory(prefix="gate-touched-") as tmp:
        root = pathlib.Path(tmp)
        fixture_files = {
            "crates/ng-v/src/lib.rs": "",
            "crates/ng-v/src/day/tests.rs": "",
            "crates/ng-v/src/window.rs": "",
            "crates/ng-v/src/other.rs": "",
            "crates/ng-v/tests/body_run.rs": "#[test] fn a_test() {}\n",
            "crates/ng-v/tests/arena.rs": "#[test] fn a_test() {}\n",
            "crates/ng-v/tests/closure_rounding.rs": "#[test] fn a_test() {}\n",
            "crates/ng-v/tests/arena_body.rs": "#[test] fn a_test() {}\n",
            "crates/ng-v/tests/rhythm_certificate.rs": "mod certificate_oracle;\n#[test] fn a_test() {}\n",
            "crates/ng-v/tests/certificate_oracle/mod.rs": "mod helper;\n",
            "crates/ng-v/tests/certificate_oracle/helper.rs": "pub fn help() {}\n",
            "crates/ng-v/tests/alpha.rs": "mod common;\n#[test] fn a_test() {}\n",
            "crates/ng-v/tests/common.rs": "pub fn helper() {}\n",
            "crates/ng-v/tests/beta.rs": "#[test] fn a_test() {}\n",
            "crates/ng-v/tests/path_user.rs": '#[path = "shared.rs"]\nmod shared;\n#[test] fn a_test() {}\n',
            "crates/ng-v/tests/shared.rs": "pub fn helper() {}\n",
            "crates/ng-v/tests/dynamic_path.rs": '#[path = concat!("a", ".rs")]\nmod a;\n#[test] fn a_test() {}\n',
            "crates/ng-v/tests/inline_user.rs": "mod inline_common;\n#[test] fn a_test() {}\n",
            "crates/ng-v/tests/inline_common/mod.rs": "mod nested { pub mod helper; }\n",
            "crates/ng-v/tests/inline_common/nested/helper.rs": "pub fn help() {}\n",
            "crates/ng-v/tests/cfg_attr_user.rs": '#[cfg_attr(test, path = "shared.rs")]\nmod shared;\n#[test] fn a_test() {}\n',
            "crates/ng-v/tests/dir_path_user.rs": '#[path = "certificate_oracle"]\nmod oracle;\n#[test] fn a_test() {}\n',
            "crates/ng-c/src/lib.rs": "",
            "crates/ng-c/src/evaluate/terms.rs": "",
            "crates/ng-c/src/scope.rs": "",
        }
        for rel, body in fixture_files.items():
            p = root / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(body, encoding="utf-8")
        cases = (
            (
                "lib test in separate src/mod/tests.rs",
                {"path": "crates/ng-v/src/day/judge.rs", "test": "-p ng-v --lib day::tests::slow_stay"},
                {"crates/ng-v/src/day/tests.rs"},
                True,
            ),
            (
                "lib test in unrelated src module",
                {"path": "crates/ng-v/src/day/judge.rs", "test": "-p ng-v --lib day::tests::slow_stay"},
                {"crates/ng-v/src/window.rs"},
                False,
            ),
            (
                "lib test when crate lib.rs changes",
                {"path": "crates/ng-v/src/day/judge.rs", "test": "-p ng-v --lib day::tests::slow_stay"},
                {"crates/ng-v/src/lib.rs"},
                True,
            ),
            (
                "lib bare-name filter fails closed to any src file",
                {"path": "crates/ng-c/src/anatomy.rs", "test": "-p ng-c --lib a_bare_test_name"},
                {"crates/ng-c/src/scope.rs"},
                True,
            ),
            (
                "lib unknown substring module fails closed to any src file",
                {"path": "crates/ng-c/src/law.rs", "test": "-p ng-c --lib terms::a_refusal"},
                {"crates/ng-c/src/evaluate/terms.rs"},
                True,
            ),
            (
                "test binary hit by its own file",
                {"path": "crates/ng-c/src/heat.rs", "test": "-p ng-v --test body_run a_test"},
                {"crates/ng-v/tests/body_run.rs"},
                True,
            ),
            (
                "test binary untouched by sibling test binary",
                {"path": "crates/ng-v/src/arena.rs", "test": "-p ng-v --test arena a_test"},
                {"crates/ng-v/tests/body_run.rs"},
                False,
            ),
            (
                "test binary hit by top-level helper via mod common",
                {"path": "crates/ng-v/src/other.rs", "test": "-p ng-v --test alpha a_test"},
                {"crates/ng-v/tests/common.rs"},
                True,
            ),
            (
                "test binary untouched by unimported top-level helper",
                {"path": "crates/ng-v/src/other.rs", "test": "-p ng-v --test beta a_test"},
                {"crates/ng-v/tests/common.rs"},
                False,
            ),
            (
                "test binary hit by top-level helper via #[path]",
                {"path": "crates/ng-v/src/other.rs", "test": "-p ng-v --test path_user a_test"},
                {"crates/ng-v/tests/shared.rs"},
                True,
            ),
            (
                "missing or renamed test binary fails closed to tests/",
                {"path": "crates/ng-v/src/other.rs", "test": "-p ng-v --test renamed_away a_test"},
                {"crates/ng-v/tests/beta.rs"},
                True,
            ),
            (
                "lib test untouched by integration test file",
                {"path": "crates/ng-v/src/window.rs", "test": "-p ng-v --lib window::tests::honest"},
                {"crates/ng-v/tests/body_run.rs"},
                False,
            ),
            (
                "test binary hit by shared helper subdir under tests/",
                {"path": "crates/ng-v/src/cert.rs", "test": "-p ng-v --test rhythm_certificate a_test"},
                {"crates/ng-v/tests/certificate_oracle/mod.rs"},
                True,
            ),
            (
                "test binary hit transitively by helper submodule under tests/",
                {"path": "crates/ng-v/src/cert.rs", "test": "-p ng-v --test rhythm_certificate a_test"},
                {"crates/ng-v/tests/certificate_oracle/helper.rs"},
                True,
            ),
            (
                "test binary untouched by unimported helper subdir under tests/",
                {"path": "crates/ng-v/src/other.rs", "test": "-p ng-v --test beta a_test"},
                {"crates/ng-v/tests/certificate_oracle/mod.rs"},
                False,
            ),
            (
                "test binary untouched by unimported helper submodule under tests/",
                {"path": "crates/ng-v/src/other.rs", "test": "-p ng-v --test beta a_test"},
                {"crates/ng-v/tests/certificate_oracle/helper.rs"},
                False,
            ),
            (
                "test binary hit by declared missing helper subdir under tests/",
                {"path": "crates/ng-v/src/other.rs", "test": "-p ng-v --test alpha a_test"},
                {"crates/ng-v/tests/common/mod.rs"},
                True,
            ),
            (
                "unresolved test binary fails closed to helper subdir under tests/",
                {"path": "crates/ng-v/src/other.rs", "test": "-p ng-v --test dynamic_path a_test"},
                {"crates/ng-v/tests/certificate_oracle/mod.rs"},
                True,
            ),
            (
                "missing test binary fails closed to helper subdir under tests/",
                {"path": "crates/ng-v/src/other.rs", "test": "-p ng-v --test renamed_away a_test"},
                {"crates/ng-v/tests/certificate_oracle/mod.rs"},
                True,
            ),
            (
                "inline module in helper fails closed to tests/",
                {"path": "crates/ng-v/src/other.rs", "test": "-p ng-v --test inline_user a_test"},
                {"crates/ng-v/tests/inline_common/nested/helper.rs"},
                True,
            ),
            (
                "cfg_attr path in test fails closed to tests/",
                {"path": "crates/ng-v/src/other.rs", "test": "-p ng-v --test cfg_attr_user a_test"},
                {"crates/ng-v/tests/shared.rs"},
                True,
            ),
            (
                "directory #[path] in test fails closed to tests/",
                {"path": "crates/ng-v/src/other.rs", "test": "-p ng-v --test dir_path_user a_test"},
                {"crates/ng-v/tests/certificate_oracle/helper.rs"},
                True,
            ),
            (
                "whole test binary without filter",
                {"path": "crates/ng-v/src/closure.rs", "test": "-p ng-v --test closure_rounding"},
                {"crates/ng-v/tests/closure_rounding.rs"},
                True,
            ),
            (
                "whole test binary untouched by sibling",
                {"path": "crates/ng-v/src/closure.rs", "test": "-p ng-v --test closure_rounding"},
                {"crates/ng-v/tests/body_run.rs"},
                False,
            ),
            (
                "release test binary scoped to its own file",
                {"path": "crates/ng-c/src/a.rs", "test": "--release -p ng-v --test arena_body a_test"},
                {"crates/ng-v/tests/arena_body.rs"},
                True,
            ),
            (
                "release test binary untouched by sibling",
                {"path": "crates/ng-c/src/a.rs", "test": "--release -p ng-v --test arena_body a_test"},
                {"crates/ng-v/tests/body_run.rs"},
                False,
            ),
            (
                "doctest hit by any crate src file",
                {"path": "crates/ng-c/src/law.rs", "test": "--doc -p ng-c"},
                {"crates/ng-c/src/scope.rs"},
                True,
            ),
            (
                "doctest untouched by crate integration test",
                {"path": "crates/ng-c/src/law.rs", "test": "--doc -p ng-c"},
                {"crates/ng-c/tests/scopes.rs"},
                False,
            ),
            (
                "crate Cargo.toml edit fails closed",
                {"path": "crates/ng-c/src/law.rs", "test": "-p ng-v --test arena a_test"},
                {"crates/ng-v/Cargo.toml"},
                True,
            ),
            (
                "unknown target flag fails closed",
                {"path": "crates/ng-c/src/law.rs", "test": "-p ng-v --tests a_test"},
                {"crates/ng-v/tests/body_run.rs"},
                True,
            ),
            (
                "mutated path always touched",
                {"path": "crates/ng-c/src/law.rs", "test": "-p ng-v --test arena a_test"},
                {"crates/ng-c/src/law.rs"},
                True,
            ),
        )
        for what, row, changed, want in cases:
            got = mutate.touched(row, changed, root=root)
            if got != want:
                out.append(Violation("sweep", f"touched: {what}", f"returned {got}; want {want}"))
    with _scratch_git(), tempfile.TemporaryDirectory(prefix="gate-rename-") as tmp:
        repo = _fixture(pathlib.Path(tmp))
        _git_z(repo, "mv", "crates/ng-a/tests/alpha.rs", "crates/ng-a/tests/alpha_renamed.rs")
        _git_z(repo, "-c", "core.hooksPath=/dev/null", *COMMIT, "rename alpha")
        ran = subprocess.run(
            [sys.executable, "-I", MUTATE, "mutants.toml", "--since", "HEAD~1", "--check"],
            cwd=repo,
            capture_output=True,
            text=True,
        )
        if ran.returncode != 0 or "1 of 1 rows apply" not in ran.stdout:
            out.append(
                Violation(
                    "sweep",
                    "touched: renamed test file",
                    f"exit {ran.returncode}, stdout={ran.stdout!r}; --since must select renamed test target",
                )
            )
    return out


PARALLEL_TABLE = """\
[[mutant]]
name = "r0"
path = "crates/ng-a/src/one.rs"
old = "a"
new = "b"
test = "-p ng-a --test alpha"

[[mutant]]
name = "r1"
path = "crates/ng-a/src/one.rs"
old = "a"
new = "c"
test = "-p ng-a --test alpha"

[[mutant]]
name = "r2"
path = "crates/ng-a/src/one.rs"
old = "a"
new = "d"
test = "-p ng-b --test beta"

[[mutant]]
name = "r3"
path = "crates/ng-a/src/one.rs"
old = "a"
new = "e"
test = "-p ng-b --test beta"
"""


def parallel_case() -> list[Violation]:
    out = []
    real_cargo = shutil.which("cargo") or "cargo"
    with _scratch_git(), tempfile.TemporaryDirectory(prefix="gate-parallel-") as tmp:
        root = _fixture(pathlib.Path(tmp))
        _commit(root, "parallel.toml", PARALLEL_TABLE)
        stub = pathlib.Path(tmp) / "bin"
        stub.mkdir()
        meta_log = pathlib.Path(tmp) / "meta.log"
        parity_script = (
            f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n"
            f"case \"$*\" in *--no-run*) exit 0 ;; esac\n"
            f"v=$(cat crates/ng-a/src/one.rs)\n"
            f"if [ \"$v\" != a ]; then printf '%s|%s|%s\\n' \"$v\" \"$CARGO_TARGET_DIR\" \"${{CARGO_BUILD_JOBS:-}}\" >>'{meta_log}'; fi\n"
            "case \"$v\" in\n"
            "  a) echo 'test t ... ok'; exit 0 ;;\n"
            "  b) sleep 0.4; echo 'test alpha::t ... FAILED'; exit 101 ;;\n"
            "  c) echo 'error[E0308]: mismatched types'; exit 101 ;;\n"
            "  d) echo 'test beta::t ... FAILED'; exit 101 ;;\n"
            "  e) echo 'test beta::t2 ... FAILED'; exit 101 ;;\n"
            "esac\n"
        )
        (stub / "cargo").write_text(parity_script, encoding="utf-8")
        (stub / "cargo").chmod(0o755)
        env = {**os.environ, "PATH": f"{stub}:{os.environ['PATH']}"}
        env.pop("CARGO_BUILD_JOBS", None)
        env.pop("NG_MUTATE_JOBS", None)
        serial = subprocess.run(
            [sys.executable, "-I", MUTATE, "parallel.toml", "--jobs", "1"],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
        )
        meta_log.unlink(missing_ok=True)
        parallel = subprocess.run(
            [sys.executable, "-I", MUTATE, "parallel.toml", "--jobs", "2", "--build-jobs", "2"],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
        )
        def verdicts_of(text: str) -> list[tuple[str, str]]:
            return [
                (m[1].rstrip(), m[2])
                for line in text.splitlines()
                if (m := VERDICT_LINE.match(line)) and m[1].rstrip() in VERDICTS
            ]

        if serial.returncode != 0 or parallel.returncode != 0:
            out.append(Violation("sweep", "parallel parity", f"serial {serial.returncode}, parallel {parallel.returncode}"))
        elif verdicts_of(serial.stdout) != verdicts_of(parallel.stdout):
            out.append(
                Violation(
                    "sweep",
                    "parallel parity",
                    f"serial {verdicts_of(serial.stdout)} != parallel {verdicts_of(parallel.stdout)}",
                )
            )
        recorded = [line.split("|") for line in (_read(meta_log).splitlines() if meta_log.exists() else [])]
        targets = {entry[1] for entry in recorded if len(entry) == 3}
        jobs = {entry[2] for entry in recorded if len(entry) == 3}
        if len(targets) < 2 or jobs != {"2"}:
            out.append(Violation("sweep", "parallel isolation", f"targets={sorted(targets)}, build_jobs={sorted(jobs)}"))
        if (root / "target/mutate/lanes").exists():
            out.append(Violation("sweep", "parallel cleanup", "target/mutate/lanes remained after exit"))

        pids_file = pathlib.Path(tmp) / "stop.pids"
        stop_script = (
            f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n"
            f"case \"$*\" in *--no-run*) exit 0 ;; esac\n"
            "v=$(cat crates/ng-a/src/one.rs)\n"
            "case \"$v\" in\n"
            "  a) echo 'test t ... ok'; exit 0 ;;\n"
            "  b) sleep 0.4; echo 'test alpha::t ... FAILED'; exit 101 ;;\n"
            "  c) echo 'test alpha::t ... ok'; exit 0 ;;\n"
            f"  d) echo $$ >>'{pids_file}'; sleep 60 ;;\n"
            f"  e) echo $$ >>'{pids_file}'; sleep 60 ;;\n"
            "esac\n"
        )
        (stub / "cargo").write_text(stop_script, encoding="utf-8")
        (stub / "cargo").chmod(0o755)
        log = io.StringIO()
        with mock.patch.dict(os.environ, env, clear=True), contextlib.redirect_stdout(log):
            cmd = [sys.executable, "-I", str(root / MUTATE), str(root / "parallel.toml"), "--jobs", "2", "--stop-on-fail"]
            code = sweep(cmd, ("r0", "r1", "r2", "r3"), 0)
        if code != 1 or "40-mutants: the sweep stops at r1, SURVIVED. Rows not run: 2" not in log.getvalue().splitlines():
            out.append(Violation("sweep", "parallel first-stop", f"exit {code}, log tail {log.getvalue().splitlines()[-3:]}"))
        if (root / "target/mutate/lanes").exists():
            out.append(Violation("sweep", "parallel stop cleanup", "target/mutate/lanes remained after gate sweep stopped"))
        if pids_file.exists():
            time.sleep(0.1)
            for raw_pid in _read(pids_file).splitlines():
                if raw_pid.isdigit():
                    with contextlib.suppress(ProcessLookupError):
                        os.kill(int(raw_pid), 0)
                        out.append(Violation("sweep", "parallel orphan process", f"stub pid {raw_pid} stayed alive after stop"))

        cancel_pids = pathlib.Path(tmp) / "cancel.pids"
        cancel_script = (
            f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n"
            f"case \"$*\" in *--no-run*) exit 0 ;; esac\n"
            "v=$(cat crates/ng-a/src/one.rs)\n"
            "case \"$v\" in\n"
            "  a) echo 'test t ... ok'; exit 0 ;;\n"
            "  b) echo 'test alpha::t ... FAILED'; exit 101 ;;\n"
            "  c) sleep 0.3; echo 'test alpha::t ... ok'; exit 0 ;;\n"
            f"  d) echo $$ >>'{cancel_pids}'; sleep 60 ;;\n"
            f"  e) echo $$ >>'{cancel_pids}'; sleep 60 ;;\n"
            "esac\n"
        )
        (stub / "cargo").write_text(cancel_script, encoding="utf-8")
        (stub / "cargo").chmod(0o755)
        direct_stop = subprocess.run(
            [sys.executable, "-I", MUTATE, "parallel.toml", "--jobs", "2", "--stop-on-fail"],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
            timeout=10,
        )
        if (
            direct_stop.returncode != 1
            or verdicts_of(direct_stop.stdout) != [("CAUGHT", "r0"), ("SURVIVED", "r1")]
            or (root / "target/mutate/lanes").exists()
        ):
            out.append(
                Violation(
                    "sweep",
                    "parallel direct stop-on-fail",
                    f"exit {direct_stop.returncode}, verdicts={verdicts_of(direct_stop.stdout)}, lanes={(root / 'target/mutate/lanes').exists()}",
                )
            )
        if cancel_pids.exists():
            time.sleep(0.1)
            for raw_pid in _read(cancel_pids).splitlines():
                if raw_pid.isdigit():
                    with contextlib.suppress(ProcessLookupError):
                        os.kill(int(raw_pid), 0)
                        out.append(Violation("sweep", "parallel cancel orphan", f"stub pid {raw_pid} stayed alive after cancel"))

        mutate = mutate_py()
        cap2 = max(1, (os.cpu_count() or 1) // 2)
        if mutate.effective_build_jobs({"CARGO_BUILD_JOBS": "999"}, 2, None) != cap2:
            out.append(Violation("sweep", "inherited build jobs cap", "did not cap oversized CARGO_BUILD_JOBS"))
        if mutate.effective_build_jobs({"CARGO_BUILD_JOBS": "1"}, 2, None) != 1:
            out.append(Violation("sweep", "inherited build jobs floor", "did not keep stricter CARGO_BUILD_JOBS=1"))

        not_applied_calls = pathlib.Path(tmp) / "na.calls"
        (stub / "cargo").write_text(
            f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n"
            f"echo \"$*\" >>'{not_applied_calls}'\nexit 0\n",
            encoding="utf-8",
        )
        (stub / "cargo").chmod(0o755)
        na_toml = pathlib.Path(tmp) / "na.toml"
        na_toml.write_text(
            '[[mutant]]\nname = "na0"\npath = "crates/ng-a/src/one.rs"\nold = "missing"\nnew = "b"\ntest = "-p ng-a --test alpha"\n'
            '[[mutant]]\nname = "na1"\npath = "crates/ng-a/src/one.rs"\nold = "a"\nnew = "b"\ntest = "-p ng-a --test alpha"\n',
            encoding="utf-8",
        )
        na_run = subprocess.run(
            [sys.executable, "-I", MUTATE, str(na_toml), "--jobs", "2", "--stop-on-fail"],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
        )
        if na_run.returncode != 1 or verdicts_of(na_run.stdout) != [("NOT APPLIED", "na0")] or not_applied_calls.exists():
            out.append(
                Violation(
                    "sweep",
                    "stop-on-fail NOT APPLIED",
                    f"exit {na_run.returncode}, verdicts={verdicts_of(na_run.stdout)}, ran_cargo={not_applied_calls.exists()}",
                )
            )

        base_hits = pathlib.Path(tmp) / "base.hits"
        build_script = (
            f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n"
            f"case \"$*\" in *--no-run*) exit 0 ;; esac\n"
            "v=$(cat crates/ng-a/src/one.rs)\n"
            f"if [ \"$v\" = a ]; then echo 1 >>'{base_hits}'; echo 'test t ... ok'; exit 0; fi\n"
            "echo 'error[E0308]: mismatched types'; exit 101\n"
        )
        (stub / "cargo").write_text(build_script, encoding="utf-8")
        (stub / "cargo").chmod(0o755)
        with mock.patch.dict(os.environ, env, clear=True), contextlib.redirect_stdout(io.StringIO()):
            tested(["-p", "ng-a", "-p", "ng-b"], root)
        dedup = subprocess.run(
            [sys.executable, "-I", MUTATE, "parallel.toml", "--jobs", "2", "--tested", str(root / TESTED)],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
        )
        hits = len(_read(base_hits).splitlines()) if base_hits.exists() else 0
        if dedup.returncode != 0 or hits != 2:
            out.append(Violation("sweep", "parallel skipped baseline dedup", f"exit {dedup.returncode}, base_hits={hits} (want 2: one per test)"))

        rank_script = (
            f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n"
            f"case \"$*\" in *--no-run*) exit 0 ;; esac\n"
            "v=$(cat crates/ng-a/src/one.rs)\n"
            "case \"$v\" in\n"
            "  a) echo 'running 0 tests'; exit 0 ;;\n"
            "  b) sleep 0.3; echo 'test alpha::t ... ok'; exit 0 ;;\n"
            "  c) echo 'error[E0308]: mismatched types'; exit 101 ;;\n"
            "  *) echo 'test t ... FAILED'; exit 101 ;;\n"
            "esac\n"
        )
        (stub / "cargo").write_text(rank_script, encoding="utf-8")
        (stub / "cargo").chmod(0o755)
        rank_surv = subprocess.run(
            [sys.executable, "-I", MUTATE, "parallel.toml", "--jobs", "2", "--stop-on-fail", "--tested", str(root / TESTED)],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
        )
        if rank_surv.returncode != 1 or verdicts_of(rank_surv.stdout) != [("SURVIVED", "r0")] or "must pass some test" in rank_surv.stderr:
            out.append(
                Violation(
                    "sweep",
                    "recovery baseline rank order",
                    f"exit {rank_surv.returncode}, verdicts={verdicts_of(rank_surv.stdout)}, stderr={rank_surv.stderr!r}",
                )
            )
        (stub / "cargo").write_text(rank_script.replace("ok'; exit 0", "FAILED'; exit 101"), encoding="utf-8")
        (stub / "cargo").chmod(0o755)
        rank_caught = subprocess.run(
            [sys.executable, "-I", MUTATE, "parallel.toml", "--jobs", "2", "--stop-on-fail", "--tested", str(root / TESTED)],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
        )
        if rank_caught.returncode != 1 or verdicts_of(rank_caught.stdout) != [("CAUGHT", "r0")] or "must pass some test" not in rank_caught.stderr:
            out.append(
                Violation(
                    "sweep",
                    "recovery baseline refusal after earlier CAUGHT",
                    f"exit {rank_caught.returncode}, verdicts={verdicts_of(rank_caught.stdout)}, stderr={rank_caught.stderr!r}",
                )
            )

        exc_script = (
            f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n"
            f"case \"$*\" in *--no-run*) exit 0 ;; esac\n"
            "v=$(cat crates/ng-a/src/one.rs)\n"
            "case \"$v\" in\n"
            "  a) echo 'test t ... ok'; exit 0 ;;\n"
            "  b) chmod 0444 crates/ng-a/src/one.rs; echo 'test alpha::t ... FAILED'; exit 101 ;;\n"
            "  *) echo 'test t ... FAILED'; exit 101 ;;\n"
            "esac\n"
        )
        (stub / "cargo").write_text(exc_script, encoding="utf-8")
        (stub / "cargo").chmod(0o755)
        exc_run = subprocess.run(
            [sys.executable, "-I", MUTATE, "parallel.toml", "--jobs", "2"],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
        )
        if exc_run.returncode == 0 or "PermissionError" not in exc_run.stderr:
            out.append(
                Violation(
                    "sweep",
                    "parallel worker exception propagation",
                    f"exit {exc_run.returncode}, stderr={exc_run.stderr!r}; worker exception must fail sweep",
                )
            )

        lpt_toml = pathlib.Path(tmp) / "lpt.toml"
        lpt_toml.write_text(PARALLEL_TABLE + "budget = 1000\n", encoding="utf-8")
        lpt_order = pathlib.Path(tmp) / "lpt.order"
        lpt_script = (
            f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n"
            f"case \"$*\" in *--no-run*) exit 0 ;; esac\n"
            "v=$(cat crates/ng-a/src/one.rs)\n"
            f"if [ \"$v\" != a ]; then echo \"$v\" >>'{lpt_order}'; fi\n"
            "case \"$v\" in\n"
            "  a) echo 'test t ... ok'; exit 0 ;;\n"
            "  b) sleep 0.2; echo 'test alpha::t ... FAILED'; exit 101 ;;\n"
            "  c) echo 'error[E0308]: mismatched types'; exit 101 ;;\n"
            "  d) echo 'test beta::t ... FAILED'; exit 101 ;;\n"
            "  e) sleep 0.4; echo 'test beta::t2 ... FAILED'; exit 101 ;;\n"
            "esac\n"
        )
        (stub / "cargo").write_text(lpt_script, encoding="utf-8")
        (stub / "cargo").chmod(0o755)
        lpt_run = subprocess.run(
            [sys.executable, "-I", MUTATE, str(lpt_toml), "--jobs", "2"],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
        )
        dispatched = _read(lpt_order).splitlines() if lpt_order.exists() else []
        if (
            lpt_run.returncode != 0
            or set(dispatched[:2]) != {"e", "b"}
            or verdicts_of(lpt_run.stdout)
            != [("CAUGHT", "r0"), ("CAUGHT at build", "r1"), ("CAUGHT", "r2"), ("CAUGHT", "r3")]
        ):
            out.append(
                Violation(
                    "sweep",
                    "parallel LPT dispatch and table-order flush",
                    f"exit {lpt_run.returncode}, dispatched={dispatched}, verdicts={verdicts_of(lpt_run.stdout)}",
                )
            )

        lpt_stop_script = (
            f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n"
            f"case \"$*\" in *--no-run*) exit 0 ;; esac\n"
            "v=$(cat crates/ng-a/src/one.rs)\n"
            "case \"$v\" in\n"
            "  a) echo 'test t ... ok'; exit 0 ;;\n"
            "  b) sleep 0.2; echo 'test alpha::t ... FAILED'; exit 101 ;;\n"
            "  c) sleep 0.3; echo 'test alpha::t ... ok'; exit 0 ;;\n"
            "  d) sleep 60 ;;\n"
            "  e) echo 'test beta::t2 ... ok'; exit 0 ;;\n"
            "esac\n"
        )
        (stub / "cargo").write_text(lpt_stop_script, encoding="utf-8")
        (stub / "cargo").chmod(0o755)
        lpt_stop = subprocess.run(
            [sys.executable, "-I", MUTATE, str(lpt_toml), "--jobs", "2", "--stop-on-fail"],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
            timeout=10,
        )
        if lpt_stop.returncode != 1 or verdicts_of(lpt_stop.stdout) != [("CAUGHT", "r0"), ("SURVIVED", "r1")]:
            out.append(
                Violation(
                    "sweep",
                    "parallel LPT stop-on-fail keeps earlier failure",
                    f"exit {lpt_stop.returncode}, verdicts={verdicts_of(lpt_stop.stdout)}",
                )
            )

        lpt_cancel_pids = pathlib.Path(tmp) / "lpt_cancel.pids"
        lpt_cancel_script = (
            f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n"
            f"case \"$*\" in *--no-run*) exit 0 ;; esac\n"
            "v=$(cat crates/ng-a/src/one.rs)\n"
            "case \"$v\" in\n"
            "  a) echo 'test t ... ok'; exit 0 ;;\n"
            "  b) echo 'test alpha::t ... FAILED'; exit 101 ;;\n"
            "  c) sleep 0.2; echo 'test alpha::t ... ok'; exit 0 ;;\n"
            "  d) sleep 60 ;;\n"
            f"  e) echo $$ >>'{lpt_cancel_pids}'; sleep 60 ;;\n"
            "esac\n"
        )
        (stub / "cargo").write_text(lpt_cancel_script, encoding="utf-8")
        (stub / "cargo").chmod(0o755)
        lpt_cancel = subprocess.run(
            [sys.executable, "-I", MUTATE, str(lpt_toml), "--jobs", "2", "--stop-on-fail"],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
            timeout=10,
        )
        if lpt_cancel.returncode != 1 or verdicts_of(lpt_cancel.stdout) != [("CAUGHT", "r0"), ("SURVIVED", "r1")]:
            out.append(
                Violation(
                    "sweep",
                    "parallel LPT stop-on-fail cancels slow high-rank row",
                    f"exit {lpt_cancel.returncode}, verdicts={verdicts_of(lpt_cancel.stdout)}",
                )
            )
        if lpt_cancel_pids.exists():
            time.sleep(0.1)
            for raw_pid in _read(lpt_cancel_pids).splitlines():
                if raw_pid.isdigit():
                    with contextlib.suppress(ProcessLookupError):
                        os.kill(int(raw_pid), 0)
                        out.append(
                            Violation("sweep", "parallel LPT cancel orphan", f"stub pid {raw_pid} stayed alive after cancel")
                        )

        with mock.patch.dict(os.environ, {"NG_MUTATE_JOBS": "5"}):
            if mutate.choose_lanes(None, 3, pathlib.Path(tmp)) != 3:
                out.append(Violation("sweep", "NG_MUTATE_JOBS omitted --jobs", "did not honor NG_MUTATE_JOBS when --jobs omitted"))
            if mutate.choose_lanes(mutate.parse_jobs("auto"), 3, pathlib.Path(tmp)) != 1:
                out.append(Violation("sweep", "explicit --jobs auto over NG_MUTATE_JOBS", "NG_MUTATE_JOBS overrode --jobs auto"))

        lpt_refuse_toml = pathlib.Path(tmp) / "lpt_refuse.toml"
        lpt_refuse_toml.write_text(
            '[[mutant]]\nname = "r0"\npath = "crates/ng-a/src/one.rs"\nold = "a"\nnew = "b"\ntest = "-p ng-a --test alpha"\n\n'
            '[[mutant]]\nname = "r1"\npath = "crates/ng-a/src/one.rs"\nold = "a"\nnew = "c"\ntest = "-p ng-a --test alpha"\nbudget = 1000\n\n'
            '[[mutant]]\nname = "r2"\npath = "crates/ng-a/src/one.rs"\nold = "a"\nnew = "d"\ntest = "-p ng-b --test beta"\nbudget = 1000\n\n'
            '[[mutant]]\nname = "r3"\npath = "crates/ng-a/src/one.rs"\nold = "a"\nnew = "e"\ntest = "-p ng-b --test beta"\n',
            encoding="utf-8",
        )
        lpt_refuse_script = (
            f"#!/bin/sh\nif [ \"$1\" = metadata ]; then exec '{real_cargo}' \"$@\"; fi\n"
            f"case \"$*\" in *--no-run*) exit 0 ;; esac\n"
            "v=$(cat crates/ng-a/src/one.rs)\n"
            "case \"$v\" in\n"
            "  a) echo 'running 0 tests'; exit 0 ;;\n"
            "  b) echo 'test alpha::t ... ok'; exit 0 ;;\n"
            "  c) echo 'error[E0308]: mismatched types'; exit 101 ;;\n"
            "  d) sleep 60 ;;\n"
            "  e) echo 'test beta::t2 ... FAILED'; exit 101 ;;\n"
            "esac\n"
        )
        (stub / "cargo").write_text(lpt_refuse_script, encoding="utf-8")
        (stub / "cargo").chmod(0o755)
        lpt_ref_surv = subprocess.run(
            [sys.executable, "-I", MUTATE, str(lpt_refuse_toml), "--jobs", "2", "--stop-on-fail", "--tested", str(root / TESTED)],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
            timeout=10,
        )
        if (
            lpt_ref_surv.returncode != 1
            or verdicts_of(lpt_ref_surv.stdout) != [("SURVIVED", "r0")]
            or "must pass some test" in lpt_ref_surv.stderr
        ):
            out.append(
                Violation(
                    "sweep",
                    "parallel LPT out-of-order refusal keeps earlier row (SURVIVED)",
                    f"exit {lpt_ref_surv.returncode}, verdicts={verdicts_of(lpt_ref_surv.stdout)}, stderr={lpt_ref_surv.stderr!r}",
                )
            )
        (stub / "cargo").write_text(lpt_refuse_script.replace("ok'; exit 0", "FAILED'; exit 101"), encoding="utf-8")
        (stub / "cargo").chmod(0o755)
        lpt_ref_caught = subprocess.run(
            [sys.executable, "-I", MUTATE, str(lpt_refuse_toml), "--jobs", "2", "--stop-on-fail", "--tested", str(root / TESTED)],
            cwd=root,
            capture_output=True,
            text=True,
            env=env,
            timeout=10,
        )
        if (
            lpt_ref_caught.returncode != 1
            or verdicts_of(lpt_ref_caught.stdout) != [("CAUGHT", "r0")]
            or "must pass some test" not in lpt_ref_caught.stderr
        ):
            out.append(
                Violation(
                    "sweep",
                    "parallel LPT out-of-order refusal keeps earlier row (CAUGHT then REFUSE)",
                    f"exit {lpt_ref_caught.returncode}, verdicts={verdicts_of(lpt_ref_caught.stdout)}, stderr={lpt_ref_caught.stderr!r}",
                )
            )
    return out


DRIVER_CASES: tuple[Callable[[], list[Violation]], ...] = (
    survivor_case,
    failed_sweep_case,
    check_case,
    touched_cases,
    tested_cases,
    argv_cases,
    writer_cases,
    sweep_case,
    parallel_case,
    disabled_target_case,
    mutants_dir_case,
    limit_case,
    cargo_config_case,
    hook_env_case,
    step_cases,
    skip_cases,
    list_cases,
    listing_cases,
)
ORDER_CASES: tuple[tuple[tuple[str, ...], str], ...] = (
    (("01-toolchain.sh", "99-unplaced.sh"), "verify: tools/verify.d/99-unplaced.sh has no place in the run order"),
    (("01-toolchain.sh", "40-mutants.sh"), "verify: the plan failed"),
)


def order_cases() -> list[Violation]:
    out = []
    for files, last in ORDER_CASES:
        with tempfile.TemporaryDirectory(prefix="gate-order-") as tmp:
            steps = pathlib.Path(tmp) / "tools" / "verify.d"
            steps.mkdir(parents=True)
            shutil.copyfile(ROOT / "tools" / "verify", steps.parent / "verify")
            for name in files:
                (steps / name).write_text("exit 0\n", encoding="utf-8")
            run = subprocess.run(["bash", str(steps.parent / "verify")], capture_output=True, text=True)
        lines = run.stdout.splitlines()
        if run.returncode != 1 or lines[-1:] != [last]:
            out.append(
                Violation(
                    "order",
                    " ".join(files),
                    f"exit {run.returncode} with last line {lines[-1:]}; tools/verify exits 1 with {last!r}",
                )
            )
    return out


def seam() -> int:
    ws = load(ROOT)
    found = check(ws, "registration") + check(ws, "seam")
    for v in found:
        print(v)
    probes, bites = run_probes(ws, tree_passes=not found)
    cases = plan_cases(ws) + scan_cases() + comment_cases() + seal_cases()
    cases += part_cases() + line_cases() + [v for case in DRIVER_CASES for v in case()] + order_cases()
    for v in probes + cases:
        print(v)
    print(
        f"05-seam: {len(ws.members)} members against the crate table; {len(RULES)} rules, {bites} probes bite; "
        f"{len(PLAN_CASES)} plan cases; {len(SCAN_CASES)} scan cases; {len(COMMENT_CASES)} comment cases; "
        f"{len(SEAL_CASES)} seal cases; {len(PART_CASES)} part cases; {len(LINE_CASES)} line cases; "
        f"{len(DRIVER_CASES)} driver cases; {len(ORDER_CASES)} order cases; "
        f"{len(must_fail_rows(_read(ROOT / CONTRACT)))} must-fail rows"
    )
    return 1 if found or probes or cases else 0


def plan_command(mode: Mode, base: str | None) -> int:
    print(plan(load(ROOT), mode, base).lines())
    if mode == "changed":
        changed_run_warning()
    return 0


def main(argv: list[str]) -> int:
    try:
        match argv:
            case ["plan", "merge" | "changed" | "full" as mode]:
                return plan_command(mode, None)
            case ["plan", "merge" | "changed" as mode, "--base", base]:
                return plan_command(mode, base)
            case ["seam"]:
                return seam()
            case ["mutants"]:
                return mutants(None)
            case ["mutants", "first" | "rest" as part]:
                return mutants(part)
            case ["tested", "--reset"]:
                return tested(["--reset"])
            case ["tested", "--", *args]:
                return tested(args)
            case ["full-skips"]:
                for _, name in full_skip_entries():
                    print(name)
                return 0
            case ["full-skips", every, skipped, ignored, *crates] if crates:
                return full_skips(every, skipped, ignored, crates)
            case ["bans"]:
                return bans()
            case ["f64"]:
                return f64()
            case ["doctests"]:
                return doctests()
            case ["codes"]:
                return codes(None)
            case ["codes", sketch]:
                return codes(sketch)
            case ["comments-only"]:
                return comments_only(None)
            case ["comments-only", "--base", base]:
                return comments_only(base)
            case ["nightly-record", status, log] if status.isdigit():
                return nightly_record(int(status), pathlib.Path(log))
            case ["nightly-passed", sha]:
                state = nightly_state() or {}
                return 0 if state.get("sha") == sha and state.get("result") == "passed" else 1
            case _:
                print(__doc__, file=sys.stderr)
                return 2
    except Violations as e:
        for v in e.found:
            print(v)
        return 1
    except GateError as e:
        print(f"gate: {e}")
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
