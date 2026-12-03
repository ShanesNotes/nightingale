import { readdirSync, readFileSync, statSync } from 'node:fs'
import {
  parseReadModel,
  type Discipline,
  type MissingSpan,
  type ReadModel,
  type ReadingView,
  type RunView,
  type StatementView,
} from '../src/chart-api.ts'
import {
  type BootId,
  type DeviceAbsence,
  type DeviceId,
  type DeviceValue,
  isBootId,
  isDeviceId,
  isPatientId,
  isSequence,
  type Sequence,
  type Source,
} from '../src/device.ts'
import { type EntryKind, isEntryKind } from '../src/entry-kinds.ts'
import {
  add,
  earlier,
  floorTo,
  formatDuration,
  isPatientTime,
  isWallTime,
  later,
  MINUTE,
  type PatientTime,
  SECOND,
  seconds,
  since,
} from '../src/time.ts'
import { perVital, VITALS, type Vital } from '../src/vitals.ts'

type ChartVitalRow = (typeof VITALS)[number]

const NANOSECONDS_PER_SECOND = 1_000_000_000
const NANOSECONDS_PER_MINUTE = 60 * NANOSECONDS_PER_SECOND
const utf8Decoder = new TextDecoder('utf-8', { fatal: true })
const utf8Encoder = new TextEncoder()

const DISCIPLINES: readonly Discipline[] = ['nurse', 'physician', 'respiratory therapist']
const ABSENCES: readonly DeviceAbsence[] = ['not collected', 'pending', 'invalid signal']

export function compareUtf8(a: string, b: string): number {
  let i = 0
  let j = 0
  while (i < a.length && j < b.length) {
    const ca = a.codePointAt(i)!
    const cb = b.codePointAt(j)!
    if (ca !== cb) return ca < cb ? -1 : 1
    i += ca > 0xffff ? 2 : 1
    j += cb > 0xffff ? 2 : 1
  }
  if (i < a.length) return 1
  if (j < b.length) return -1
  return 0
}

export function readTree(dir: string): ReadonlyMap<string, string> {
  const rootStat = statSync(dir)
  if (!rootStat.isDirectory()) throw new Error(`tree path is not a directory: ${dir}`)
  const collected: [string, string][] = []
  const walk = (absDir: string, relPrefix: string) => {
    for (const name of readdirSync(absDir)) {
      const absPath = `${absDir}/${name}`
      const relPath = relPrefix === '' ? name : `${relPrefix}/${name}`
      const st = statSync(absPath)
      if (st.isDirectory()) {
        walk(absPath, relPath)
      } else if (st.isFile()) {
        const text = utf8Decoder.decode(readFileSync(absPath))
        collected.push([relPath, text])
      } else {
        throw new Error(`unsupported file system item in tree: ${relPath}`)
      }
    }
  }
  walk(dir, '')
  collected.sort((a, b) => compareUtf8(a[0], b[0]))
  return new Map(collected)
}

function fail(path: string, message: string): never {
  throw new Error(`${path}: ${message}`)
}

function splitLines(content: string, path: string): readonly string[] {
  if (!content.endsWith('\n')) fail(path, 'file must end with a newline')
  return content.slice(0, -1).split('\n')
}

class LineReader {
  private readonly lines: readonly string[]
  private readonly path: string
  private index = 0

  constructor(content: string, path: string) {
    this.lines = splitLines(content, path)
    this.path = path
  }

  peek(): string | undefined {
    return this.lines[this.index]
  }

  atEnd(): boolean {
    return this.index >= this.lines.length
  }

  next(what: string): string {
    const line = this.lines[this.index]
    if (line === undefined) fail(this.path, `expected ${what} at end of file`)
    this.index += 1
    return line
  }

  expect(expected: string): void {
    const line = this.next(JSON.stringify(expected))
    if (line !== expected) fail(this.path, `expected ${JSON.stringify(expected)}, got ${JSON.stringify(line)}`)
  }

  expectPrefix(prefix: string, what: string): string {
    const line = this.next(what)
    if (!line.startsWith(prefix)) fail(this.path, `expected ${what} starting with ${JSON.stringify(prefix)}, got ${JSON.stringify(line)}`)
    return line.slice(prefix.length)
  }

  expectBlank(): void {
    const line = this.next('blank line')
    if (line !== '') fail(this.path, `expected blank line, got ${JSON.stringify(line)}`)
  }

  expectEnd(): void {
    if (!this.atEnd()) fail(this.path, `unexpected trailing line ${JSON.stringify(this.peek())}`)
  }
}

function encodeField(value: string): string {
  if (value.length > 0 && !/[\r\n|]/.test(value) && !value.startsWith('"') && value.trim() === value) {
    return value
  }
  return JSON.stringify(value).replaceAll('|', '\\u007c')
}

function decodeField(raw: string, path: string, what: string): string {
  if (raw.startsWith('"')) {
    if (raw.trim() !== raw || /[\r\n|]/.test(raw)) fail(path, `${what} is not a valid encoded field`)
    let parsed: unknown
    try {
      parsed = JSON.parse(raw)
    } catch {
      fail(path, `${what} is not valid JSON text`)
    }
    if (typeof parsed !== 'string') fail(path, `${what} must decode to text`)
    return parsed
  }
  if (raw.length === 0 || raw.trim() !== raw || /[\r\n|]/.test(raw)) {
    fail(path, `${what} is not a valid unquoted field`)
  }
  return raw
}

