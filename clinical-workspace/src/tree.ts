import { type EntryVersion, type EntryView, type MissingSpan, type ReadModel, type ReadingView, type StatementView } from './chart-api.ts'
import { type DeviceId } from './device.ts'
import {
  add,
  earlier,
  floorTo,
  formatDuration,
  isPatientTime,
  later,
  MINUTE,
  type PatientTime,
  SECOND,
  seconds,
  since,
} from './time.ts'
import { VITALS, type Vital } from './vitals.ts'

type VitalsTableRow = (typeof VITALS)[number]

const vitalTable = new Map<Vital, VitalsTableRow>(VITALS.map((row) => [row.vital, row]))
const vitalIndex = new Map<Vital, number>(VITALS.map((row, index) => [row.vital, index]))

export function compareUtf8(a: string, b: string): number {
  if (a === b) return 0
  let i = 0
  let j = 0
  while (i < a.length && j < b.length) {
    const ca = a.codePointAt(i)
    const cb = b.codePointAt(j)
    if (ca === undefined || cb === undefined) break
    if (ca !== cb) return ca < cb ? -1 : 1
    i += ca > 0xffff ? 2 : 1
    j += cb > 0xffff ? 2 : 1
  }
  return i < a.length ? 1 : j < b.length ? -1 : 0
}

export function formatExactTime(t: PatientTime): string {
  const wholeSec = Math.floor(t / 1_000_000_000)
  const remNs = t % 1_000_000_000
  const h = String(Math.floor(wholeSec / 3600)).padStart(2, '0')
  const m = String(Math.floor(wholeSec / 60) % 60).padStart(2, '0')
  const s = String(wholeSec % 60).padStart(2, '0')
  return remNs === 0 ? `${h}:${m}:${s}` : `${h}:${m}:${s}.${String(remNs).padStart(9, '0')}`
}

export function exactNumber(n: number): string {
  return Object.is(n, -0) ? '0' : String(n)
}

export function encodeField(s: string): string {
  if (s.length > 0 && !/[\r\n|]/.test(s) && !s.startsWith('"') && s.trim() === s) return s
  return JSON.stringify(s).replaceAll('|', '\\u007c')
}

export function formatLateness(laterTime: PatientTime, earlierTime: PatientTime): string {
  const diff = since(laterTime, earlierTime)
  if (diff <= 0) return 'on time'
  const rem = diff % 1_000_000_000
  if (rem === 0) return `late by ${formatDuration(diff)}`
  if (diff < 1_000_000_000) return `late by ${diff} ns`
  return `late by ${formatDuration(seconds(Math.floor(diff / 1_000_000_000)))} ${rem} ns`
}

const isUnreservedPathByte = (b: number): boolean =>
  (b >= 0x41 && b <= 0x5a) || (b >= 0x61 && b <= 0x7a) || (b >= 0x30 && b <= 0x39) || b === 0x2d || b === 0x2e || b === 0x5f

function safePathSegment(id: string): string {
  if (/^[A-Za-z0-9._-]+$/.test(id) && !id.startsWith('.')) return id
  const bytes = new TextEncoder().encode(id)
  let out = ''
  for (const [i, b] of bytes.entries()) {
    if (isUnreservedPathByte(b) && !(i === 0 && b === 0x2e)) {
      out += String.fromCharCode(b)
    } else {
      out += `%${b.toString(16).toUpperCase().padStart(2, '0')}`
    }
  }
  return out
}

export function entryPath(entry: Pick<EntryView, 'kind' | 'entry'>): string {
  return `entries/${entry.kind}/${safePathSegment(entry.entry)}.txt`
}

const vitalSlug = (vital: Vital): string => vital.replaceAll(' ', '-')

function minuteParts(minute: PatientTime): { readonly hours: string; readonly minutes: string } {
  const wholeMin = Math.floor(minute / 60_000_000_000)
  return {
    hours: String(Math.floor(wholeMin / 60)).padStart(2, '0'),
    minutes: String(wholeMin % 60).padStart(2, '0'),
  }
}

const minuteSlug = (minute: PatientTime): string => {
  const { hours, minutes } = minuteParts(minute)
  return `${hours}-${minutes}`
}

const minuteLabel = (minute: PatientTime): string => {
  const { hours, minutes } = minuteParts(minute)
  return `${hours}:${minutes}`
}

