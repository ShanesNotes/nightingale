#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
python3 -I - <<'PY'
import collections
import pathlib
import posixpath
import re
import subprocess
import sys

listed = subprocess.run(['git', 'ls-files', '-co', '--exclude-standard'], capture_output=True, text=True,
                        check=True).stdout.splitlines()
tree = {f for f in listed if pathlib.Path(f).exists()}
dirs = set()
for f in tree:
    p = pathlib.PurePosixPath(f).parent
    while str(p) != '.':
        dirs.add(str(p))
        p = p.parent
docs = sorted(f for f in tree if f.endswith('.md') and not f.startswith('.scratch/'))

ALLOWED = ('README.md', 'AGENTS.md', 'CLAUDE.md', 'GLOSSARY.md', 'docs/srs.md', 'docs/governance.md', 'docs/adr/',
           'docs/agents/', 'docs/atlas/', 'docs/architecture/solver-contract.md',
           'docs/architecture/solver-contract-sketch/', '.agents/skills/')
CORE = ('docs/srs.md', 'docs/architecture/', 'docs/atlas/', 'docs/adr/')
# First segments that name a repo-root path, here or in pulse. A code span starting with one must exist.
ROOTS = {'docs', 'tools', 'crates', 'data', 'workers', 'apps', 'packages', 'seed', 'evals', 'infra', 'reference',
         '.agents', '.claude', '.github', '.scratch'}
ROOT_FILES = {'AGENTS.md', 'README.md', 'CLAUDE.md', 'GLOSSARY.md', 'CONTEXT.md', 'rust-toolchain.toml',
              'clippy.toml', 'rustfmt.toml', 'Cargo.toml', 'Cargo.lock'}
LINK = re.compile(r'\]\(([^)\s]+)(?:\s+"[^"]*")?\)')
URL = re.compile(r'https?://[^\s)>\]`]+')
FENCE = re.compile(r'^(```|~~~)[^\n]*\n.*?^\1[^\n]*$', re.S | re.M)
SPAN = re.compile(r'`([^`\n]+)`')
HEADING = re.compile(r'^#{1,6}\s+(?:[\d.]+\s+)?(status|current state|progress|next|todo|changelog|session|open)\b',
                     re.I | re.M)
PULSE_RECORD = re.compile(r'\[([^\]]*)\]\(https://github\.com/ShanesNotes/nightingale-pulse/blob/[^)]*'
                          r'/docs/decisions/\d{4}-[^)]*\)')

findings = []


def blank(m):
    return re.sub(r'[^\n]', ' ', m.group(0))


def report(path, text, pos, rule, excerpt):
    findings.append(f'{path}:{text.count(chr(10), 0, pos) + 1}: {rule}: {excerpt.strip().splitlines()[0][:100]}')


def exists_from(doc_dir, path):
    """A code-formatted path counts when its first segment names a repo root, or a directory beside
    the doc or above it; it must then exist from there. Other spans are not paths this check can place."""
    first = path.split('/', 1)[0]
    if first in ROOTS:
        bases = ['']
    else:
        bases, d = [], pathlib.PurePosixPath(doc_dir)
        while True:
            base = '' if str(d) == '.' else str(d) + '/'
            if (base + first) in dirs:
                bases.append(base)
                break
            if str(d) == '.':
                break
            d = d.parent
        if not bases:
            return True
    stem = re.split(r'[*{]', path, maxsplit=1)[0]
    if stem != path:
        stem = stem.rsplit('/', 1)[0]
    target = (bases[0] + stem).rstrip('/')
    target = str(pathlib.PurePosixPath(target)) if target else '.'
    return target in tree or target in dirs