function safePathSegment(id: string): string {
  if (/^[A-Za-z0-9._-]+$/.test(id) && !id.startsWith('.')) return id
  const bytes = utf8Encoder.encode(id)
  let out = ''
  for (let i = 0; i < bytes.length; i += 1) {
    const b = bytes[i]!
    const isSafeChar =
      (b >= 0x41 && b <= 0x5a) ||
      (b >= 0x61 && b <= 0x7a) ||
      (b >= 0x30 && b <= 0x39) ||
      b === 0x2e ||
      b === 0x5f ||
      b === 0x2d
    if (isSafeChar && !(i === 0 && b === 0x2e)) {
      out += String.fromCharCode(b)
    } else {
      out += `%${b.toString(16).toUpperCase().padStart(2, '0')}`
    }
  }
  return out
}

function vitalSlug(vital: Vital): string {
  return vital.replaceAll(' ', '-')
}

function formatExactTime(t: PatientTime): string {
  const wholeSec = Math.floor(t / NANOSECONDS_PER_SECOND)
  const remNs = t % NANOSECONDS_PER_SECOND
  const h = String(Math.floor(wholeSec / 3600)).padStart(2, '0')
  const m = String(Math.floor(wholeSec / 60) % 60).padStart(2, '0')
  const s = String(wholeSec % 60).padStart(2, '0')
  return remNs === 0 ? `${h}:${m}:${s}` : `${h}:${m}:${s}.${String(remNs).padStart(9, '0')}`
}

function parseExactTime(raw: string, path: string, what: string): PatientTime {
  const match = /^(\d{2,}):([0-5]\d):([0-5]\d)(?:\.(\d{9}))?$/.exec(raw)
  if (match === null) fail(path, `${what} is not an exact patient time: ${JSON.stringify(raw)}`)
  const hStr = match[1]!
  const mStr = match[2]!
  const sStr = match[3]!
  const nsStr = match[4]
  if (hStr.length > 2 && hStr.startsWith('0')) fail(path, `${what} has non-canonical hour padding: ${raw}`)
  if (nsStr === '000000000') fail(path, `${what} has zero sub-second padding: ${raw}`)
  const totalNs =
    ((BigInt(hStr) * 60n + BigInt(mStr)) * 60n + BigInt(sStr)) * BigInt(NANOSECONDS_PER_SECOND) + BigInt(nsStr ?? '0')
  if (totalNs > BigInt(Number.MAX_SAFE_INTEGER)) fail(path, `${what} exceeds safe integer nanoseconds: ${raw}`)
  const ns = Number(totalNs)
  if (!isPatientTime(ns)) fail(path, `${what} is not a patient time: ${raw}`)
  return ns
}

function parseIntStrict(raw: string, min: number, path: string, what: string): number {
  if (!/^-?(?:0|[1-9]\d*)$/.test(raw)) fail(path, `${what} is not a canonical integer: ${JSON.stringify(raw)}`)
  const n = Number(raw)
  if (!Number.isSafeInteger(n) || n < min) fail(path, `${what} is out of range: ${raw}`)
  return n
}

function parseExactNumber(raw: string, path: string, what: string): number {
  if (raw.length === 0 || raw.trim() !== raw) fail(path, `${what} is empty or padded: ${JSON.stringify(raw)}`)
  const n = Number(raw)
  if (!Number.isFinite(n) || Object.is(n, -0) || String(n) !== raw) {
    fail(path, `${what} is not a canonical finite number: ${JSON.stringify(raw)}`)
  }
  return n
}

function formatLateness(laterTime: PatientTime, earlierTime: PatientTime): string {
  const diff = since(laterTime, earlierTime)
  if (diff <= 0) return 'on time'
  const rem = diff % NANOSECONDS_PER_SECOND
  if (rem === 0) return `late by ${formatDuration(diff)}`
  if (diff < NANOSECONDS_PER_SECOND) return `late by ${diff} ns`
  return `late by ${formatDuration(seconds(Math.floor(diff / NANOSECONDS_PER_SECOND)))} ${rem} ns`
}

function parseMinuteSlug(slug: string, path: string): PatientTime {
  const match = /^(\d{2,})-([0-5]\d)$/.exec(slug)
  if (match === null) fail(path, `invalid minute slug: ${slug}`)
  const hStr = match[1]!
  const mStr = match[2]!
  if (hStr.length > 2 && hStr.startsWith('0')) fail(path, `non-canonical minute hour padding: ${slug}`)
  const wholeMinutes = BigInt(hStr) * 60n + BigInt(mStr)
  const ns = wholeMinutes * BigInt(NANOSECONDS_PER_MINUTE)
  if (ns > BigInt(Number.MAX_SAFE_INTEGER)) fail(path, `minute exceeds safe integer nanoseconds: ${slug}`)
  const value = Number(ns)
  if (!isPatientTime(value)) fail(path, `minute is not a valid patient time: ${slug}`)
  return value
}

function minuteSlug(minute: PatientTime): string {
  const wholeMin = Math.floor(minute / NANOSECONDS_PER_MINUTE)
  return `${String(Math.floor(wholeMin / 60)).padStart(2, '0')}-${String(wholeMin % 60).padStart(2, '0')}`
}

function countMissingSeconds(from: PatientTime, through: PatientTime): number {
  return Math.floor((through - from) / NANOSECONDS_PER_SECOND) + 1
}

function minuteEnd(minute: PatientTime): PatientTime {
  const end = add(minute, MINUTE) - 1
  if (!isPatientTime(end)) throw new Error(`invalid minute end: ${end}`)
  return end
}

function requireDeviceId(value: string, path: string): DeviceId {
  if (!isDeviceId(value)) fail(path, `invalid device id: ${JSON.stringify(value)}`)
  return value
}

function requireBootId(value: string, path: string): BootId {
  if (!isBootId(value)) fail(path, `invalid boot id: ${JSON.stringify(value)}`)
  return value
}

function requireSequence(value: number, path: string): Sequence {
  if (!isSequence(value)) fail(path, `invalid sequence: ${value}`)
  return value
}

