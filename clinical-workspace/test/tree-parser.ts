import { lstatSync, readdirSync, readFileSync } from 'node:fs'
import { parseReadModel, type ReadModel } from '../src/chart-api.ts'
import { ENTRY_KINDS, isEntryKind, type EntryKind } from '../src/entry-kinds.ts'
import { isPatientTime, type PatientTime } from '../src/time.ts'
import { cmpEntries, cmpReadings, compareUtf8, tree, vitalSlug } from '../src/tree.ts'
import { VITALS, type VitalRow } from '../src/vitals.ts'

const utf8 = new TextDecoder('utf-8', { fatal: true })

export function readTree(dir: string): ReadonlyMap<string, string> {
  if (!lstatSync(dir).isDirectory()) throw new Error(`tree path is not a directory: ${dir}`)
  const out: [string, string][] = []
  const walk = (abs: string, rel: string) => {
    for (const name of readdirSync(abs)) {
      const p = `${abs}/${name}`
      const r = rel === '' ? name : `${rel}/${name}`
      const st = lstatSync(p)
      if (st.isDirectory()) walk(p, r)
      else if (st.isFile()) out.push([r, utf8.decode(readFileSync(p))])
      else throw new Error(`unsupported item in tree: ${r}`)
    }
  }
  walk(dir, '')
  return new Map(out.sort(([a], [b]) => compareUtf8(a, b)))
}

function fail(path: string, msg: string): never {
  throw new Error(`${path}: ${msg}`)
}

const rx = (re: RegExp, raw: string, path: string, what: string) => re.exec(raw) ?? fail(path, `bad ${what}: ${raw}`)
const part = (parts: readonly string[], idx: number, p: string, path: string, what: string) =>
  parts[idx]?.startsWith(p) ? parts[idx]!.slice(p.length) : fail(path, `expected ${what}`)

function makeReader(content: string, path: string) {
  if (!content.endsWith('\n')) fail(path, 'file must end with newline')
  const lines = content.slice(0, -1).split('\n')
  let i = 0
  return {
    lines,
    peek: () => lines[i],
    next: (w: string) => lines[i++] ?? fail(path, `expected ${w} at EOF`),
    expect: (s: string) => {
      if ((lines[i++] ?? fail(path, `expected ${s}`)) !== s) fail(path, `expected ${JSON.stringify(s)}`)
    },
    prefix: (p: string, w: string) => {
      const l = lines[i++] ?? fail(path, `expected ${w}`)
      return l.startsWith(p) ? l.slice(p.length) : fail(path, `expected ${w}`)
    },
    end: () => {
      if (i !== lines.length) fail(path, 'unexpected trailing line')
    },
  }
}

function dec(raw: string, path: string, what: string): string {
  if (raw.startsWith('"')) {
    if (raw.trim() !== raw || /[\x00-\x1f\x7f\u2028\u2029|]/.test(raw)) fail(path, `bad quoted ${what}`)
    try {
      const v: unknown = JSON.parse(raw)
      if (typeof v === 'string') return v
    } catch {}
    fail(path, `invalid JSON ${what}`)
  }
  if (!raw || raw.trim() !== raw || /[\x00-\x1f\x7f\u2028\u2029|]/.test(raw)) fail(path, `bad ${what}`)
  return raw
}

function parseTime(raw: string, path: string, what: string): PatientTime {
  const m = rx(/^(\d{2,}):([0-5]\d):([0-5]\d)(?:\.(\d{9}))?$/, raw, path, what)
  if ((m[1]!.length > 2 && m[1]!.startsWith('0')) || m[4] === '000000000') fail(path, `non-canonical ${what}: ${raw}`)
  const ns = ((BigInt(m[1]!) * 60n + BigInt(m[2]!)) * 60n + BigInt(m[3]!)) * 1_000_000_000n + BigInt(m[4] ?? '0')
  const n = Number(ns)
  if (ns > BigInt(Number.MAX_SAFE_INTEGER) || !isPatientTime(n)) fail(path, `${what} out of range`)
  return n
}