for doc in docs:
    raw = open(doc, encoding='utf-8').read()
    no_urls = URL.sub(blank, raw)
    no_fence = FENCE.sub(blank, no_urls)
    prose = SPAN.sub(blank, no_fence)
    if not doc.startswith(ALLOWED):
        report(doc, raw, 0, 'outside the allowlist', doc)
    for m in LINK.finditer(FENCE.sub(blank, raw)):
        target = m.group(1)
        if re.match(r'^[a-z]+:|^#', target):
            continue
        resolved = posixpath.normpath(posixpath.join(posixpath.dirname(doc), target.split('#', 1)[0]))
        if resolved not in tree and resolved not in dirs:
            report(doc, raw, m.start(), 'dead link', target)
    for m in SPAN.finditer(no_fence):
        span = re.sub(r':[\d,–\-]+$', '', m.group(1).strip())
        if ' ' in span or '<' in span or span.startswith(('~', '/', '-', '$')):
            continue
        if '/' in span:
            if not exists_from(str(pathlib.PurePosixPath(doc).parent), span):
                report(doc, raw, m.start(), 'dead path', span)
        elif span in ROOT_FILES and span not in tree:
            report(doc, raw, m.start(), 'dead path', span)
    for m in re.finditer(r'\bvitals-', no_urls):
        report(doc, raw, m.start(), 'pulse crate name', no_urls[m.start():m.start() + 30])
    for m in HEADING.finditer(no_fence):
        report(doc, raw, m.start(), 'status heading', m.group(0))
    for m in re.finditer(r'\bStatus\W{0,2}:', prose):
        report(doc, raw, m.start(), 'status text', prose[m.start():m.start() + 40])
    for m in re.finditer(r'^\|[^|\n]*\bstatus\s*\|', prose, re.I | re.M):
        report(doc, raw, m.start(), 'status row', m.group(0))
    for m in re.finditer(r'\b\d{4}-\d{2}-\d{2}\b', prose):
        report(doc, raw, m.start(), 'date', m.group(0))
    for m in re.finditer(r'\b(TODO|FIXME|TBD)\b', prose):
        report(doc, raw, m.start(), 'todo', m.group(0))
    for m in re.finditer('\u2014', no_urls):
        report(doc, raw, m.start(), 'em dash', no_urls[max(0, m.start() - 20):m.start() + 20])
    if doc.startswith(CORE) or '/' not in doc:
        for m in re.finditer(r'wasm', no_urls, re.I):
            report(doc, raw, m.start(), 'other build target', no_urls[max(0, m.start() - 20):m.start() + 20])
    for m in PULSE_RECORD.finditer(raw):
        if not m.group(1).startswith('pulse '):
            report(doc, raw, m.start(), 'pulse record cited without "pulse"', m.group(1))

caps = {'AGENTS.md': 60, 'README.md': 40}
for doc, cap in caps.items():
    if doc in tree and (n := open(doc, encoding='utf-8').read().count('\n')) > cap:
        findings.append(f'{doc}:{n}: over its {cap}-line cap')

SPEC = '.scratch/body/issues/01-rung-0-specification.md'
ENGINE = ('.scratch/foundation/', '.scratch/native-contract/', '.scratch/body/', '.scratch/research/',
          'docs/architecture/', 'docs/atlas/')
ROW = r'[A-Z]{2}-\d{2}'
BY_ID = rf'(?<![\w:.])01:({ROW})(?:\.\.(?:01:)?({ROW}))?'
BY_LINE_NOT_A_CLOCK = r'(?<![\w:.])01:\d{1,4}(?![\d:;])'
BY_NAMED_LINE = r'\b[Bb]ody 01\b[^|.;:\n]{0,24}?\blines? \d'
BY_LINE_ANCHOR = r'(?<![\w.-])01-rung-0-specification\.md(?:\?[^#\s)]*)?#L\d+'
CITE = re.compile('|'.join((BY_ID, BY_LINE_NOT_A_CLOCK, BY_NAMED_LINE, BY_LINE_ANCHOR)))
QUOTE_THEN_LINE = re.compile(r"['’] ?\(lines? \d")


def cite_findings(spec, texts):
    ids = collections.Counter(next(g for g in m.groups() if g) for m in
                              re.finditer(rf'^(?:\| ({ROW}) \||- ({ROW})\. |({ROW})\. )', spec, re.M))
    out = [f'{SPEC}:1: row ID defined twice: {i}' for i, n in ids.items() if n > 1]
    for path, text in texts.items():
        for m in CITE.finditer(text):
            at = f'{path}:{text.count(chr(10), 0, m.start()) + 1}'
            if m.group(1) is None:
                out.append(f'{at}: body 01 cited by line; cite its row ID: {m.group(0)[-24:]}')
            out += [f'{at}: body 01 has no row {g}' for g in m.group(1, 2) if g and g not in ids]
        for i, row in enumerate(text.split('\n'), 1):
            cells = row.split(' | ') if row.startswith('|') else []
            out += [f'{path}:{i}: a quote of a body 01 row cited by line; cite its row ID: {m.group(0)}'
                    for c in cells if 'Rung 0:' in c for m in QUOTE_THEN_LINE.finditer(c, c.find('Rung 0:'))]
    return out


if SPEC in tree:
    citing = {f: open(f, encoding='utf-8').read() for f in sorted(tree) if f != SPEC
              and f.startswith(ENGINE + ('crates/', 'tools/gate/')) and f.endswith(('.md', '.rs', '.toml'))}
    findings += cite_findings(open(SPEC, encoding='utf-8').read(), citing)
    probe = '| WA-01 | drinks |\n- RD-01. a list item\nNT-01. a note\n'
    good = ('"01:WA-01, 01:RD-01..NT-01, 01:RD-01..01:NT-01" at 01:55; [body 01](01-rung-0-specification.md) core'
            '; [draft](draft-01-rung-0-specification.md#L63)'
            '; [body 01](01-rung-0-specification.md?plain=1),[t26](26-cost-budget.md#L63)')
    if cite_findings(probe, {'p.rs': good}):
        findings.append('10-docs: the citation probe refuses a good citation')
    for stale in ('"01:WA-02"', '"01:54, 876"', 'body 01 RN (line 387)', '01:WA-01..WA-09', '01:WA-01..01:WA-09',
                  '[body 01](../body/issues/01-rung-0-specification.md#L63)',
                  '[body 01](01-rung-0-specification.md?plain=1#L63)',
                  "| x | Rung 0: 'drinks' (line 54, ticket 13) |"):
        if not cite_findings(probe, {'p.rs': stale}):
            findings.append(f'10-docs: the citation probe does not refuse {stale}')