function isReadingLate(reading: Pick<ReadingView, 'available' | 'arrived'>): boolean {
  return floorTo(reading.arrived, SECOND) > floorTo(reading.available, SECOND)
}

function parseSource(raw: string, path: string, what: string): Source {
  if (raw === 'sourced' || raw === 'no source') return raw
  fail(path, `${what} must be "sourced" or "no source", got ${JSON.stringify(raw)}`)
}

function parseDiscipline(raw: string, path: string): Discipline {
  const match = DISCIPLINES.find((d) => d === raw)
  if (match === undefined) fail(path, `unknown discipline: ${JSON.stringify(raw)}`)
  return match
}

type ParsedVersion = {
  readonly entry: string
  readonly patient: string
  readonly kind: EntryKind
  readonly number: number
  readonly care: PatientTime
  readonly charted: PatientTime
  readonly author: { readonly id: string; readonly name: string; readonly discipline: Discipline }
  readonly content: { readonly vital: Vital; readonly value: number } | { readonly text: string }
}

type ParsedEntry = ParsedVersion & {
  readonly versions: number
  readonly earlier: readonly ParsedVersion[]
  readonly path: string
}

function parseEntryVersionBlock(
  reader: LineReader,
  path: string,
  meta: { readonly entry: string; readonly patient: string; readonly kind: EntryKind; readonly number: number },
): ParsedVersion {
  const authorName = decodeField(reader.expectPrefix('Author: ', 'Author line'), path, 'Author')
  const authorId = decodeField(reader.expectPrefix('Author id: ', 'Author id line'), path, 'Author id')
  const discipline = parseDiscipline(reader.expectPrefix('Discipline: ', 'Discipline line'), path)
  const care = parseExactTime(reader.expectPrefix('Care time: ', 'Care time line'), path, 'Care time')
  const chartedRaw = reader.expectPrefix('Charted time: ', 'Charted time line')
  const chartedMatch = /^(\S+) \(([^)]+)\)$/.exec(chartedRaw)
  if (chartedMatch === null) fail(path, `malformed Charted time line: ${chartedRaw}`)
  const charted = parseExactTime(chartedMatch[1]!, path, 'Charted time')
  if (charted < care) fail(path, `charted time ${charted} is before care time ${care}`)
  const expectedLateness = formatLateness(charted, care)
  if (chartedMatch[2] !== expectedLateness) {
    fail(path, `expected lateness ${JSON.stringify(expectedLateness)}, got ${JSON.stringify(chartedMatch[2])}`)
  }

  let content: ParsedVersion['content']
  if (meta.kind === 'vital') {
    const vitalLine = reader.expectPrefix('Vital: ', 'Vital line')
    const vitalRow = VITALS.find((row) => vitalLine === `${row.vital} (${row.label}, ${row.unit})`)
    if (vitalRow === undefined) fail(path, `invalid vital description: ${vitalLine}`)
    const valueLine = reader.expectPrefix('Value: ', 'Value line')
    const suffix = ` ${vitalRow.unit}`
    if (!valueLine.endsWith(suffix)) fail(path, `value line missing expected unit ${vitalRow.unit}: ${valueLine}`)
    const value = parseExactNumber(valueLine.slice(0, valueLine.length - suffix.length), path, 'Value')
    content = { vital: vitalRow.vital, value }
  } else {
    reader.expect('Text:')
    const textLines: string[] = []
    while (true) {
      const nextLine = reader.peek()
      if (nextLine === undefined || !nextLine.startsWith('| ')) break
      reader.next('note text line')
      textLines.push(nextLine.slice(2))
    }
    if (textLines.length === 0) fail(path, 'note content must have at least one "| " line')
    content = { text: textLines.join('\n') }
  }

  return {
    entry: meta.entry,
    patient: meta.patient,
    kind: meta.kind,
    number: meta.number,
    care,
    charted,
    author: { id: authorId, name: authorName, discipline },
    content,
  }
}

function parseEntryFile(path: string, content: string, pathKind: EntryKind, expectedPatient: string): ParsedEntry {
  const reader = new LineReader(content, path)
  const entry = decodeField(reader.expectPrefix('Entry: ', 'Entry line'), path, 'Entry')
  const expectedPath = `entries/${pathKind}/${safePathSegment(entry)}.txt`
  if (path !== expectedPath) fail(path, `entry path mismatch: expected ${expectedPath}`)
  const kindRaw = reader.expectPrefix('Kind: ', 'Kind line')
  if (kindRaw !== pathKind) fail(path, `kind mismatch: expected ${pathKind}, got ${kindRaw}`)
  const patient = decodeField(reader.expectPrefix('Patient: ', 'Patient line'), path, 'Patient')
  if (patient !== expectedPatient) fail(path, `patient mismatch: expected ${expectedPatient}, got ${patient}`)
  const versions = parseIntStrict(reader.expectPrefix('Versions: ', 'Versions line'), 1, path, 'Versions')
  reader.expectBlank()

  const currentLine = reader.next('Current version header')
  const currentMatch = /^Current version \(version ([1-9]\d*) of ([1-9]\d*)\)$/.exec(currentLine)
  if (currentMatch === null) fail(path, `malformed Current version header: ${currentLine}`)
  const currentNum = parseIntStrict(currentMatch[1]!, 1, path, 'current version number')
  const totalNum = parseIntStrict(currentMatch[2]!, 1, path, 'current versions count')
  if (currentNum !== versions || totalNum !== versions) {
    fail(path, `version counts disagree: Versions=${versions}, header=(${currentNum} of ${totalNum})`)
  }
  const current = parseEntryVersionBlock(reader, path, { entry, patient, kind: pathKind, number: versions })
  reader.expectBlank()

  const earlierVersions: ParsedVersion[] = []
  if (versions === 1) {
    reader.expect('Earlier versions: none')
  } else {
    reader.expect('Earlier versions')
    for (let num = 1; num < versions; num += 1) {
      reader.expectBlank()
      reader.expect(`Version ${num}`)
      const prev = parseEntryVersionBlock(reader, path, { entry, patient, kind: pathKind, number: num })
      if (current.kind === 'vital' && prev.kind === 'vital') {
        if ('vital' in prev.content && 'vital' in current.content && prev.content.vital !== current.content.vital) {
          fail(path, `earlier version ${num} changed fixed field vital`)
        }
      }
      earlierVersions.push(prev)
    }
  }
  reader.expectEnd()

  return { ...current, versions, earlier: earlierVersions, path }
}

