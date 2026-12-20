"""Compare the crate's coupling catalog with the "Direct couplings" graph of
docs/atlas/coupling-map.md, row by row, hold the sketch's copy of the table to the crate's,
byte for byte, and verify every row of section 2's census table in docs/architecture/solver-contract.md
against the crate's catalog. Compare the crate's speciation readers with the map's "Speciation's readers"
table, row by row, and the crate's projected fields and effect readers with the map's "Read grants" table,
row by row.

Run from solver-contract-sketch/:  python3 -I evidence/census-check.py
tools/verify (verify.d/20-sketch.sh) runs this as a gate. A change to the crate's catalog or owner
table runs everything, and a change to docs/architecture/solver-contract.md runs 20-sketch
(tools/gate/paths.toml), so a change to either side reaches this script.
"""
import re
import sys

MAP = "../../atlas/coupling-map.md"
CONTRACT = "../solver-contract.md"
CATALOG = "../../../crates/ng-contract/src/catalog.rs"
SKETCH_CATALOG = "src/ng_contract/catalog.rs"
OWNERS = "../../../crates/ng-contract/src/system.rs"
SPECIATION = "../../../crates/ng-contract/src/scope/blood_chemistry.rs"
CONTRACT_HEADER = ["Disposition", "Slice", "Count", "Whole body", "Count"]
CONTRACT_DISPOSITIONS = {
    "Live": "live",
    "Input": "input",
    "Anatomy relation": "relation",
    "Sink": "sink",
    "Held": "held",
    "Outside": "outside",
    "Unresolved": "unresolved",
}
MAPPED = {"live", "input", "sink", "relation"}
SLICE_KINDS = {"live", "input", "sink"}
SLICE_REASONED = {"relation", "outside", "unresolved"}
BODY_TICKETS = range(6, 26)
SLICE_COUNTS = {"rows": 38, "mapped": 27, "listed unmapped": 11, "incident mapped": 27, "incident unmapped": 1}
BODY_COUNTS = {"rows": 38, "wire a field": 14, "relations": 6, "hold every field": 18, "wire and hold": 6,
               "wired fields": 19, "held fields": 32}
SLICE_LINES = {
    "live": [77, 80, 97],
    "input": [83, 90, 91, 99, 100, 102, 105, 106, 108, 114],
    "sink": [78, 79, 81, 86, 87, 88, 89, 98, 110, 112, 113],
    "relation": [82, 96, 101],
    "outside": [84, 85, 92, 93, 94, 95, 103, 104, 107, 109],
    "unresolved": [111],
}
BODY_LIVE = [77, 78, 79, 80, 84, 86, 87, 89, 90, 91, 95, 97, 98, 114]
BODY_HELD = [81, 83, 85, 92, 93, 94, 100, 102, 103, 105, 106, 107, 108, 109, 110, 111, 112, 113]
RELATIONS = [82, 88, 96, 99, 101, 104]
WIRE_AND_HOLD = [78, 79, 87, 89, 95, 114]
PROJECTED = [(90, "temperature", "CarriageEnds"), (91, "skin_temperature", "SkinThermoreceptor")]
HELD_BY = [
    (78, "flow_per_bed", "CV"),
    (79, "ventricular_wall_stress", "CV"),
    (81, "pulmonary_capillary_flow", "CV"),
    (83, "pulmonary_stretch", "RS"),
    (85, "pump_load", "RS"),
    (87, "thermostat_set_point", "NS"),
    (87, "sweat_drive", "NS"),
    (89, "crh_drive", "NS"),
    (89, "circadian_phase", "NS"),
    (92, "temperature", "HC"),
    (93, "temperature", "HP"),
    (94, "temperature", "BC"),
    (95, "fatigue", "MS"),
    (100, "plasma_ammonia", "HP"),
    (102, "intra_abdominal_pressure", "GI"),
    (103, "intra_abdominal_pressure", "GI"),
    (105, "inos_activity", "IM"),
    (105, "myocardial_depression", "IM"),
    (106, "permeability", "IM"),
    (106, "glycocalyx", "IM"),
    (107, "tissue_factor", "IM"),
    (107, "hepcidin", "IM"),
    (108, "set_point_shift", "IM"),
    (109, "mitochondrial_efficiency", "IM"),
    (110, "lung_water", "FL"),
    (111, "brain_water", "FL"),
    (111, "intracranial_pressure", "NS"),
    (112, "gut_wall_water", "FL"),
    (113, "skin_water", "FL"),
    (113, "compartment_water", "FL"),
    (114, "bleeding_competence", "HC"),
    (114, "thrombosis", "HC"),
]
WIRED_BY = [
    (77, "carotid_sinus_stretch", 6),
    (77, "aortic_arch_stretch", 6),
    (78, "myocardial_work", 9),
    (79, "atrial_wall_stress", 17),
    (80, "capillary_pressure", 6),
    (80, "venous_pressure", 6),
    (84, "work_of_breathing", 10),
    (86, "mixing_share", 11),
    (86, "ventilation_scale", 11),
    (87, "shiver_drive", 12),
    (89, "vasopressin_drive", 17),
    (90, "oxygen_debt_per_bed", 9),
    (90, "temperature", 12),
    (91, "core_temperature", 12),
    (91, "skin_temperature", 12),
    (95, "pump_force", 10),
    (97, "afferent_tone", 6),
    (98, "renin_secretion", 17),
    (114, "viscosity", 8),
]

