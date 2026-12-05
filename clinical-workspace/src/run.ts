import type { Absence, Observation, ObservedValue } from './observation.ts'
import { earlier, floorTo, isPatientTime, type PatientTime, SECOND } from './time.ts'

export type ChannelStatistic = 'sample' | 'sample_mean' | 'time_mean'

export type LensChannel = {
  readonly row: string
  readonly windowNs: number
  readonly statistic: ChannelStatistic
  readonly unit: string | null
  readonly method: string | null
}

export type Run = {
  readonly specId: string
  readonly packet: string
  readonly start: PatientTime
  readonly end: PatientTime
  readonly channels: readonly string[]
  readonly lens: readonly LensChannel[]
  readonly periodNs: number
  readonly observations: readonly Observation[]
}

export type Decoded = { readonly kind: 'decoded'; readonly run: Run } | { readonly kind: 'refused'; readonly reason: string }

export type RunFiles = {
  readonly lens: Uint8Array
  readonly catalogue: string
  readonly summary: string
  readonly lensMetadata?: string
}

const MAGIC = [0x93, 0x4e, 0x55, 0x4d, 0x50, 0x59, 0x01, 0x00]
const HEADER = /^\{'descr': '<u8', 'fortran_order': False, 'shape': \((\d+), 6\), \}$/
const COLUMNS = 6
const ABSENCES: Readonly<Record<string, Absence>> = { '1': 'not collected', '2': 'pending', '3': 'invalid signal' }
const STATISTICS: readonly ChannelStatistic[] = ['sample', 'sample_mean', 'time_mean']

class Malformed extends Error {}

const refuse: (reason: string) => never = (reason) => {
  throw new Malformed(reason)
}

const safe = (value: bigint, what: string): number =>
  value <= BigInt(Number.MAX_SAFE_INTEGER) ? Number(value) : refuse(`${what} ${value} is past the safe integer range`)

const positiveNs = (text: unknown, what: string): number => {
  if (typeof text !== 'string' || !/^\d+$/.test(text)) refuse(`${what} is not a nanosecond count`)
  const ns = safe(BigInt(text), what)
  return ns > 0 ? ns : refuse(`${what} must be positive`)
}

function time(value: bigint, what: string): PatientTime {
  const nanoseconds = safe(value, what)
  return isPatientTime(nanoseconds) ? nanoseconds : refuse(`${what} ${value} is not a patient time`)
}

function float(bits: bigint): number {
  const view = new DataView(new ArrayBuffer(8))
  view.setBigUint64(0, bits, true)
  return view.getFloat64(0, true)
}

type CatalogueChannel = { readonly row: string; readonly windowNs: number }

function catalogueChannels(catalogue: string): CatalogueChannel[] {
  const lines = catalogue.split('\n')
  if (lines[0] !== 'gp-catalogue 1') refuse('the catalogue does not start with gp-catalogue 1')
  const rows = lines.filter((line) => line.startsWith('lens ')).map((line) => {
    const match = /^lens (.+) (\d+)$/.exec(line)
    if (!match?.[1] || !match[2]) refuse(`the catalogue line "${line}" is not lens <row> <window_ns>`)
    return { row: match[1], windowNs: positiveNs(match[2], 'a catalogue lens window') }
  })
  return rows.length > 0 ? rows : refuse('the catalogue names no lens channel')
}

function parseLensMetadata(raw: string, specId: string, expected: readonly CatalogueChannel[]): { readonly lens: readonly LensChannel[]; readonly periodNs: number } {
  let parsed: unknown
  try {
    parsed = JSON.parse(raw)
  } catch {
    refuse('lens.json is not valid JSON')
  }
  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) refuse('lens.json is not an object')
  const json = parsed as Readonly<Record<string, unknown>>
  if (json['version'] !== 1) refuse('lens.json version must be 1')
  if (json['spec_id'] !== specId) refuse('lens.json spec_id does not match summary.txt')
  if (typeof json['lens'] !== 'string' || json['lens'].length === 0) refuse('lens.json names no lens')
  const periodNs = positiveNs(json['period_ns'], 'lens.json period_ns')
  const list = json['channels']
  if (!Array.isArray(list) || list.length !== expected.length) refuse('lens.json channels do not match the catalogue')
  const lens = list.map((item, index): LensChannel => {
    if (typeof item !== 'object' || item === null || Array.isArray(item)) refuse(`lens.json channel ${index} is not an object`)
    const ch = item as Readonly<Record<string, unknown>>
    const cat = expected[index]!
    if (ch['channel'] !== index) refuse(`lens.json channel ${index} has wrong index`)
    if (ch['row'] !== cat.row) refuse(`lens.json channel ${index} row does not match the catalogue`)
    const windowNs = positiveNs(ch['window_ns'], `lens.json channel ${index} window_ns`)
    if (windowNs !== cat.windowNs) refuse(`lens.json channel ${index} window_ns does not match the catalogue`)
    const stat = ch['statistic']
    if (typeof stat !== 'string' || !STATISTICS.includes(stat as ChannelStatistic)) refuse(`lens.json channel ${index} has unknown statistic`)
    const unit = ch['unit']
    if (unit !== null && (typeof unit !== 'string' || unit.length === 0)) refuse(`lens.json channel ${index} has invalid unit`)
    const method = ch['method']
    if (typeof method !== 'string' || method.length === 0) refuse(`lens.json channel ${index} has invalid method`)
    return { row: cat.row, windowNs, statistic: stat as ChannelStatistic, unit, method }
  })
  return { lens, periodNs }
}