function compareStatements(a: StatementView, b: StatementView): number {
  return (
    a.at - b.at ||
    a.arrived - b.arrived ||
    compareUtf8(a.device, b.device) ||
    compareUtf8(a.boot, b.boot) ||
    a.sequence - b.sequence
  )
}

function compareReadings(a: ReadingView, b: ReadingView): number {
  return (
    a.collected - b.collected ||
    a.arrived - b.arrived ||
    compareUtf8(a.device, b.device) ||
    compareUtf8(a.boot, b.boot) ||
    a.sequence - b.sequence
  )
}

function compareEntries(a: ParsedEntry, b: ParsedEntry): number {
  return a.care - b.care || a.charted - b.charted || compareUtf8(a.entry, b.entry)
}

function deviceRanks(statements: readonly StatementView[]): ReadonlyMap<string, number> {
  const ranks = new Map<string, number>()
  for (const s of statements) {
    if (!ranks.has(s.device)) ranks.set(s.device, ranks.size)
  }
  return ranks
}

function compareDevices(ranks: ReadonlyMap<string, number>, a: string, b: string): number {
  const ra = ranks.get(a) ?? Infinity
  const rb = ranks.get(b) ?? Infinity
  if (ra !== rb) return ra - rb
  return compareUtf8(a, b)
}

function vitalOrder(vital: Vital): number {
  return VITALS.findIndex((row) => row.vital === vital)
}

function compareMissing(ranks: ReadonlyMap<string, number>, a: MissingSpan, b: MissingSpan): number {
  return (
    compareDevices(ranks, a.device, b.device) ||
    vitalOrder(a.vital) - vitalOrder(b.vital) ||
    a.from - b.from ||
    a.through - b.through
  )
}

function parseStatementsFile(content: string): readonly StatementView[] {
  const path = 'monitor/statements.txt'
  const reader = new LineReader(content, path)
  reader.expect('Device channel statements')
  const count = parseIntStrict(reader.expectPrefix('Count: ', 'Count line'), 0, path, 'Count')
  reader.expectBlank()

  if (count === 0) {
    reader.expect('None.')
    reader.expectEnd()
    return []
  }

  const parsed: StatementView[] = []
  for (let i = 0; i < count; i += 1) {
    const raw = reader.expectPrefix('- ', 'statement line')
    const parts = raw.split(' | ')
    const expectedParts = 5 + VITALS.length
    if (parts.length !== expectedParts) fail(path, `expected ${expectedParts} statement parts, got ${parts.length}`)
    const takePrefixed = (index: number, prefix: string, what: string): string => {
      const part = parts[index]!
      if (!part.startsWith(prefix)) fail(path, `expected ${what} starting with ${JSON.stringify(prefix)}, got ${JSON.stringify(part)}`)
      return part.slice(prefix.length)
    }
    const at = parseExactTime(takePrefixed(0, 'at: ', 'at'), path, 'statement at')
    const arrived = parseExactTime(takePrefixed(1, 'arrived: ', 'arrived'), path, 'statement arrived')
    const device = requireDeviceId(decodeField(takePrefixed(2, 'device: ', 'device'), path, 'statement device'), path)
    const boot = requireBootId(decodeField(takePrefixed(3, 'boot: ', 'boot'), path, 'statement boot'), path)
    const sequence = requireSequence(parseIntStrict(takePrefixed(4, 'sequence: ', 'sequence'), 1, path, 'statement sequence'), path)
    const channelMap = new Map<Vital, Source>()
    for (let v = 0; v < VITALS.length; v += 1) {
      const row = VITALS[v]!
      channelMap.set(row.vital, parseSource(takePrefixed(5 + v, `${row.vital}: `, row.vital), path, row.vital))
    }
    const stmt: StatementView = {
      device,
      boot,
      sequence,
      at,
      arrived,
      channels: perVital((vital) => channelMap.get(vital)!),
    }
    const prev = parsed.at(-1)
    if (prev !== undefined && compareStatements(prev, stmt) > 0) {
      fail(path, 'statements are not in canonical order')
    }
    parsed.push(stmt)
  }
  reader.expectEnd()
  return parsed
}

type ParsedStatus = {
  readonly readingsCount: number
  readonly missingSeconds: number
  readonly spans: readonly MissingSpan[]
  readonly minuteSummaries: readonly { readonly slug: string; readonly readings: number; readonly missingSeconds: number }[]
}