const spanSeconds = (from: PatientTime, through: PatientTime): number => Math.floor((through - from) / 1_000_000_000) + 1

const isLateReading = (r: ReadingView): boolean => floorTo(r.arrived, SECOND) > floorTo(r.available, SECOND)
const readingLateness = (r: ReadingView): string => (isLateReading(r) ? formatLateness(r.arrived, r.available) : 'on time')

function minuteEnd(minute: PatientTime): PatientTime {
  const end = add(minute, MINUTE) - 1
  if (!isPatientTime(end)) throw new RangeError(`${end} ns is not a patient time`)
  return end
}

function compareDevices(a: DeviceId, b: DeviceId, deviceRank: ReadonlyMap<DeviceId, number>): number {
  const ra = deviceRank.get(a)
  const rb = deviceRank.get(b)
  if (ra !== undefined && rb !== undefined) return ra - rb
  if (ra !== undefined) return -1
  if (rb !== undefined) return 1
  return compareUtf8(a, b)
}

function versionContentLines(version: EntryVersion): readonly string[] {
  switch (version.kind) {
    case 'vital': {
      const row = vitalTable.get(version.content.vital)
      if (row === undefined) throw new Error(`vital ${version.content.vital} is not in the vitals table`)
      return [`Vital: ${version.content.vital} (${row.label}, ${row.unit})`, `Value: ${exactNumber(version.content.value)} ${row.unit}`]
    }
    case 'note':
      return ['Text:', ...version.content.text.split('\n').map((line) => `| ${line}`)]
  }
}

function versionBlockLines(header: string, version: EntryVersion): readonly string[] {
  return [
    header,
    `Author: ${encodeField(version.author.name)}`,
    `Author id: ${encodeField(version.author.id)}`,
    `Discipline: ${version.author.discipline}`,
    `Care time: ${formatExactTime(version.care)}`,
    `Charted time: ${formatExactTime(version.charted)} (${formatLateness(version.charted, version.care)})`,
    ...versionContentLines(version),
  ]
}

function formatEntryFile(entry: EntryView): string {
  const lines: string[] = [
    `Entry: ${encodeField(entry.entry)}`,
    `Kind: ${entry.kind}`,
    `Patient: ${encodeField(entry.patient)}`,
    `Versions: ${entry.versions}`,
    '',
    ...versionBlockLines(`Current version (version ${entry.number} of ${entry.versions})`, entry),
    '',
  ]
  const earlierSorted = [...entry.earlier].sort((a, b) => a.number - b.number)
  if (earlierSorted.length === 0) {
    lines.push('Earlier versions: none')
  } else {
    lines.push('Earlier versions')
    for (const v of earlierSorted) {
      lines.push('', ...versionBlockLines(`Version ${v.number}`, v))
    }
  }
  return `${lines.join('\n')}\n`
}

function formatStatementsFile(statements: readonly StatementView[]): string {
  const lines: string[] = ['Device channel statements', `Count: ${statements.length}`, '']
  if (statements.length === 0) {
    lines.push('None.')
  } else {
    for (const s of statements) {
      const channels = VITALS.map((row) => `${row.vital}: ${s.channels[row.vital]}`).join(' | ')
      lines.push(
        `- at: ${formatExactTime(s.at)} | arrived: ${formatExactTime(s.arrived)} | device: ${encodeField(s.device)} | boot: ${encodeField(s.boot)} | sequence: ${s.sequence} | ${channels}`,
      )
    }
  }
  return `${lines.join('\n')}\n`
}

type ClippedSpan = {
  readonly span: MissingSpan
  readonly clippedFrom: PatientTime
  readonly clippedThrough: PatientTime
  readonly count: number
}