PR_REPORT = re.compile(r'^\s*(?:\d+\.\s+|[-*]\s+)?\*\*What (?:\d{2}[a-z](?:-[a-z])?|the [^*\n]{0,30}?PRs?|'
                       r'the merges? [^*\n]{0,60}?) (?:showed|built|measured)\b'
                       r'|^#{2,4} What the (?:first |second )?PRs? (?:built|showed)')
STATUS_NOTE = re.compile(r'\b(?:is|are) (?:now )?(?:resolved|claimed|in (?:flight|planning|review)|merged)\b'
                         r'|^#{1,6} .*\b(?:where .* stands|status|progress)\b', re.I)
LONG = 2000
LONG_BASELINE = {
    'docs/architecture/solver-contract.md': 21, '.scratch/research/issues/13-law-forms-gut-and-fuels.md': 5,
    '.scratch/body/issues/11-breathing-is-controlled.md': 3, '.scratch/research/issues/12-law-forms-heat.md': 3,
    '.scratch/body/issues/08-blood-carries-gases.md': 2, '.scratch/body/issues/26-cost-budget.md': 1,
    '.scratch/foundation/issues/18-the-full-runs-skip-is-held-by-what-the-harness-lists.md': 1,
    '.scratch/native-contract/issues/04-record-transaction-and-reference-core.md': 1,
    '.scratch/native-contract/issues/100-the-body-moves-after-admission-what-moves-and-why.md': 1,
    '.scratch/research/issues/14-law-forms-volume-and-acid.md': 1,
    '.scratch/research/issues/23-how-the-drive-splits-into-rate-and-depth.md': 1}
for doc in sorted(f for f in tree if f.startswith(ENGINE) and f.endswith('.md')):
    lines = open(doc, encoding='utf-8').read().split('\n')
    for i, line in enumerate(lines, 1):
        if '/issues/' in doc and PR_REPORT.match(line):
            findings.append(f'{doc}:{i}: a PR report in a ticket; the PR holds it, cite it: {line.strip()[:50]}')
        if doc.endswith('/map.md'):
            findings += [f'{doc}:{i}: a status note in a wayfinder map; the ticket holds it: {m.group(0)}'
                         for m in STATUS_NOTE.finditer(line)]
    over = sum(len(line) > LONG for line in lines)
    if over != LONG_BASELINE.get(doc, 0):
        findings.append(f'{doc}:1: {over} lines over {LONG} characters against a baseline of '
                        f'{LONG_BASELINE.get(doc, 0)}; split the new one, or lower the baseline')


def srs_terms(text):
    body = text.split('\n## 2. Definitions\n', 1)[1].split('\n## 3.', 1)[0]
    terms = {}
    for m in re.finditer(r'^- ([^:\n]+): (.+)$', body, re.M):
        definition, _, avoid = m.group(2).partition(' Avoid: ')
        terms[m.group(1)] = (definition, {w.strip(' .') for w in avoid.split(',') if w.strip(' .')})
    return terms


def glossary_terms(text):
    terms = {}
    for m in re.finditer(r'^\*\*([^*\n]+)\*\*:\n((?:[^\n]+\n?)+)', text, re.M):
        lines = m.group(2).strip().split('\n')
        avoid = {w.strip(' .') for line in lines if line.startswith('_Avoid_:')
                 for w in line[len('_Avoid_:'):].split(',') if w.strip(' .')}
        definition = ' '.join(line for line in lines if not line.startswith('_Avoid_:'))
        terms[m.group(1)] = (definition, avoid)
    return terms


def norm(s):
    s = ' '.join(s.split())
    return s[:1].upper() + s[1:]


if 'docs/srs.md' in tree and 'GLOSSARY.md' in tree:
    glossary = glossary_terms(open('GLOSSARY.md', encoding='utf-8').read())
    for term, (definition, avoid) in srs_terms(open('docs/srs.md', encoding='utf-8').read()).items():
        entry = glossary.get(term)
        if entry is None:
            findings.append(f'GLOSSARY.md:1: SRS term missing: {term}')
        elif norm(entry[0]) != norm(definition) or not avoid <= entry[1]:
            findings.append(f'GLOSSARY.md:1: differs from SRS section 2: {term}')

for line in findings:
    print(line)
print(f'10-docs: {len(docs)} files, {len(findings)} findings')
sys.exit(1 if findings else 0)
PY