function parseVitalStatusFile(
  path: string,
  content: string,
  row: ChartVitalRow,
  statements: readonly StatementView[],
  ranks: ReadonlyMap<string, number>,
): ParsedStatus {
  const reader = new LineReader(content, path)
  reader.expect(`Vital: ${row.vital} (${row.label}, ${row.unit})`)
  const readingsCount = parseIntStrict(reader.expectPrefix('Readings: ', 'Readings count'), 0, path, 'Readings')
  const missingSeconds = parseIntStrict(reader.expectPrefix('Missing seconds: ', 'Missing seconds count'), 0, path, 'Missing seconds')
  reader.expectBlank()

  reader.expect('Channel status')
  const devices = [...new Set(statements.map((s) => s.device))].sort((a, b) => compareDevices(ranks, a, b))
  if (devices.length === 0) {
    reader.expect('No device has made a channel statement.')
  } else {
    for (const device of devices) {
      const latest = statements.filter((s) => s.device === device).at(-1)!
      const expected = `- ${encodeField(latest.device)}: ${latest.channels[row.vital]} at ${formatExactTime(latest.at)} (boot: ${encodeField(latest.boot)}, sequence: ${latest.sequence})`
      reader.expect(expected)
    }
  }
  reader.expectBlank()

  reader.expect('Missing spans')
  const spans: MissingSpan[] = []
  if (reader.peek() === 'None.') {
    reader.next('None.')
  } else {
    while (reader.peek() !== undefined && reader.peek() !== '') {
      const raw = reader.expectPrefix('- ', 'missing span line')
      const parts = raw.split(' | ')
      if (parts.length !== 4) fail(path, `expected 4 missing span parts, got ${parts.length}`)
      const take = (idx: number, prefix: string, what: string) => {
        const part = parts[idx]!
        if (!part.startsWith(prefix)) fail(path, `expected ${what}`)
        return part.slice(prefix.length)
      }
      const device = decodeField(take(0, 'device: ', 'device'), path, 'missing span device')
      if (!isDeviceId(device)) fail(path, 'missing span device failed validation')
      const from = parseExactTime(take(1, 'from: ', 'from'), path, 'missing span from')
      const through = parseExactTime(take(2, 'through: ', 'through'), path, 'missing span through')
      if (through < from) fail(path, `missing span ends before it starts: ${from} > ${through}`)
      const missingPart = take(3, 'missing: ', 'missing count')
      if (!missingPart.endsWith(' s')) fail(path, `missing count must end with " s": ${missingPart}`)
      const count = parseIntStrict(missingPart.slice(0, -2), 1, path, 'missing span seconds')
      const expectedCount = countMissingSeconds(from, through)
      if (count !== expectedCount) fail(path, `missing span count ${count} !== expected ${expectedCount}`)
      const span: MissingSpan = { device, vital: row.vital, from, through }
      const prev = spans.at(-1)
      if (prev !== undefined && compareMissing(ranks, prev, span) > 0) {
        fail(path, 'missing spans in status.txt are not in canonical order')
      }
      spans.push(span)
    }
    if (spans.length === 0) fail(path, 'Missing spans section cannot be empty')
  }
  const sumMissing = spans.reduce((sum, s) => sum + countMissingSeconds(s.from, s.through), 0)
  if (sumMissing !== missingSeconds) {
    fail(path, `Missing seconds header (${missingSeconds}) disagrees with sum of spans (${sumMissing})`)
  }
  reader.expectBlank()

  reader.expect('Minute files')
  const minuteSummaries: { readonly slug: string; readonly readings: number; readonly missingSeconds: number }[] = []
  if (reader.peek() === 'None.') {
    reader.next('None.')
  } else {
    let prevMinute = -1
    while (reader.peek() !== undefined && reader.peek() !== '') {
      const line = reader.next('minute file summary')
      const match = /^- (\d{2,}-[0-5]\d)\.txt \((0|[1-9]\d*) readings, (0|[1-9]\d*) missing s\)$/.exec(line)
      if (match === null) fail(path, `malformed minute file summary: ${line}`)
      const slug = match[1]!
      const minuteTime = parseMinuteSlug(slug, path)
      if (minuteTime <= prevMinute) fail(path, `minute files are not strictly ascending: ${slug}`)
      prevMinute = minuteTime
      const minuteReadings = parseIntStrict(match[2]!, 0, path, 'minute reading count')
      const minuteMissing = parseIntStrict(match[3]!, 0, path, 'minute missing count')
      if (minuteReadings === 0 && minuteMissing === 0) {
        fail(path, `minute file summary must count at least one reading or missing second: ${slug}`)
      }
      minuteSummaries.push({
        slug,
        readings: minuteReadings,
        missingSeconds: minuteMissing,
      })
    }
    if (minuteSummaries.length === 0) fail(path, 'Minute files section cannot be empty')
  }
  reader.expectEnd()

  return { readingsCount, missingSeconds, spans, minuteSummaries }
}

function parseReadingValue(raw: string, row: ChartVitalRow, path: string): DeviceValue {
  if (raw.startsWith('absent (')) {
    if (!raw.endsWith(')')) fail(path, `malformed absent reading value: ${raw}`)
    const reasonRaw = raw.slice('absent ('.length, -1)
    const reason = ABSENCES.find((r) => r === reasonRaw)
    if (reason === undefined) fail(path, `unknown absence reason: ${reasonRaw}`)
    return { kind: 'absent', reason }
  }
  const suffix = ` ${row.unit}`
  if (!raw.endsWith(suffix)) fail(path, `reading value missing unit ${row.unit}: ${raw}`)
  const value = parseExactNumber(raw.slice(0, raw.length - suffix.length), path, 'reading value')
  return { kind: 'present', value }
}