owners = re.findall(r'^\s*(\w+) = "(\w+)", (slice|held);$', open(OWNERS, encoding="utf-8").read(), re.M)
CARD = {name: card for name, card, _ in owners}
SLICE = {card for _, card, place in owners if place == "slice"}

arrows = []
in_graph = False
for map_line, text in enumerate(open(MAP, encoding="utf-8").read().splitlines(), start=1):
    if text.startswith("## Direct couplings"):
        in_graph = True
    elif in_graph and text.startswith("## "):
        break
    match = re.match(r'^\s+([A-Z]{2}) -- "([^"]+)" --> ([A-Z]{2})\s*$', text)
    if in_graph and match:
        arrows.append((map_line, match.group(1), match.group(3), match.group(2)))


def table(path):
    source = open(path, encoding="utf-8").read()
    start = source.index("coupling_map! {\n")
    return source[start:source.index("\n}\n", start) + 3]


TOKEN = re.compile(r'\s+|//[^\n]*|/\*.*?\*/|(?P<tok>"(?:[^"\\]|\\.)*"|\d+|[A-Za-z_]\w*|=>|[,;:(){}\[\]<>@])', re.S)


class Unparsed(Exception):
    pass


class Tokens:
    def __init__(self, text):
        self.items, at = [], 0
        while at < len(text):
            match = TOKEN.match(text, at)
            if not match:
                raise Unparsed(f"unexpected {text[at:at + 20]!r}")
            if match.group("tok"):
                self.items.append(match.group("tok"))
            at = match.end()
        self.at = 0

    def peek(self):
        return self.items[self.at] if self.at < len(self.items) else None

    def take(self, want=None):
        token = self.peek()
        if token is None or (want is not None and token != want):
            raise Unparsed(f"expected {want or 'a token'} at {token!r}, token {self.at}")
        self.at += 1
        return token

    def kind(self, pattern, what):
        token = self.take()
        if not re.fullmatch(pattern, token):
            raise Unparsed(f"expected {what} at {token!r}, token {self.at - 1}")
        return token


def ident(tokens):
    return tokens.kind(r"[A-Za-z_]\w*", "a name")


def string(tokens):
    return tokens.kind(r'"(?:[^"\\]|\\.)*"', "a string")[1:-1]


def number(tokens):
    return int(tokens.kind(r"\d+", "a number"))