function summary(text: string): Map<string, string> {
  const values = new Map<string, string>()
  for (const line of text.split('\n')) {
    const space = line.indexOf(' ')
    if (space > 0) values.set(line.slice(0, space), line.slice(space + 1))
  }
  if (values.get('capture_version') !== '2') refuse('the summary is not capture version 2')
  for (const key of ['spec_id', 'packet']) if (!values.get(key)) refuse(`the summary has no ${key}`)
  if (!/^\d+$/.test(values.get('end_time_ns') ?? '')) refuse('the summary has no end_time_ns in nanoseconds')
  return values
}

function value(tag: bigint, hi: bigint, lo: bigint): ObservedValue {
  if (tag === 0n) {
    const number = float(hi)
    return Number.isFinite(number) ? { kind: 'present', value: number } : refuse('a present value is not finite')
  }
  const absence = ABSENCES[String(tag)] ?? refuse(`tag ${tag} names no observed value`)
  return hi === 0n && lo === 0n ? { kind: absence } : refuse(`an absence (${absence}) carries value bits`)
}

function observations(lens: Uint8Array, channelCount: number): Observation[] {
  if (lens.length < 10 || MAGIC.some((byte, i) => lens[i] !== byte)) refuse('the lens is not an NPY 1.0 file')
  const view = new DataView(lens.buffer, lens.byteOffset, lens.byteLength)
  const headerLength = view.getUint16(8, true)
  const header = new TextDecoder('latin1').decode(lens.subarray(10, 10 + headerLength)).trimEnd()
  const shape = HEADER.exec(header) ?? refuse(`the lens header ${header} is not little-endian u64 rows of six`)
  const rows = Number(shape[1])
  const start = 10 + headerLength
  if (lens.length !== start + rows * COLUMNS * 8) refuse(`the lens holds ${lens.length - start} data bytes, not ${rows} rows`)
  const word = (row: number, column: number) => view.getBigUint64(start + (row * COLUMNS + column) * 8, true)
  return Array.from({ length: rows }, (_, row) => {
    const channel = safe(word(row, 0), 'a channel')
    if (channel >= channelCount) refuse(`row ${row} names channel ${channel} of ${channelCount}`)
    const collected = time(word(row, 1), 'a collected time')
    const available = time(word(row, 2), 'an available time')
    if (available < collected) refuse(`row ${row} is available before it is collected`)
    return { channel, collected, available, value: value(word(row, 3), word(row, 4), word(row, 5)) }
  })
}

export function decodeRun(files: RunFiles): Decoded {
  try {
    const cat = catalogueChannels(files.catalogue)
    const values = summary(files.summary)
    const specId = values.get('spec_id')!
    const meta =
      files.lensMetadata !== undefined
        ? parseLensMetadata(files.lensMetadata, specId, cat)
        : {
            lens: cat.map((c): LensChannel => ({
              row: c.row,
              windowNs: c.windowNs,
              statistic: c.windowNs >= SECOND ? 'time_mean' : 'sample',
              unit: null,
              method: null,
            })),
            periodNs: Math.min(...cat.map((c) => c.windowNs)),
          }
    const [first, ...rest] = observations(files.lens, cat.length)
    if (first === undefined) return refuse('the lens holds no rows')
    const read = [first, ...rest]
    const endTime = time(BigInt(values.get('end_time_ns')!), 'the end time')
    const start = rest.reduce((soonest, o) => earlier(soonest, o.collected), first.collected)
    const end = floorTo(endTime, SECOND)
    if (read.some((o) => o.available > endTime)) refuse('a lens row is available after the run ends')
    if (end < start) refuse('the run ends before its first lens row')
    return {
      kind: 'decoded',
      run: {
        specId,
        packet: values.get('packet')!,
        start,
        end,
        channels: cat.map((c) => c.row),
        lens: meta.lens,
        periodNs: meta.periodNs,
        observations: read,
      },
    }
  } catch (error) {
    if (error instanceof Malformed) return { kind: 'refused', reason: error.message }
    throw error
  }
}

const givenOutAt = (o: Observation): PatientTime => (o.value.kind === 'pending' ? o.collected : o.available)

const sortedCache = new WeakMap<readonly Observation[], boolean>()

function isSortedByRelease(list: readonly Observation[]): boolean {
  const cached = sortedCache.get(list)
  if (cached !== undefined) return cached
  let sorted = true
  for (let i = 1; i < list.length; i += 1) {
    if (givenOutAt(list[i]!) < givenOutAt(list[i - 1]!)) {
      sorted = false
      break
    }
  }
  sortedCache.set(list, sorted)
  return sorted
}

function upperBound(list: readonly Observation[], limit: PatientTime): number {
  let lo = 0
  let hi = list.length
  while (lo < hi) {
    const mid = (lo + hi) >>> 1
    if (givenOutAt(list[mid]!) <= limit) lo = mid + 1
    else hi = mid
  }
  return lo
}

export function availableBetween(run: Run, after: PatientTime | undefined, through: PatientTime): readonly Observation[] {
  const list = run.observations
  if (!isSortedByRelease(list)) {
    return list.filter((o) => (after === undefined || givenOutAt(o) > after) && givenOutAt(o) <= through)
  }
  const start = after === undefined ? 0 : upperBound(list, after)
  const end = upperBound(list, through)
  return end <= start ? [] : list.slice(start, end)
}