function formatVitalMinuteFile(
  row: VitalsTableRow,
  minute: PatientTime,
  rankedDevices: readonly DeviceId[],
  statementsByDevice: ReadonlyMap<DeviceId, readonly StatementView[]>,
  clippedSpans: readonly ClippedSpan[],
  minuteReadings: readonly ReadingView[],
): string {
  const end = minuteEnd(minute)
  const nextMinute = add(minute, MINUTE)
  const lines: string[] = [
    `Vital: ${row.vital} (${row.label}, ${row.unit})`,
    `Minute: ${minuteLabel(minute)}`,
    '',
    'Channel status',
  ]
  const statusLines: string[] = []
  for (const device of rankedDevices) {
    const devStmts = statementsByDevice.get(device) ?? []
    if (!devStmts.some((s) => s.at <= end)) continue
    const beforeOrAtStart = devStmts.filter((s) => s.at <= minute).at(-1)
    const during = devStmts.filter((s) => minute < s.at && s.at < nextMinute)
    const inEffect = beforeOrAtStart !== undefined ? [beforeOrAtStart, ...during] : during
    for (const s of inEffect) {
      statusLines.push(`- ${encodeField(s.device)}: ${s.channels[row.vital]} (from ${formatExactTime(s.at)})`)
    }
  }
  lines.push(...(statusLines.length > 0 ? statusLines : ['No device statement in effect.']), '', 'Missing in this minute')
  if (clippedSpans.length === 0) {
    lines.push('None.')
  } else {
    for (const { span, clippedFrom, clippedThrough, count } of clippedSpans) {
      lines.push(
        `- device: ${encodeField(span.device)} | ${formatExactTime(clippedFrom)} through ${formatExactTime(clippedThrough)} (${count} s missing; full span ${formatExactTime(span.from)} through ${formatExactTime(span.through)})`,
      )
    }
  }
  lines.push('', 'Readings')
  if (minuteReadings.length === 0) {
    lines.push('None.')
  } else {
    for (const r of minuteReadings) {
      const valueText = r.value.kind === 'present' ? `${exactNumber(r.value.value)} ${row.unit}` : `absent (${r.value.reason})`
      lines.push(
        `- ${formatExactTime(r.collected)} | value: ${valueText} | available: ${formatExactTime(r.available)} | arrived: ${formatExactTime(r.arrived)} (${readingLateness(r)}) | device: ${encodeField(r.device)} | boot: ${encodeField(r.boot)} | sequence: ${r.sequence}`,
      )
    }
  }
  return `${lines.join('\n')}\n`
}

type MinuteSummary = {
  readonly slug: string
  readonly readingsCount: number
  readonly missingCount: number
}

function formatVitalStatusFile(
  row: VitalsTableRow,
  vitalReadings: readonly ReadingView[],
  vitalMissing: readonly MissingSpan[],
  rankedDevices: readonly DeviceId[],
  latestByDevice: ReadonlyMap<DeviceId, StatementView>,
  minuteSummaries: readonly MinuteSummary[],
): string {
  const totalMissing = vitalMissing.reduce((sum, span) => sum + spanSeconds(span.from, span.through), 0)
  const lines: string[] = [
    `Vital: ${row.vital} (${row.label}, ${row.unit})`,
    `Readings: ${vitalReadings.length}`,
    `Missing seconds: ${totalMissing}`,
    '',
    'Channel status',
  ]
  if (rankedDevices.length === 0) {
    lines.push('No device has made a channel statement.')
  } else {
    for (const device of rankedDevices) {
      const latest = latestByDevice.get(device)
      if (latest === undefined) continue
      lines.push(
        `- ${encodeField(latest.device)}: ${latest.channels[row.vital]} at ${formatExactTime(latest.at)} (boot: ${encodeField(latest.boot)}, sequence: ${latest.sequence})`,
      )
    }
  }
  lines.push('', 'Missing spans')
  if (vitalMissing.length === 0) {
    lines.push('None.')
  } else {
    for (const span of vitalMissing) {
      lines.push(
        `- device: ${encodeField(span.device)} | from: ${formatExactTime(span.from)} | through: ${formatExactTime(span.through)} | missing: ${spanSeconds(span.from, span.through)} s`,
      )
    }
  }
  lines.push('', 'Minute files')
  if (minuteSummaries.length === 0) {
    lines.push('None.')
  } else {
    for (const summary of minuteSummaries) {
      lines.push(`- ${summary.slug}.txt (${summary.readingsCount} readings, ${summary.missingCount} missing s)`)
    }
  }
  return `${lines.join('\n')}\n`
}