def unit(tokens):
    text = ident(tokens)
    if tokens.peek() == "<":
        tokens.take("<")
        args = [unit(tokens)]
        while tokens.peek() == ",":
            tokens.take(",")
            args.append(unit(tokens))
        tokens.take(">")
        text += "<" + ", ".join(args) + ">"
    return text


def listed(tokens, close, item):
    items = [item(tokens)]
    while tokens.peek() == ",":
        tokens.take(",")
        if tokens.peek() == close:
            break
        items.append(item(tokens))
    tokens.take(close)
    return items


def wired_field(tokens):
    name = ident(tokens)
    tokens.take(":")
    kind = unit(tokens)
    tokens.take("=>")
    return name, kind, number(tokens)


def projected_field(tokens):
    name = ident(tokens)
    tokens.take("@")
    place = ident(tokens)
    tokens.take(":")
    kind = unit(tokens)
    tokens.take("=>")
    return name, kind, number(tokens), place


def held_field(tokens):
    name = ident(tokens)
    tokens.take(":")
    kind = unit(tokens)
    tokens.take("=>")
    holder = ident(tokens)
    if holder not in CARD:
        raise Unparsed(f"holder {holder} is no owner")
    return name, kind, CARD[holder], string(tokens)


def held_list(tokens):
    tokens.take("[")
    return listed(tokens, "]", held_field)


def row(tokens):
    line = number(tokens)
    src = ident(tokens)
    tokens.take("=>")
    dst = ident(tokens)
    tokens.take(",")
    label = string(tokens)
    tokens.take(",")
    kind = ident(tokens)
    if kind in SLICE_REASONED:
        slice_reason = string(tokens)
    elif kind in SLICE_KINDS:
        slice_reason = None
    else:
        raise Unparsed(f"line {line}: no slice disposition {kind}")
    tokens.take(",")
    plan = ident(tokens)
    payload, wired, held, relation, projected = None, [], [], None, []
    if plan == "relation":
        relation = string(tokens)
    elif plan == "wired":
        tokens.take("(")
        payload = ident(tokens)
        tokens.take("{")
        wired = listed(tokens, "}", wired_field)
        tokens.take(")")
        if tokens.peek() == "held":
            tokens.take("held")
            held = held_list(tokens)
        if tokens.peek() == "projected":
            tokens.take("projected")
            tokens.take("(")
            ident(tokens)
            tokens.take("{")
            projected = listed(tokens, "}", projected_field)
            tokens.take(")")
            wired += [(name, kind, ticket) for name, kind, ticket, _ in projected]
    elif plan == "held":
        held = held_list(tokens)
    else:
        raise Unparsed(f"line {line}: no whole-body plan {plan}")
    tokens.take(";")
    if src not in CARD or dst not in CARD:
        raise Unparsed(f"line {line}: an end is no owner")
    return {"line": line, "from": CARD[src], "to": CARD[dst], "label": label, "slice": kind,
            "slice_reason": slice_reason, "payload": payload, "wired": wired, "held": held, "relation": relation,
            "projected": [(name, place) for name, _, _, place in projected]}


body = table(CATALOG)
rows = []
failures = []
try:
    tokens = Tokens(body[body.index("{") + 1:body.rindex("}")])
    while tokens.peek() is not None:
        rows.append(row(tokens))
except Unparsed as e:
    failures.append(f"the table does not parse after {len(rows)} rows: {e}")

if body != table(SKETCH_CATALOG):
    failures.append(f"the tables differ: {CATALOG} and {SKETCH_CATALOG}")
if len(arrows) != len(rows):
    failures.append(f"count differs: map {len(arrows)}, catalog {len(rows)}")
for arrow, r in zip(arrows, rows):
    if arrow != (r["line"], r["from"], r["to"], r["label"]):
        failures.append(f"map {arrow} != catalog {(r['line'], r['from'], r['to'], r['label'])}")
if len({r["line"] for r in rows}) != len(rows):
    failures.append("duplicate catalog line")