function parseMinuteFile(
  path: string,
  content: string,
  row: ChartVitalRow,
  minute: PatientTime,
  statements: readonly StatementView[],
  ranks: ReadonlyMap<string, number>,
  vitalSpans: readonly MissingSpan[],
): readonly ReadingView[] {
  const reader = new LineReader(content, path)
  reader.expect(`Vital: ${row.vital} (${row.label}, ${row.unit})`)
  const slug = minuteSlug(minute)
  reader.expect(`Minute: ${slug.replace('-', ':')}`)
  reader.expectBlank()

  const minEnd = minuteEnd(minute)

  reader.expect('Channel status')
  const devices = [...new Set(statements.filter((s) => s.at <= minEnd).map((s) => s.device))].sort((a, b) =>
    compareDevices(ranks, a, b),
  )
  const expectedChannelLines: string[] = []
  for (const device of devices) {
    const devStmts = statements.filter((s) => s.device === device && s.at <= minEnd)
    const latestBeforeOrAt = devStmts.filter((s) => s.at <= minute).at(-1)
    const duringMinute = devStmts.filter((s) => s.at > minute)
    const selected = latestBeforeOrAt === undefined ? duringMinute : [latestBeforeOrAt, ...duringMinute]
    for (const s of selected) {
      expectedChannelLines.push(`- ${encodeField(s.device)}: ${s.channels[row.vital]} (from ${formatExactTime(s.at)})`)
    }
  }
  if (expectedChannelLines.length === 0) {
    reader.expect('No device statement in effect.')
  } else {
    for (const expected of expectedChannelLines) reader.expect(expected)
  }
  reader.expectBlank()

  reader.expect('Missing in this minute')
  const overlapping = vitalSpans.filter((span) => floorTo(span.from, MINUTE) <= minute && minute <= floorTo(span.through, MINUTE))
  if (overlapping.length === 0) {
    reader.expect('None.')
  } else {
    for (const span of overlapping) {
      const clippedFrom = later(span.from, minute)
      const clippedThrough = earlier(span.through, minEnd)
      const count = countMissingSeconds(clippedFrom, clippedThrough)
      const expected = `- device: ${encodeField(span.device)} | ${formatExactTime(clippedFrom)} through ${formatExactTime(clippedThrough)} (${count} s missing; full span ${formatExactTime(span.from)} through ${formatExactTime(span.through)})`
      reader.expect(expected)
    }
  }
  reader.expectBlank()

  reader.expect('Readings')
  const readings: ReadingView[] = []
  if (reader.peek() === 'None.') {
    reader.next('None.')
  } else {
    while (reader.peek() !== undefined) {
      const raw = reader.expectPrefix('- ', 'reading line')
      const parts = raw.split(' | ')
      if (parts.length !== 7) fail(path, `expected 7 reading parts, got ${parts.length}`)
      const collected = parseExactTime(parts[0]!, path, 'reading collected')
      if (floorTo(collected, MINUTE) !== minute) {
        fail(path, `reading collected time ${collected} does not belong to minute ${minute}`)
      }
      const take = (idx: number, prefix: string, what: string) => {
        const part = parts[idx]!
        if (!part.startsWith(prefix)) fail(path, `expected ${what}`)
        return part.slice(prefix.length)
      }
      const value = parseReadingValue(take(1, 'value: ', 'value'), row, path)
      const available = parseExactTime(take(2, 'available: ', 'available'), path, 'reading available')
      if (available < collected) fail(path, `reading available ${available} is before collected ${collected}`)
      const arrivedRaw = take(3, 'arrived: ', 'arrived')
      const arrivedMatch = /^(\S+) \(([^)]+)\)$/.exec(arrivedRaw)
      if (arrivedMatch === null) fail(path, `malformed arrived field: ${arrivedRaw}`)
      const arrived = parseExactTime(arrivedMatch[1]!, path, 'reading arrived')
      const expectedLate = isReadingLate({ available, arrived }) ? formatLateness(arrived, available) : 'on time'
      if (arrivedMatch[2] !== expectedLate) {
        fail(path, `expected reading lateness ${JSON.stringify(expectedLate)}, got ${JSON.stringify(arrivedMatch[2])}`)
      }
      const device = requireDeviceId(decodeField(take(4, 'device: ', 'device'), path, 'reading device'), path)
      const boot = requireBootId(decodeField(take(5, 'boot: ', 'boot'), path, 'reading boot'), path)
      const sequence = requireSequence(parseIntStrict(take(6, 'sequence: ', 'sequence'), 1, path, 'reading sequence'), path)
      const reading: ReadingView = { device, boot, sequence, vital: row.vital, collected, available, arrived, value }
      const prev = readings.at(-1)
      if (prev !== undefined && compareReadings(prev, reading) > 0) {
        fail(path, 'readings in minute file are not in canonical order')
      }
      readings.push(reading)
    }
    if (readings.length === 0) fail(path, 'Readings section cannot be empty')
  }
  reader.expectEnd()

  if (readings.length === 0 && overlapping.length === 0) {
    fail(path, 'minute file exists with neither readings nor missing spans')
  }
  return readings
}