function parseIntStrict(raw: string, min: number, path: string, what: string): number {
  if (!/^-?(?:0|[1-9]\d*)$/.test(raw) || raw === '-0') fail(path, `bad integer ${what}: ${raw}`)
  const n = Number(raw)
  if (!Number.isSafeInteger(n) || n < min) fail(path, `out-of-range ${what}: ${raw}`)
  return n
}

function parseNum(raw: string, path: string, what: string): number {
  if (!raw || raw.trim() !== raw) fail(path, `bad number ${what}`)
  const n = Number(raw)
  if (!Number.isFinite(n) || (Object.is(n, -0) ? raw !== '-0' : String(n) !== raw)) fail(path, `non-canonical ${what}: ${raw}`)
  return n
}

function parseEntryFile(path: string, text: string, pathKind: EntryKind, expectedPatient: string) {
  const r = makeReader(text, path)
  const head = r.next('entry header').split(' | ')
  if (head.length !== 4) fail(path, 'bad entry header')
  const entry = dec(part(head, 0, 'Entry: ', path, 'Entry'), path, 'Entry')
  if (part(head, 1, 'Kind: ', path, 'Kind') !== pathKind) fail(path, 'kind mismatch')
  const patient = dec(part(head, 2, 'Patient: ', path, 'Patient'), path, 'Patient')
  if (patient !== expectedPatient) fail(path, 'patient mismatch')
  const versions = parseIntStrict(part(head, 3, 'Versions: ', path, 'Versions'), 1, path, 'Versions')
  r.expect('Provenance: clinician chart entry')
  const readVersion = (num: number, current: boolean) => {
    r.expect('')
    const vh = r.next('Version').split(' | ')
    const times = r.next('Care/Charted').split(' | ')
    if (vh.length !== 4 || vh[0] !== `Version ${num}${current ? ' (current)' : ''}` || times.length !== 2) fail(path, 'bad version metadata')
    const author = { name: dec(vh[1]!, path, 'Author'), id: dec(vh[2]!, path, 'Id'), discipline: vh[3]! }
    const care = parseTime(part(times, 0, 'Care: ', path, 'Care'), path, 'Care')
    const charted = parseTime(rx(/^(\S+) \(([^)]+)\)$/, part(times, 1, 'Charted: ', path, 'Charted'), path, 'Charted')[1]!, path, 'Charted')
    const content: Record<string, unknown> = {}
    for (const f of ENTRY_KINDS[pathKind].fields) {
      if (f.input === 'multiline') {
        r.expect(`${f.label}:`)
        const ls: string[] = []
        while (r.peek()?.startsWith('| ')) ls.push(r.next('line').slice(2))
        if (ls.length === 0) fail(path, `missing ${f.name}`)
        content[f.name] = ls.join('\n')
      } else if (Array.isArray(f.input)) {
        const raw = r.prefix(`${f.label}: `, f.label)
        content[f.name] = (f.input.find((o) => raw === `${o.value} (${o.label})`) ?? fail(path, `invalid ${f.name}`)).value
      } else if (f.input === 'line') {
        const raw = r.prefix(`${f.label}: `, f.label)
        const str = dec(raw, path, f.name)
        const sf = f.parse(str, 'read')
        if (sf.ok) content[f.name] = sf.value
        else {
          if (raw.startsWith('"')) fail(path, sf.reason)
          const nf = f.parse(parseNum(raw, path, f.name), 'read')
          if (!nf.ok) fail(path, nf.reason)
          content[f.name] = nf.value
        }
      }
    }
    return { entry, patient, kind: pathKind, number: num, care, charted, author, content }
  }
  const current = readVersion(versions, true)
  const earlier = Array.from({ length: versions - 1 }, (_, idx) => readVersion(versions - 1 - idx, false)).reverse()
  r.end()
  return { ...current, versions, earlier }
}