for r in rows:
    reasons = [r["slice_reason"], r["relation"], *(reason for *_, reason in r["held"])]
    if "" in reasons:
        failures.append(f"line {r['line']}: a reason is empty")
    if any(holder not in (r["from"], r["to"]) for _, _, holder, _ in r["held"]):
        failures.append(f"line {r['line']}: a holder is neither end")
    names = [name for name, *_ in r["wired"] + r["held"]]
    if len(set(names)) != len(names):
        failures.append(f"line {r['line']}: a field has a second holder")
    if any(ticket not in BODY_TICKETS for *_, ticket in r["wired"]):
        failures.append(f"line {r['line']}: a wired field names no body ticket from 06 to 25")

held_by = [(r["line"], name, holder) for r in rows for name, _, holder, _ in r["held"]]
projected_at = [(r["line"], name, place) for r in rows for name, place in r["projected"]]
if projected_at != PROJECTED:
    failures.append(f"a projected field's place is not the plan's: {projected_at}")
wired_by = [(r["line"], name, ticket) for r in rows for name, _, ticket in r["wired"]]
for name, got, want in (("holder", held_by, HELD_BY), ("body ticket", wired_by, WIRED_BY)):
    if got != want:
        failures.append(f"a {name} is not the plan's: {sorted(set(got) ^ set(want), key=str)}")

incident = [r for r in rows if r["from"] in SLICE or r["to"] in SLICE]
slice_census = {
    "rows": len(rows),
    "mapped": sum(r["slice"] in MAPPED for r in rows),
    "listed unmapped": sum(r["slice"] not in MAPPED for r in rows),
    "incident mapped": sum(r["slice"] in MAPPED for r in incident),
    "incident unmapped": sum(r["slice"] not in MAPPED for r in incident),
}
body_census = {
    "rows": len(rows),
    "wire a field": sum(bool(r["wired"]) for r in rows),
    "relations": sum(r["relation"] is not None for r in rows),
    "hold every field": sum(bool(r["held"]) and not r["wired"] for r in rows),
    "wire and hold": sum(bool(r["wired"]) and bool(r["held"]) for r in rows),
    "wired fields": sum(len(r["wired"]) for r in rows),
    "held fields": sum(len(r["held"]) for r in rows),
}
for name, got, want in (("slice", slice_census, SLICE_COUNTS), ("whole body", body_census, BODY_COUNTS)):
    for key, count in want.items():
        if got[key] != count:
            failures.append(f"{name} census: {key} = {got[key]}, not {count}")
for kind, want in SLICE_LINES.items():
    got = [r["line"] for r in rows if r["slice"] == kind]
    if got != want:
        failures.append(f"slice census: {kind} are lines {got}, not {want}")
for name, got, want in (
    ("live", [r["line"] for r in rows if r["wired"]], BODY_LIVE),
    ("held", [r["line"] for r in rows if r["held"] and not r["wired"]], BODY_HELD),
    ("relations", [r["line"] for r in rows if r["relation"] is not None], RELATIONS),
    ("wire and hold", [r["line"] for r in rows if r["wired"] and r["held"]], WIRE_AND_HOLD),
):
    if got != want:
        failures.append(f"whole body census: {name} are lines {got}, not {want}")

QUANTITIES = dict(re.findall(r'^\s*(\w+) = "([^"]+)", [^;]+;$', open(SPECIATION, encoding="utf-8").read(), re.M))
readers_source = open(CATALOG, encoding="utf-8").read()
readers_body = readers_source[readers_source.index("speciation_readers! {\n"):]
readers_body = readers_body[:readers_body.index("\n}\n")]
READER_ROW = re.compile(r'(\w+) at ([\w<>]+), "(?:[^"\\]|\\.)*",\s*(?:wired \(\w+ \{([^}]*)\}\))?\s*(?:held \[([^\]]*)\])?;')
crate_readers = []
for reader, sites, wired, held in READER_ROW.findall(readers_body):
    crate_readers.append((CARD.get(reader, reader), sites,
                          [(QUANTITIES[q], int(t)) for _, q, t in re.findall(r'(\w+): (\w+) => (\d+)', wired)],
                          [QUANTITIES[q] for q in re.findall(r'(\w+) "(?:[^"\\]|\\.)*"', held)]))