function parseIndexAndVerify(
  content: string,
  entries: readonly ParsedEntry[],
  readings: readonly ReadingView[],
  statements: readonly StatementView[],
  missing: readonly MissingSpan[],
  ranks: ReadonlyMap<string, number>,
): { readonly run: RunView; readonly now: PatientTime } {
  const path = 'index.txt'
  const reader = new LineReader(content, path)
  reader.expect('Chart index')
  const patient = decodeField(reader.expectPrefix('Patient: ', 'Patient'), path, 'Patient')
  reader.expect('Synthetic: yes (recorded run)')
  const specId = decodeField(reader.expectPrefix('Run spec: ', 'Run spec'), path, 'Run spec')
  const start = parseExactTime(reader.expectPrefix('Run start: ', 'Run start'), path, 'Run start')
  const end = parseExactTime(reader.expectPrefix('Run end: ', 'Run end'), path, 'Run end')
  const anchorRaw = reader.expectPrefix('Run anchor: ', 'Run anchor')
  if (!anchorRaw.endsWith(' ms')) fail(path, `Run anchor must end with " ms": ${anchorRaw}`)
  const anchorNum = parseIntStrict(anchorRaw.slice(0, -3), Number.MIN_SAFE_INTEGER, path, 'Run anchor')
  if (!isWallTime(anchorNum)) fail(path, `Run anchor is not a wall time: ${anchorNum}`)
  const now = parseExactTime(reader.expectPrefix('Patient time now: ', 'Patient time now'), path, 'Patient time now')
  reader.expectBlank()

  const vitalCount = entries.filter((e) => e.kind === 'vital').length
  const noteCount = entries.filter((e) => e.kind === 'note').length

  reader.expect('Folders')
  reader.expect(`- entries/vital/: clinician-charted vital entries (${vitalCount} entries)`)
  reader.expect(`- entries/note/: clinician-charted free-text notes (${noteCount} entries)`)
  reader.expect('- monitor/: bedside device channel statements (monitor/statements.txt) and readings by vital and minute (separate from chart entries)')
  reader.expectBlank()

  reader.expect('Entries by kind')
  reader.expect(`- vital: ${vitalCount}`)
  reader.expect(`- note: ${noteCount}`)
  reader.expect(`- total: ${vitalCount + noteCount}`)
  reader.expectBlank()

  reader.expect('Late chart entries')
  const lateEntryLines: string[] = []
  for (const entry of entries) {
    const allVersions = [...entry.earlier, entry]
    for (const v of allVersions) {
      if (v.charted > v.care) {
        const tag = v.number === entry.versions ? 'current' : 'earlier'
        lateEntryLines.push(
          `- ${entry.path} | ${entry.kind} | version ${v.number} of ${entry.versions} (${tag}) | author: ${encodeField(v.author.name)} | care: ${formatExactTime(v.care)} | charted: ${formatExactTime(v.charted)} | ${formatLateness(v.charted, v.care)}`,
        )
      }
    }
  }
  if (lateEntryLines.length === 0) {
    reader.expect('None.')
  } else {
    for (const expected of lateEntryLines) reader.expect(expected)
  }
  reader.expectBlank()

  reader.expect('Amended chart entries')
  const amendedLines = entries
    .filter((e) => e.versions > 1)
    .map((e) => `- ${e.path} | ${e.kind} | ${e.versions} versions | latest by ${encodeField(e.author.name)} at ${formatExactTime(e.charted)}`)
  if (amendedLines.length === 0) {
    reader.expect('None.')
  } else {
    for (const expected of amendedLines) reader.expect(expected)
  }
  reader.expectBlank()

  reader.expect('Late monitor readings')
  const lateReadingGroups: { readonly vital: Vital; readonly device: string; readonly count: number; readonly first: PatientTime; readonly last: PatientTime }[] = []
  for (const row of VITALS) {
    const lateForVital = readings.filter((r) => r.vital === row.vital && isReadingLate(r))
    const devices = [...new Set(lateForVital.map((r) => r.device))].sort((a, b) => compareDevices(ranks, a, b))
    for (const device of devices) {
      const ofDevice = lateForVital.filter((r) => r.device === device)
      lateReadingGroups.push({
        vital: row.vital,
        device,
        count: ofDevice.length,
        first: ofDevice[0]!.collected,
        last: ofDevice.at(-1)!.collected,
      })
    }
  }
  if (lateReadingGroups.length === 0) {
    reader.expect('None.')
  } else {
    for (const group of lateReadingGroups) {
      const expected = `- ${group.vital} | device: ${encodeField(group.device)} | ${group.count} late readings (${formatExactTime(group.first)} through ${formatExactTime(group.last)})`
      reader.expect(expected)
    }
  }
  reader.expectBlank()

  reader.expect('Missing monitor seconds')
  if (missing.length === 0) {
    reader.expect('None.')
  } else {
    for (const span of missing) {
      const expected = `- ${span.vital} | device: ${encodeField(span.device)} | ${formatExactTime(span.from)} through ${formatExactTime(span.through)} (${countMissingSeconds(span.from, span.through)} s missing)`
      reader.expect(expected)
    }
  }
  reader.expectBlank()

  reader.expect('Monitor channels')
  const allDevices = [...new Set(statements.map((s) => s.device))].sort((a, b) => compareDevices(ranks, a, b))
  const latestByDevice = allDevices.map((d) => statements.filter((s) => s.device === d).at(-1)!)
  for (const row of VITALS) {
    const line = reader.expectPrefix(`- ${row.vital} (${row.label}, ${row.unit}): `, `Monitor channel line for ${row.vital}`)
    if (statements.length === 0) {
      if (line !== 'no device statement') fail(path, `expected "no device statement" for ${row.vital}, got ${JSON.stringify(line)}`)
    } else {
      const sourcedLatest = latestByDevice.filter((s) => s.channels[row.vital] === 'sourced').map((s) => s.device)
      const expected = sourcedLatest.length === 0 ? 'no source' : `sourced (${sourcedLatest.map(encodeField).join(', ')})`
      if (line !== expected) fail(path, `expected Monitor channels ${JSON.stringify(expected)} for ${row.vital}, got ${JSON.stringify(line)}`)
    }
  }
  reader.expectEnd()

  if (!isPatientId(patient)) fail(path, `invalid patient id: ${JSON.stringify(patient)}`)
  if (!isWallTime(anchorNum)) fail(path, `invalid anchor wall time: ${anchorNum}`)
  const run: RunView = { specId, patient, start, end, anchor: anchorNum }
  return { run, now }
}