function formatIndexFile(
  model: ReadModel,
  entries: readonly EntryView[],
  readings: readonly ReadingView[],
  missing: readonly MissingSpan[],
  deviceRank: ReadonlyMap<DeviceId, number>,
  rankedDevices: readonly DeviceId[],
  latestByDevice: ReadonlyMap<DeviceId, StatementView>,
): string {
  const vitalCount = entries.filter((e) => e.kind === 'vital').length
  const noteCount = entries.filter((e) => e.kind === 'note').length
  const lines: string[] = [
    'Chart index',
    `Patient: ${encodeField(model.run.patient)}`,
    'Synthetic: yes (recorded run)',
    `Run spec: ${encodeField(model.run.specId)}`,
    `Run start: ${formatExactTime(model.run.start)}`,
    `Run end: ${formatExactTime(model.run.end)}`,
    `Run anchor: ${model.run.anchor} ms`,
    `Patient time now: ${formatExactTime(model.now)}`,
    '',
    'Folders',
    `- entries/vital/: clinician-charted vital entries (${vitalCount} entries)`,
    `- entries/note/: clinician-charted free-text notes (${noteCount} entries)`,
    '- monitor/: bedside device channel statements (monitor/statements.txt) and readings by vital and minute (separate from chart entries)',
    '',
    'Entries by kind',
    `- vital: ${vitalCount}`,
    `- note: ${noteCount}`,
    `- total: ${vitalCount + noteCount}`,
    '',
    'Late chart entries',
  ]

  const lateEntryLines: string[] = []
  for (const entry of entries) {
    const path = entryPath(entry)
    const versions: readonly EntryVersion[] = [...[...entry.earlier].sort((a, b) => a.number - b.number), entry]
    for (const v of versions) {
      if (v.charted <= v.care) continue
      const which = v.number === entry.number ? 'current' : 'earlier'
      lateEntryLines.push(
        `- ${path} | ${entry.kind} | version ${v.number} of ${entry.versions} (${which}) | author: ${encodeField(v.author.name)} | care: ${formatExactTime(v.care)} | charted: ${formatExactTime(v.charted)} | ${formatLateness(v.charted, v.care)}`,
      )
    }
  }
  lines.push(...(lateEntryLines.length > 0 ? lateEntryLines : ['None.']), '', 'Amended chart entries')

  const amendedLines: string[] = []
  for (const entry of entries) {
    if (entry.versions <= 1) continue
    amendedLines.push(
      `- ${entryPath(entry)} | ${entry.kind} | ${entry.versions} versions | latest by ${encodeField(entry.author.name)} at ${formatExactTime(entry.charted)}`,
    )
  }
  lines.push(...(amendedLines.length > 0 ? amendedLines : ['None.']), '', 'Late monitor readings')

  const lateReadingLines: string[] = []
  for (const row of VITALS) {
    const byDevice = new Map<DeviceId, ReadingView[]>()
    for (const r of readings) {
      if (r.vital !== row.vital || !isLateReading(r)) continue
      const group = byDevice.get(r.device)
      if (group === undefined) byDevice.set(r.device, [r])
      else group.push(r)
    }
    const devices = [...byDevice.keys()].sort((a, b) => compareDevices(a, b, deviceRank))
    for (const device of devices) {
      const group = byDevice.get(device)
      if (group === undefined || group.length === 0) continue
      const first = group[0]
      const last = group[group.length - 1]
      if (first === undefined || last === undefined) continue
      lateReadingLines.push(
        `- ${row.vital} | device: ${encodeField(device)} | ${group.length} late readings (${formatExactTime(first.collected)} through ${formatExactTime(last.collected)})`,
      )
    }
  }
  lines.push(...(lateReadingLines.length > 0 ? lateReadingLines : ['None.']), '', 'Missing monitor seconds')

  if (missing.length === 0) {
    lines.push('None.')
  } else {
    for (const span of missing) {
      lines.push(
        `- ${span.vital} | device: ${encodeField(span.device)} | ${formatExactTime(span.from)} through ${formatExactTime(span.through)} (${spanSeconds(span.from, span.through)} s missing)`,
      )
    }
  }

  lines.push('', 'Monitor channels')
  for (const row of VITALS) {
    if (rankedDevices.length === 0) {
      lines.push(`- ${row.vital} (${row.label}, ${row.unit}): no device statement`)
    } else {
      const sourcedDevices = rankedDevices.filter((d) => latestByDevice.get(d)?.channels[row.vital] === 'sourced')
      const status = sourcedDevices.length > 0 ? `sourced (${sourcedDevices.map(encodeField).join(', ')})` : 'no source'
      lines.push(`- ${row.vital} (${row.label}, ${row.unit}): ${status}`)
    }
  }
  return `${lines.join('\n')}\n`
}