if len(re.findall(r"^    \w+ at ", readers_body, re.M)) != len(crate_readers) or any(not w and not h for *_, w, h in crate_readers):
    failures.append("the readers' table does not parse")


def listed(cell):
    return [] if cell == "none" else [item.strip() for item in cell.split(",")]


map_readers = []
in_readers = False
for text in open(MAP, encoding="utf-8").read().splitlines():
    if text.startswith("## Speciation's readers"):
        in_readers = True
    elif in_readers and text.startswith("## "):
        break
    cells = [cell.strip().strip("`") for cell in text.strip().strip("|").split("|")]
    if in_readers and text.startswith("| ") and len(cells) == 4 and cells[0] not in ("Reader", "---"):
        wired = [re.fullmatch(r"(.+) \((\d+)\)", item).groups() for item in listed(cells[2])]
        map_readers.append((cells[0], cells[1], [(q, int(t)) for q, t in wired], listed(cells[3])))
if not crate_readers or map_readers != crate_readers:
    failures.append(f"speciation's readers differ: map {map_readers}, catalog {crate_readers}")
for reader, sites, wired, held in crate_readers:
    if any(ticket not in BODY_TICKETS for _, ticket in wired):
        failures.append(f"reader {reader} at {sites}: a wired read names no body ticket from 06 to 25")

EFFECT_ROW = re.compile(r"EffectReader \{\s*reader: <(\w+) as Owner>::CARD,\s*sites: <(.+?) as SiteSet>::SET,\s*"
                        r"quantity: Species::(\w+)\.names\(\)\[4\],\s*body_ticket: (\d+),\s*\}")
effect_rows = EFFECT_ROW.findall(readers_source)
crate_grants = [(r["to"], f"line {r['line']} from {r['from']}", name, place,
                 next(ticket for wired, _, ticket in r["wired"] if wired == name))
                for r in rows for name, place in r["projected"]]
crate_grants += [(CARD.get(reader, reader), "S10 from RC", species, sites, int(ticket))
                 for reader, sites, species, ticket in effect_rows]
declared = re.search(r"EFFECT_READERS: \[EffectReader; (\d+)\]", readers_source)
if not declared or int(declared.group(1)) != len(effect_rows):
    failures.append("the effect readers' table does not parse")
map_grants = []
in_grants = False
for text in open(MAP, encoding="utf-8").read().splitlines():
    if text.startswith("## Read grants"):
        in_grants = True
    elif in_grants and text.startswith("## "):
        break
    cells = [cell.strip().strip("`") for cell in text.strip().strip("|").split("|")]
    if in_grants and text.startswith("| ") and len(cells) == 5 and cells[0] not in ("Reader", "---"):
        map_grants.append((*cells[:4], int(cells[4])))
if not map_grants or map_grants != crate_grants:
    failures.append(f"the read grants differ: map {map_grants}, catalog {crate_grants}")
for reader, source, field, place, ticket in crate_grants:
    if ticket not in BODY_TICKETS:
        failures.append(f"read grant {reader} of {field}: names no body ticket from 06 to 25")

def parse_table_cells(line):
    stripped = line.strip()
    if not stripped.startswith("|") or not stripped.endswith("|"):
        return None
    return [cell.strip() for cell in stripped[1:-1].split("|")]