export function parseTree(files: ReadonlyMap<string, string>): ReadModel {
  const indexContent = files.get('index.txt')
  if (indexContent === undefined) throw new Error('missing index.txt')
  const statementsContent = files.get('monitor/statements.txt')
  if (statementsContent === undefined) throw new Error('missing monitor/statements.txt')

  const slugToVital = new Map<string, ChartVitalRow>(VITALS.map((row) => [vitalSlug(row.vital), row]))
  const expectedStatic = new Set<string>(['index.txt', 'monitor/statements.txt'])
  for (const row of VITALS) expectedStatic.add(`monitor/${vitalSlug(row.vital)}/status.txt`)

  const entryPaths: { readonly path: string; readonly kind: EntryKind }[] = []
  const minutePaths = new Map<Vital, { readonly path: string; readonly slug: string; readonly minute: PatientTime }[]>()
  for (const row of VITALS) minutePaths.set(row.vital, [])

  for (const path of files.keys()) {
    if (expectedStatic.has(path)) continue
    if (path.startsWith('entries/')) {
      const match = /^entries\/([^/]+)\/([^/]+)\.txt$/.exec(path)
      if (match === null) throw new Error(`unexpected file in tree: ${path}`)
      const kind = match[1]!
      if (!isEntryKind(kind)) throw new Error(`unexpected entry kind folder in tree: ${path}`)
      entryPaths.push({ path, kind })
      continue
    }
    if (path.startsWith('monitor/')) {
      const match = /^monitor\/([^/]+)\/([^/]+)\.txt$/.exec(path)
      if (match === null) throw new Error(`unexpected file in tree: ${path}`)
      const vSlug = match[1]!
      const fileStem = match[2]!
      const row = slugToVital.get(vSlug)
      if (row === undefined) throw new Error(`unexpected monitor folder in tree: ${path}`)
      if (fileStem === 'status') continue
      const minute = parseMinuteSlug(fileStem, path)
      minutePaths.get(row.vital)!.push({ path, slug: fileStem, minute })
      continue
    }
    throw new Error(`unexpected file in tree: ${path}`)
  }

  const indexReader = new LineReader(indexContent, 'index.txt')
  indexReader.expect('Chart index')
  const indexPatient = decodeField(indexReader.expectPrefix('Patient: ', 'Patient'), 'index.txt', 'Patient')

  const statements = parseStatementsFile(statementsContent)
  const ranks = deviceRanks(statements)

  const seenEntryIds = new Set<string>()
  const parsedEntries: ParsedEntry[] = []
  for (const { path, kind } of entryPaths) {
    const parsedEntry = parseEntryFile(path, files.get(path)!, kind, indexPatient)
    if (seenEntryIds.has(parsedEntry.entry)) {
      throw new Error(`duplicate entry id across entry files: ${parsedEntry.entry}`)
    }
    seenEntryIds.add(parsedEntry.entry)
    parsedEntries.push(parsedEntry)
  }
  parsedEntries.sort(compareEntries)

  const allMissing: MissingSpan[] = []
  const allReadings: ReadingView[] = []

  for (const row of VITALS) {
    const statusPath = `monitor/${vitalSlug(row.vital)}/status.txt`
    const statusContent = files.get(statusPath)
    if (statusContent === undefined) throw new Error(`missing ${statusPath}`)
    const status = parseVitalStatusFile(statusPath, statusContent, row, statements, ranks)
    allMissing.push(...status.spans)

    const actualMinuteFiles = minutePaths.get(row.vital)!
    const actualBySlug = new Map(actualMinuteFiles.map((m) => [m.slug, m]))
    const expectedMinuteSet = new Set<string>()
    for (const m of status.minuteSummaries) expectedMinuteSet.add(m.slug)

    for (const m of actualMinuteFiles) {
      if (!expectedMinuteSet.has(m.slug)) {
        throw new Error(`${m.path}: minute file not listed in ${statusPath}`)
      }
    }

    let totalVitalReadings = 0
    for (const summary of status.minuteSummaries) {
      const found = actualBySlug.get(summary.slug)
      if (found === undefined) {
        throw new Error(`${statusPath}: listed minute file monitor/${vitalSlug(row.vital)}/${summary.slug}.txt is missing`)
      }
      const minuteReadings = parseMinuteFile(
        found.path,
        files.get(found.path)!,
        row,
        found.minute,
        statements,
        ranks,
        status.spans,
      )
      if (minuteReadings.length !== summary.readings) {
        throw new Error(`${found.path}: reading count ${minuteReadings.length} disagrees with ${statusPath} (${summary.readings})`)
      }
      const minEnd = minuteEnd(found.minute)
      const minuteMissing = status.spans
        .filter((s) => floorTo(s.from, MINUTE) <= found.minute && found.minute <= floorTo(s.through, MINUTE))
        .reduce((sum, s) => sum + countMissingSeconds(later(s.from, found.minute), earlier(s.through, minEnd)), 0)
      if (minuteMissing !== summary.missingSeconds) {
        throw new Error(`${found.path}: missing seconds ${minuteMissing} disagrees with ${statusPath} (${summary.missingSeconds})`)
      }
      totalVitalReadings += minuteReadings.length
      allReadings.push(...minuteReadings)
    }

    if (totalVitalReadings !== status.readingsCount) {
      throw new Error(`${statusPath}: total readings ${status.readingsCount} disagrees with minute files (${totalVitalReadings})`)
    }

    for (const span of status.spans) {
      const startMin = floorTo(span.from, MINUTE)
      const endMin = floorTo(span.through, MINUTE)
      for (let m = startMin; m <= endMin; m = add(m, MINUTE)) {
        const slug = minuteSlug(m)
        if (!expectedMinuteSet.has(slug)) {
          throw new Error(`${statusPath}: missing minute file ${slug}.txt for missing span`)
        }
      }
    }
  }

  allReadings.sort(compareReadings)
  allMissing.sort((a, b) => compareMissing(ranks, a, b))

  const { run, now } = parseIndexAndVerify(indexContent, parsedEntries, allReadings, statements, allMissing, ranks)

  const rawModel = {
    run,
    now,
    entries: parsedEntries.map(({ path: _path, ...rest }) => rest),
    readings: allReadings,
    statements,
    missing: allMissing,
  }
  const validated = parseReadModel(rawModel)
  if (!validated.ok) throw new Error(`reconstructed read model failed validation: ${validated.reason}`)
  return validated.value
}