export function tree(model: ReadModel): ReadonlyMap<string, string> {
  const entries = [...model.entries].sort((a, b) => a.care - b.care || a.charted - b.charted || compareUtf8(a.entry, b.entry))
  const readings = [...model.readings].sort(
    (a, b) =>
      a.collected - b.collected ||
      a.arrived - b.arrived ||
      compareUtf8(a.device, b.device) ||
      compareUtf8(a.boot, b.boot) ||
      a.sequence - b.sequence,
  )
  const statements = [...model.statements].sort(
    (a, b) =>
      a.at - b.at ||
      a.arrived - b.arrived ||
      compareUtf8(a.device, b.device) ||
      compareUtf8(a.boot, b.boot) ||
      a.sequence - b.sequence,
  )

  const deviceRank = new Map<DeviceId, number>()
  const latestByDevice = new Map<DeviceId, StatementView>()
  const statementsByDevice = new Map<DeviceId, StatementView[]>()
  for (const s of statements) {
    if (!deviceRank.has(s.device)) deviceRank.set(s.device, deviceRank.size)
    latestByDevice.set(s.device, s)
    const list = statementsByDevice.get(s.device)
    if (list === undefined) statementsByDevice.set(s.device, [s])
    else list.push(s)
  }
  const rankedDevices = [...deviceRank.keys()]

  const missing = [...model.missing].sort(
    (a, b) =>
      compareDevices(a.device, b.device, deviceRank) ||
      (vitalIndex.get(a.vital) ?? VITALS.length) - (vitalIndex.get(b.vital) ?? VITALS.length) ||
      a.from - b.from ||
      a.through - b.through,
  )

  const rawFiles = new Map<string, string>()
  const putFile = (path: string, content: string) => {
    if (rawFiles.has(path)) throw new Error(`duplicate path in chart tree: ${path}`)
    rawFiles.set(path, content)
  }

  putFile('index.txt', formatIndexFile(model, entries, readings, missing, deviceRank, rankedDevices, latestByDevice))

  for (const entry of entries) {
    putFile(entryPath(entry), formatEntryFile(entry))
  }

  putFile('monitor/statements.txt', formatStatementsFile(statements))

  for (const row of VITALS) {
    const slug = vitalSlug(row.vital)
    const vitalReadings = readings.filter((r) => r.vital === row.vital)
    const vitalMissing = missing.filter((span) => span.vital === row.vital)

    const minuteSet = new Set<PatientTime>()
    for (const r of vitalReadings) minuteSet.add(floorTo(r.collected, MINUTE))
    for (const span of vitalMissing) {
      const startMin = floorTo(span.from, MINUTE)
      const endMin = floorTo(span.through, MINUTE)
      for (let m = startMin; m <= endMin; ) {
        minuteSet.add(m)
        if (m === endMin) break
        m = add(m, MINUTE)
      }
    }
    const minutes = [...minuteSet].sort((a, b) => a - b)

    const minuteSummaries: MinuteSummary[] = []
    for (const minute of minutes) {
      const mSlug = minuteSlug(minute)
      const end = minuteEnd(minute)
      const minuteReadings = vitalReadings.filter((r) => floorTo(r.collected, MINUTE) === minute)
      const clippedSpans: ClippedSpan[] = []
      let missingCount = 0
      for (const span of vitalMissing) {
        const clippedFrom = later(span.from, minute)
        const clippedThrough = earlier(span.through, end)
        if (clippedThrough < clippedFrom) continue
        const count = spanSeconds(clippedFrom, clippedThrough)
        clippedSpans.push({ span, clippedFrom, clippedThrough, count })
        missingCount += count
      }
      minuteSummaries.push({ slug: mSlug, readingsCount: minuteReadings.length, missingCount })
      putFile(
        `monitor/${slug}/${mSlug}.txt`,
        formatVitalMinuteFile(row, minute, rankedDevices, statementsByDevice, clippedSpans, minuteReadings),
      )
    }

    putFile(
      `monitor/${slug}/status.txt`,
      formatVitalStatusFile(row, vitalReadings, vitalMissing, rankedDevices, latestByDevice, minuteSummaries),
    )
  }

  return new Map([...rawFiles.entries()].sort(([a], [b]) => compareUtf8(a, b)))
}