def parse_arrow_cell(cell, endpoints, label):
    text = cell.strip()
    if text == "none":
        return [], []
    lines, errs = [], []
    for raw in text.split(","):
        part = raw.strip()
        if not part:
            errs.append(f"{label}: empty entry in {cell!r}")
            continue
        span = re.fullmatch(r"([1-9]\d*)\s+to\s+([1-9]\d*)", part)
        if span:
            lo, hi = int(span.group(1)), int(span.group(2))
            if lo >= hi:
                errs.append(f"{label}: invalid range {part!r}")
                continue
            lines.extend(range(lo, hi + 1))
            continue
        single = re.fullmatch(r"([1-9]\d*)(?:\s+([A-Z]{2})→([A-Z]{2}))?", part)
        if single:
            line = int(single.group(1))
            lines.append(line)
            if single.group(2) is not None:
                want = endpoints.get(line)
                if want != (single.group(2), single.group(3)):
                    errs.append(
                        f"{label}: line {line} endpoints {single.group(2)}→{single.group(3)}, catalog has {want}"
                    )
            continue
        errs.append(f"{label}: unparsed arrow token {part!r}")
    if not errs and lines != sorted(set(lines)):
        errs.append(f"{label}: arrows not strictly ascending without duplicates: {lines}")
    return lines, errs


def find_contract_census_table(contract_text):
    all_lines = contract_text.splitlines()
    section_starts = [i for i, line in enumerate(all_lines)
                      if line.strip() == "### 2. Coupling and conservation at incidence"]
    if len(section_starts) != 1:
        return None, [f"contract census: expected 1 section 2 heading, found {len(section_starts)}"]
    start = section_starts[0] + 1
    end = len(all_lines)
    in_fence = False
    for i in range(start, len(all_lines)):
        if all_lines[i].startswith(("```", "~~~")):
            in_fence = not in_fence
            continue
        if not in_fence and all_lines[i].startswith(("## ", "### ")):
            end = i
            break
    tables = []
    in_fence = False
    i = start
    while i < end:
        if all_lines[i].startswith(("```", "~~~")):
            in_fence = not in_fence
            i += 1
            continue
        if not in_fence and parse_table_cells(all_lines[i]) == CONTRACT_HEADER:
            if i + 1 >= end:
                return None, ["contract census: table header lacks separator row"]
            sep = parse_table_cells(all_lines[i + 1])
            if sep is None or len(sep) != 5 or not all(re.fullmatch(r":?-{3,}:?", c) for c in sep):
                return None, [f"contract census: malformed table separator on line {i + 2}"]
            data_rows = []
            j = i + 2
            while j < end and all_lines[j].strip().startswith("|"):
                cells = parse_table_cells(all_lines[j])
                if cells is None or len(cells) != 5:
                    return None, [f"contract census: expected 5 cells on line {j + 1}"]
                data_rows.append((j, cells))
                j += 1
            tables.append(data_rows)
            i = j
            continue
        i += 1
    if len(tables) != 1:
        return None, [f"contract census: expected 1 census table in section 2, found {len(tables)}"]
    return tables[0], []