function parseStatementsFile(text: string) {
  const path = 'monitor/statements.txt'
  const r = makeReader(text, path)
  const count = parseIntStrict(rx(/^Channel statements \((0|[1-9]\d*)\)$/, r.next('header'), path, 'header')[1]!, 0, path, 'count')
  if (count === 0) {
    r.expect('None.')
    r.end()
    return []
  }
  r.expect(`at | arrived | device | boot | seq | ${VITALS.map((v) => v.vital).join(' | ')}`)
  const out = Array.from({ length: count }, () => {
    const p = r.next('statement').split(' | ')
    if (p.length !== 5 + VITALS.length) fail(path, 'bad statement column count')
    return {
      at: parseTime(p[0]!, path, 'at'),
      arrived: parseTime(p[1]!, path, 'arrived'),
      device: dec(p[2]!, path, 'device'),
      boot: dec(p[3]!, path, 'boot'),
      sequence: parseIntStrict(p[4]!, 1, path, 'sequence'),
      channels: Object.fromEntries(VITALS.map((row, idx) => [row.vital, p[5 + idx]])),
    }
  })
  r.end()
  return out
}

function parseMinuteFile(path: string, text: string, row: VitalRow) {
  const r = makeReader(text, path)
  r.next('Vital/Minute header')
  if (r.next('Missing') === 'Missing:') while (r.peek()?.startsWith('- ')) r.next('missing')
  if (r.peek() === 'Readings: none') {
    r.next('Readings: none')
    r.end()
    return []
  }
  r.expect('Device boots:')
  const boots: { device: string; boot: string }[] = []
  while (r.peek()?.startsWith('- #')) {
    const bm = rx(/^- #([1-9]\d*): (.+)$/, r.next('boot'), path, 'boot')
    const parts = bm[2]!.split(' | ')
    if (parseIntStrict(bm[1]!, 1, path, 'boot index') !== boots.length + 1 || parts.length !== 2) fail(path, 'bad Device boots entry')
    boots.push({ device: dec(parts[0]!, path, 'device'), boot: dec(parts[1]!, path, 'boot') })
  }
  const count = parseIntStrict(rx(/^Readings \(([1-9]\d*)\):$/, r.next('Readings header'), path, 'Readings header')[1]!, 1, path, 'reading count')
  r.expect('Legend: = in available means collected; = in arrived means available')
  r.expect(`collected | value (${row.unit}) | available | arrived | src | seq`)
  const readings = Array.from({ length: count }, () => {
    const p = r.next('reading').split(' | ')
    if (p.length !== 6) fail(path, 'bad reading columns')
    const collected = parseTime(p[0]!, path, 'collected')
    const valRaw = p[1]!
    const value =
      valRaw.startsWith('absent (') && valRaw.endsWith(')') ? { kind: 'absent', reason: valRaw.slice(8, -1) } : { kind: 'present', value: parseNum(valRaw, path, 'value') }
    const available = p[2] === '=' ? collected : parseTime(p[2]!, path, 'available')
    if (available < collected) fail(path, 'available before collected')
    const arrived = p[3] === '= (on time)' ? available : parseTime(rx(/^(\S+) \(([^)]+)\)$/, p[3]!, path, 'arrived')[1]!, path, 'arrived')
    const bIdx = parseIntStrict(rx(/^#([1-9]\d*)$/, p[4]!, path, 'src')[1]!, 1, path, 'src')
    if (bIdx > boots.length) fail(path, 'invalid src')
    return { ...boots[bIdx - 1]!, sequence: parseIntStrict(p[5]!, 1, path, 'seq'), vital: row.vital, collected, available, arrived, value }
  })
  r.end()
  return readings
}

export function parseTree(files: ReadonlyMap<string, string>): ReadModel {
  const indexText = files.get('index.txt') ?? fail('index.txt', 'missing')
  const stmtText = files.get('monitor/statements.txt') ?? fail('monitor/statements.txt', 'missing')
  const slugMap = new Map(VITALS.map((row) => [vitalSlug(row.vital), row]))
  const entryPaths: { path: string; kind: EntryKind }[] = []
  const minuteFiles: { path: string; row: VitalRow }[] = []
  for (const path of files.keys()) {
    if (path === 'index.txt' || path === 'monitor/statements.txt') continue
    const em = /^entries\/([^/]+)\/([^/]+)\.txt$/.exec(path)
    const mm = /^monitor\/([^/]+)\/([^/]+)\.txt$/.exec(path)
    if (em && isEntryKind(em[1])) entryPaths.push({ path, kind: em[1] })
    else if (mm && slugMap.has(mm[1]!)) {
      parseTime(`${rx(/^\d{2,}-[0-5]\d$/, mm[2]!, path, 'minute slug')[0].replace('-', ':')}:00`, path, 'minute')
      minuteFiles.push({ path, row: slugMap.get(mm[1]!)! })
    } else fail(path, 'unexpected file in tree')
  }

  const ir = makeReader(indexText, 'index.txt')
  ir.expect('Chart index')
  const patient = dec(ir.prefix('Patient: ', 'Patient'), 'index.txt', 'Patient')
  ir.expect('Synthetic: yes')
  const specId = dec(ir.prefix('Run spec: ', 'Run spec'), 'index.txt', 'Run spec')
  const rm = rx(/^Run: (\S+) through (\S+) \| Anchor: (-?(?:0|[1-9]\d*)) ms \| Now: (\S+)$/, ir.next('Run'), 'index.txt', 'Run')
  const run = {
    specId,
    patient,
    start: parseTime(rm[1]!, 'index.txt', 'Run start'),
    end: parseTime(rm[2]!, 'index.txt', 'Run end'),
    anchor: parseIntStrict(rm[3]!, Number.MIN_SAFE_INTEGER, 'index.txt', 'Anchor'),
  }
  const now = parseTime(rm[4]!, 'index.txt', 'Now')

  const mHeading = 'Missing monitor seconds (from statement at through the second before now)'
  const mIdx = ir.lines.indexOf(mHeading)
  if (mIdx < 0 || mIdx !== ir.lines.lastIndexOf(mHeading)) fail('index.txt', `missing ${mHeading}`)
  const missing: Record<string, unknown>[] = []
  if (ir.lines[mIdx + 1] !== 'None.') {
    for (let j = mIdx + 1; j < ir.lines.length && ir.lines[j] !== ''; j++) {
      const p = (ir.lines[j]!.startsWith('- ') ? ir.lines[j]!.slice(2) : fail('index.txt', 'bad missing line')).split(' | ')
      if (p.length !== 3 || !VITALS.some((v) => v.vital === p[0])) fail('index.txt', 'bad missing span')
      const mm = rx(/^(\S+) through (\S+) \(([1-9]\d*) s missing\)$/, p[2]!, 'index.txt', 'missing span')
      missing.push({ device: dec(p[1]!, 'index.txt', 'device'), vital: p[0], from: parseTime(mm[1]!, 'index.txt', 'from'), through: parseTime(mm[2]!, 'index.txt', 'through') })
    }
  }

  const entries = entryPaths.map(({ path, kind }) => parseEntryFile(path, files.get(path)!, kind, patient))
  const readings = minuteFiles.flatMap(({ path, row }) => parseMinuteFile(path, files.get(path)!, row))
  const validated = parseReadModel({ run, now, entries, readings, statements: parseStatementsFile(stmtText), missing })
  if (!validated.ok) fail('tree', validated.reason)

  const model: ReadModel = { ...validated.value, entries: [...validated.value.entries].sort(cmpEntries), readings: [...validated.value.readings].sort(cmpReadings) }
  if (new Set(model.entries.map((e) => e.entry)).size !== model.entries.length) fail('tree', 'duplicate entry id')
  const canonical = tree(model)
  if (canonical.size !== files.size) fail('tree', `file count ${files.size} !== expected ${canonical.size}`)
  for (const [p, expectedBody] of canonical) if (files.get(p) !== expectedBody) fail(p, 'file contents or canonical order mismatch')
  return model
}