def check_contract_census(contract_text, catalog_rows):
    table_rows, errs = find_contract_census_table(contract_text)
    if errs:
        return errs, {}
    endpoints = {r["line"]: (r["from"], r["to"]) for r in catalog_rows}
    parsed = {"slice": {}, "whole body": {}}
    row_map = {}
    for line_idx, cells in table_rows:
        head = cells[0].split(":", 1)[0].strip()
        kind = CONTRACT_DISPOSITIONS.get(head)
        if kind is None:
            errs.append(f"contract census: unknown disposition {head!r} on line {line_idx + 1}")
            continue
        if kind in row_map:
            errs.append(f"contract census: duplicate disposition {head!r} on line {line_idx + 1}")
            continue
        row_map[kind] = (line_idx, cells)
        for assembly, arrows_cell, count_cell in (("slice", cells[1], cells[2]), ("whole body", cells[3], cells[4])):
            label = f"contract census ({assembly} {head})"
            if not re.fullmatch(r"0|[1-9]\d*", count_cell):
                errs.append(f"{label}: count {count_cell!r} is not a whole number")
                count = None
            else:
                count = int(count_cell)
            arrow_lines, arrow_errs = parse_arrow_cell(arrows_cell, endpoints, label)
            errs.extend(arrow_errs)
            if count is not None and not arrow_errs and len(arrow_lines) != count:
                errs.append(f"{label}: count {count} != listed arrows {len(arrow_lines)}")
            parsed[assembly][kind] = (arrow_lines, count)
    missing = sorted(set(CONTRACT_DISPOSITIONS.values()) - set(row_map))
    if missing:
        errs.append(f"contract census: missing dispositions {missing}")
        return errs, row_map
    expected = {
        "slice": {
            "live": [r["line"] for r in catalog_rows if r["slice"] == "live"],
            "input": [r["line"] for r in catalog_rows if r["slice"] == "input"],
            "relation": [r["line"] for r in catalog_rows if r["slice"] == "relation"],
            "sink": [r["line"] for r in catalog_rows if r["slice"] == "sink"],
            "held": [],
            "outside": [r["line"] for r in catalog_rows if r["slice"] == "outside"],
            "unresolved": [r["line"] for r in catalog_rows if r["slice"] == "unresolved"],
        },
        "whole body": {
            "live": [r["line"] for r in catalog_rows if r["wired"]],
            "input": [],
            "relation": [r["line"] for r in catalog_rows if r["relation"] is not None],
            "sink": [],
            "held": [r["line"] for r in catalog_rows if r["held"] and not r["wired"]],
            "outside": [],
            "unresolved": [],
        },
    }
    for assembly in ("slice", "whole body"):
        for kind in CONTRACT_DISPOSITIONS.values():
            got_lines, got_count = parsed[assembly][kind]
            want_lines = expected[assembly][kind]
            if got_lines != want_lines:
                errs.append(f"contract census ({assembly} {kind}): arrows {got_lines}, catalog has {want_lines}")
            if got_count != len(want_lines):
                errs.append(f"contract census ({assembly} {kind}): count {got_count}, catalog has {len(want_lines)}")
    return errs, row_map


def format_md_row(cells):
    return "| " + " | ".join(cells) + " |"


def format_arrows(lines):
    return "none" if not lines else ", ".join(str(n) for n in lines)


def run_contract_probes(contract_text, catalog_rows, row_map):
    base_lines = contract_text.splitlines()
    endpoints = {r["line"]: (r["from"], r["to"]) for r in catalog_rows}

    def edit_rows(updates, drop=()):
        out = list(base_lines)
        for kind, col_edits in updates.items():
            line_idx, cells = row_map[kind]
            mutated = list(cells)
            for col, value in col_edits.items():
                mutated[col] = value
            out[line_idx] = format_md_row(mutated)
        for kind in sorted(drop, key=lambda k: row_map[k][0], reverse=True):
            del out[row_map[kind][0]]
        return "\n".join(out) + ("\n" if contract_text.endswith("\n") else "")

    wb_live, _ = parse_arrow_cell(row_map["live"][1][3], endpoints, "probe")
    wb_held, _ = parse_arrow_cell(row_map["held"][1][3], endpoints, "probe")
    wb_rel, _ = parse_arrow_cell(row_map["relation"][1][3], endpoints, "probe")
    sl_input, _ = parse_arrow_cell(row_map["input"][1][1], endpoints, "probe")
    flipped_slice_live = re.sub(r"([A-Z]{2})→([A-Z]{2})", r"\2→\1", row_map["live"][1][1], count=1)

    probes = [
        ("whole-body live count cell", edit_rows({"live": {4: str(len(wb_live) + 1)}})),
        ("whole-body live arrows cell", edit_rows({"live": {3: format_arrows(wb_live[:-1])}})),
        ("whole-body relation cell", edit_rows({
            "relation": {3: format_arrows(wb_rel[:-1]), 4: str(len(wb_rel) - 1)},
        })),
        ("whole-body zero row populated", edit_rows({"input": {3: str(wb_live[0]), 4: "1"}})),
        ("whole-body reversed range", edit_rows({"live": {3: f"{wb_live[1]} to {wb_live[0]}"}})),
        ("whole-body duplicate arrow", edit_rows({"live": {3: f"{wb_live[0]}, {format_arrows(wb_live)}"}})),
        ("slice live count cell", edit_rows({"live": {2: str(int(row_map["live"][1][2]) + 1)}})),
        ("slice live endpoint annotation", edit_rows({"live": {1: flipped_slice_live}})),
        ("slice input arrows and count", edit_rows({
            "input": {1: format_arrows(sl_input[:-1]), 2: str(len(sl_input) - 1)},
        })),
        ("missing census row", edit_rows({}, drop=("unresolved",))),
    ]
    if wb_held:
        moved = wb_held[0]
        swapped_live = sorted(wb_live + [moved])
        swapped_held = [n for n in wb_held if n != moved]
        probes.extend([
            ("whole-body held count cell", edit_rows({"held": {4: str(len(wb_held) - 1)}})),
            ("whole-body held arrows cell", edit_rows({"held": {3: format_arrows(wb_held[:-1])}})),
            ("whole-body live/held swap with matching counts", edit_rows({
                "live": {3: format_arrows(swapped_live), 4: str(len(swapped_live))},
                "held": {3: format_arrows(swapped_held), 4: str(len(swapped_held))},
            })),
        ])
    probe_failures = []
    for name, mutated in probes:
        if mutated == contract_text:
            probe_failures.append(f"contract census probe {name!r} made no edit")
            continue
        errs, _ = check_contract_census(mutated, catalog_rows)
        if not errs:
            probe_failures.append(f"contract census probe {name!r} was not refused")
    return probe_failures, len(probes)


contract_path = CONTRACT
run_probes = True
if len(sys.argv) == 3 and sys.argv[1] == "--contract":
    contract_path = sys.argv[2]
    run_probes = False
elif len(sys.argv) != 1:
    sys.stderr.write(f"usage: {sys.argv[0]} [--contract PATH]\n")
    sys.exit(2)

contract_text = open(contract_path, encoding="utf-8").read()
contract_failures, contract_row_map = check_contract_census(contract_text, rows)
failures.extend(contract_failures)
probe_count = 0
if run_probes and not contract_failures:
    probe_failures, probe_count = run_contract_probes(contract_text, rows, contract_row_map)
    failures.extend(probe_failures)

print(f"map source: {MAP} (Direct couplings, lines {arrows[0][0]}-{arrows[-1][0]})")
print(f"map edges = {len(arrows)}; catalog rows = {len(rows)}")
print("slice census: " + "; ".join(f"{k} = {v}" for k, v in slice_census.items()))
for kind in SLICE_LINES:
    print(f"  {kind:<10} {[r['line'] for r in rows if r['slice'] == kind]}")
print("whole body census: " + "; ".join(f"{k} = {v}" for k, v in body_census.items()))
print(f"contract census table: {contract_path} ({len(contract_row_map)} rows"
      + (f", {probe_count} probes)" if run_probes else ")"))
print(f"speciation's readers: map rows = {len(map_readers)}; catalog rows = {len(crate_readers)}")
print(f"read grants: map rows = {len(map_grants)}; catalog rows = {len(crate_grants)}")
print("parse, line, endpoints and label equality, order, uniqueness, reasons, holders, tickets, both censuses, "
      "contract census table, speciation's readers and the read grants:",
      "PASS" if not failures else "FAIL")
for failure in failures:
    print("  " + failure)
print()
print("line from->to  slice       | whole body: relation, or payload: wired (ticket); held (holder) | map label")
for r in rows:
    parts = []
    if r["wired"]:
        parts.append(f"{r['payload']}: " + ", ".join(f"{name} ({ticket})" for name, _, ticket in r["wired"]))
    if r["held"]:
        parts.append("held " + ", ".join(f"{name} ({holder})" for name, _, holder, _ in r["held"]))
    print(f"{r['line']} {r['from']}->{r['to']}  {r['slice']:<10}  | {'; '.join(parts) or 'relation'}  | {r['label']}")
sys.exit(1 if failures else 0)
