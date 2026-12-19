import { causalBeliefSnapshots, type BeliefGain, type BeliefSnapshot } from './belief.ts'
import { type EntryVersion, type EntryView, type MissingSpan, type ReadModel, type ReadingView, type StatementView } from './chart-api.ts'
import { ENTRY_KINDS } from './entry-kinds.ts'
import { add, floorTo, formatClock, formatDuration, isPatientTime, later, MINUTE, type PatientTime, SECOND, seconds, since } from './time.ts'
import { VITALS, type Vital } from './vitals.ts'

const NS_PER_S = 1_000_000_000
const KINDS = Object.values(ENTRY_KINDS)
const VITAL_INDEX = new Map<string, number>(VITALS.map((r, i) => [r.vital, i]))

export type Projection = 'full' | 'encounter'

export type DebriefStateFact = {
  readonly channel: string
  readonly value: number
  readonly unit: string
}

export type DebriefStateSnapshot = {
  readonly __brand: 'DebriefStateSnapshot'
  readonly asOf: PatientTime
  readonly seal?: string
  readonly quantities: readonly DebriefStateFact[]
}

export function debriefStateSnapshot(input: {
  readonly asOf: PatientTime
  readonly seal?: string
  readonly quantities: readonly DebriefStateFact[]
}): DebriefStateSnapshot {
  for (const item of input.quantities) {
    if (item.channel.trim() === '') throw new Error('debrief state quantity channel cannot be blank')
    if (!Number.isFinite(item.value)) throw new Error(`debrief state quantity ${item.channel} is not finite`)
    if (item.unit.trim() === '') throw new Error(`debrief state quantity ${item.channel} lacks a unit`)
  }
  return {
    __brand: 'DebriefStateSnapshot',
    asOf: input.asOf,
    ...(input.seal !== undefined ? { seal: input.seal } : {}),
    quantities: [...input.quantities],
  }
}

export function isDebriefStateSnapshot(value: unknown): value is DebriefStateSnapshot {
  return (
    typeof value === 'object' &&
    value !== null &&
    '__brand' in value &&
    value.__brand === 'DebriefStateSnapshot' &&
    'asOf' in value &&
    isPatientTime(value.asOf) &&
    'quantities' in value &&
    Array.isArray(value.quantities)
  )
}

export type TreeOptions = {
  readonly projection?: Projection
  readonly encounter?: boolean
  readonly beliefs?: readonly BeliefSnapshot[]
  readonly debriefState?: DebriefStateSnapshot | null
  readonly allowLiveBelief?: boolean
}

export const plural = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`
export const vitalSlug = (v: Vital): string => v.replaceAll(' ', '-')
const fmtNum = (n: number): string => (Object.is(n, -0) ? '-0' : String(n))
const spanSecs = (from: number, through: number): number => Math.floor((through - from) / NS_PER_S) + 1
const isLateReading = (r: { readonly available: PatientTime; readonly arrived: PatientTime }): boolean =>
  floorTo(r.arrived, SECOND) > floorTo(r.available, SECOND)

export function compareUtf8(a: string, b: string): number {
  if (a === b) return 0
  for (let i = 0, j = 0; i < a.length && j < b.length; ) {
    const ca = a.codePointAt(i)!
    const cb = b.codePointAt(j)!
    if (ca !== cb) return ca < cb ? -1 : 1
    i += ca > 0xffff ? 2 : 1
    j += cb > 0xffff ? 2 : 1
  }
  return a.length < b.length ? -1 : 1
}

const fmtTime = (t: PatientTime): string =>
  t % NS_PER_S === 0 ? formatClock(t) : `${formatClock(t)}.${String(t % NS_PER_S).padStart(9, '0')}`

export const encodeField = (s: string): string =>
  s.length > 0 && !/[\x00-\x1f\x7f\u2028\u2029|]/.test(s) && !s.startsWith('"') && s.trim() === s
    ? s
    : JSON.stringify(s)
        .replaceAll('|', '\\u007c')
        .replaceAll('\x7f', '\\u007f')
        .replaceAll('\u2028', '\\u2028')
        .replaceAll('\u2029', '\\u2029')

function fmtLate(laterTime: PatientTime, earlierTime: PatientTime): string {
  const diff = since(laterTime, earlierTime)
  if (diff <= 0) return 'on time'
  const rem = diff % NS_PER_S
  if (rem === 0) return `late by ${formatDuration(diff)}`
  return diff < NS_PER_S ? `late by ${diff} ns` : `late by ${formatDuration(seconds(Math.floor(diff / NS_PER_S)))} ${rem} ns`
}

const isUnreserved = (b: number) =>
  (b >= 65 && b <= 90) || (b >= 97 && b <= 122) || (b >= 48 && b <= 57) || b === 45 || b === 46 || b === 95

function safeSeg(id: string): string {
  if (/^[A-Za-z0-9._-]+$/.test(id) && !id.startsWith('.')) return id
  return [...new TextEncoder().encode(id)]
    .map((b, i) => (isUnreserved(b) && !(i === 0 && b === 46) ? String.fromCharCode(b) : `%${b.toString(16).toUpperCase().padStart(2, '0')}`))
    .join('')
}

export const entryPath = (e: { readonly kind: string; readonly entry: string }): string => `entries/${e.kind}/${safeSeg(e.entry)}.txt`
export const beliefPath = (snapshot: { readonly askId: string }): string => `belief/${safeSeg(snapshot.askId)}.txt`
export const cmpEntries = (a: EntryView, b: EntryView): number => a.care - b.care || a.charted - b.charted || compareUtf8(a.entry, b.entry)
export const cmpReadings = (a: ReadingView, b: ReadingView): number =>
  a.collected - b.collected || a.arrived - b.arrived || compareUtf8(a.device, b.device) || compareUtf8(a.boot, b.boot) || a.sequence - b.sequence

const minParts = (m: PatientTime): readonly [string, string] => {
  const w = Math.floor(m / (60 * NS_PER_S))
  return [String(Math.floor(w / 60)).padStart(2, '0'), String(w % 60).padStart(2, '0')]
}

const cmpDev = (a: string, b: string, ranks: ReadonlyMap<string, number>) => {
  const ra = ranks.get(a) ?? Infinity
  const rb = ranks.get(b) ?? Infinity
  return ra !== rb ? ra - rb : compareUtf8(a, b)
}

function formatEntryFile(entry: EntryView): string {
  const lines = [
    `Entry: ${encodeField(entry.entry)} | Kind: ${entry.kind} | Patient: ${encodeField(entry.patient)} | Versions: ${entry.versions}`,
    'Provenance: clinician chart entry',
  ]
  for (const v of [entry, ...[...entry.earlier].sort((a, b) => b.number - a.number)] as readonly EntryVersion[]) {
    lines.push(
      '',
      `Version ${v.number}${v.number === entry.number ? ' (current)' : ''} | ${encodeField(v.author.name)} | ${encodeField(v.author.id)} | ${v.author.discipline}`,
      `Care: ${fmtTime(v.care)} | Charted: ${fmtTime(v.charted)} (${fmtLate(v.charted, v.care)})`,
    )
    for (const f of ENTRY_KINDS[v.kind].fields) {
      const val = Reflect.get(v.content, f.name)
      if (f.input === 'multiline') lines.push(`${f.label}:`, ...String(val).split('\n').map((l) => `| ${l}`))
      else if (Array.isArray(f.input)) {
        const opt = f.input.find((o) => o.value === val)!
        lines.push(`${f.label}: ${opt.value} (${opt.label})`)
      } else lines.push(`${f.label}: ${typeof val === 'number' ? fmtNum(val) : encodeField(String(val))}`)
    }
  }
  return `${lines.join('\n')}\n`
}

function formatStatementsFile(statements: readonly StatementView[]): string {
  if (statements.length === 0) return 'Channel statements (0)\nNone.\n'
  const head = [`Channel statements (${statements.length})`, `at | arrived | device | boot | seq | ${VITALS.map((r) => r.vital).join(' | ')}`]
  const rows = statements.map(
    (s) =>
      `${fmtTime(s.at)} | ${fmtTime(s.arrived)} | ${encodeField(s.device)} | ${encodeField(s.boot)} | ${s.sequence} | ${VITALS.map((r) => s.channels[r.vital]).join(' | ')}`,
  )
  return `${[...head, ...rows].join('\n')}\n`
}

function formatMinuteFile(row: (typeof VITALS)[number], minute: PatientTime, vitalMissing: readonly MissingSpan[], readings: readonly ReadingView[]): string {
  const [hh, mm] = minParts(minute)
  const end = add(minute, MINUTE) - 1
  const mLines = vitalMissing.flatMap((s) => {
    const from = later(s.from, minute)
    const through = s.through <= end ? s.through : end
    return through >= from ? [`- ${encodeField(s.device)} | ${fmtTime(from)} through ${fmtTime(through as PatientTime)} (${spanSecs(from, through)} s missing)`] : []
  })
  const lines = [`Vital: ${row.vital} (${row.label}, ${row.unit}) | Minute: ${hh}:${mm}`, ...(mLines.length === 0 ? ['Missing: none'] : ['Missing:', ...mLines])]
  if (readings.length === 0) return `${lines.join('\n')}\nReadings: none\n`
  const bootIds = new Map<string, number>()
  const bootLines: string[] = []
  const rows: string[] = []
  for (const r of readings) {
    const key = `${encodeField(r.device)} | ${encodeField(r.boot)}`
    let idx = bootIds.get(key)
    if (idx === undefined) {
      idx = bootLines.length + 1
      bootIds.set(key, idx)
      bootLines.push(`- #${idx}: ${key}`)
    }
    const val = r.value.kind === 'present' ? fmtNum(r.value.value) : `absent (${r.value.reason})`
    const avail = r.available === r.collected ? '=' : fmtTime(r.available)
    const arr = r.arrived === r.available ? '= (on time)' : `${fmtTime(r.arrived)} (${isLateReading(r) ? fmtLate(r.arrived, r.available) : 'on time'})`
    rows.push(`${fmtTime(r.collected)} | ${val} | ${avail} | ${arr} | #${idx} | ${r.sequence}`)
  }
  return `${[
    ...lines,
    'Device boots:',
    ...bootLines,
    `Readings (${readings.length}):`,
    'Legend: = in available means collected; = in arrived means available',
    `collected | value (${row.unit}) | available | arrived | src | seq`,
    ...rows,
  ].join('\n')}\n`
}

function formatGainSection(heading: string, items: readonly BeliefGain[]): readonly string[] {
  if (items.length === 0) return [heading, 'None.']
  return [
    heading,
    'id | bits | se_bits | delay | utility',
    ...items.map((g) => `${encodeField(g.id)} | ${fmtNum(g.bits)} | ${fmtNum(g.se_bits)} | ${formatDuration(g.delay)} | ${fmtNum(g.utility)}`),
  ]
}

function formatBeliefFile(snapshot: BeliefSnapshot): string {
  const b = snapshot.binding
  const bindingLine = `Binding: commit ${b.engine_commit} | model ${b.model_hash} | packet ${b.packet_hashes_digest} | artifact ${b.artifact_digest} | frozen ${b.frozen_digest ?? 'none'} | snapshot ${b.snapshot_digest}`
  if (snapshot.kind === 'refusal') {
    return `${[
      `Belief: ${encodeField(snapshot.askId)} | Kind: refusal | As of: ${fmtTime(snapshot.asOf)}`,
      'Fact kind: belief (read-only inference; never state, observation, or chart entry)',
      `Refusal: ${snapshot.refusal.reason_code} | Detail: ${encodeField(snapshot.refusal.detail)}`,
      bindingLine,
      `Notice: ${encodeField(b.non_clinical_notice)}`,
    ].join('\n')}\n`
  }

  const variant = snapshot.belief !== null && snapshot.readout !== null ? 'belief+readout' : snapshot.belief !== null ? 'belief' : 'readout'
  const cones = snapshot.belief?.headroom_quantiles ?? []
  const attributions = snapshot.readout?.attributions ?? []
  const lines: string[] = [
    `Belief: ${encodeField(snapshot.askId)} | Kind: ${variant} | As of: ${fmtTime(snapshot.asOf)}`,
    'Fact kind: belief (read-only inference; never state, observation, or chart entry)',
    `Provenance: ${snapshot.provenance} | Claim mode: ${snapshot.claimMode}`,
    `Support: ${snapshot.support.status} | Distance: ${fmtNum(snapshot.support.distance)} | Excursions: ${snapshot.support.excursion_count} | Clamped: false`,
    bindingLine,
    `Notice: ${encodeField(b.non_clinical_notice)}`,
    '',
    'Headroom cones (C):',
    ...(cones.length === 0
      ? ['None.']
      : ['target | q05 | median | q95 | two_step_cap_floor', ...cones.map((c) => `${encodeField(c.target)} | ${fmtNum(c.q05)} | ${fmtNum(c.median)} | ${fmtNum(c.q95)} | ${fmtNum(c.two_step_cap_floor)}`)]),
    '',
    'Controller-margin attribution (S, unscored):',
    ...(attributions.length === 0
      ? ['None.']
      : ['channel | value | unit', ...attributions.map((a) => `${encodeField(a.channel)} | ${fmtNum(a.value)} | ${encodeField(a.unit)}`)]),
    '',
    ...formatGainSection('Ranked next checks (passive_observation):', snapshot.passiveObservations),
    '',
    ...formatGainSection('Ranked next checks (diagnostic_maneuver):', snapshot.diagnosticManeuvers),
  ]
  return `${lines.join('\n')}\n`
}

function formatDebriefStateFile(state: DebriefStateSnapshot): string {
  const quantities = [...state.quantities].sort((a, b) => compareUtf8(a.channel, b.channel))
  const head = `Debrief state | As of: ${fmtTime(state.asOf)}${state.seal !== undefined ? ` | Seal: ${encodeField(state.seal)}` : ''}`
  const lines = [
    head,
    'Fact kind: state (debrief-only engine state; never observation, chart entry, or belief)',
    '',
    `Quantities (${quantities.length}):`,
    ...(quantities.length === 0
      ? ['None.']
      : ['channel | value | unit', ...quantities.map((q) => `${encodeField(q.channel)} | ${fmtNum(q.value)} | ${encodeField(q.unit)}`)]),
  ]
  return `${lines.join('\n')}\n`
}

const RUN_HEADER: { readonly [P in Projection]: (model: ReadModel) => readonly string[] } = {
  full: (model) => [
    `Run spec: ${encodeField(model.run.specId)}`,
    `Run: ${fmtTime(model.run.start)} through ${fmtTime(model.run.end)} | Anchor: ${model.run.anchor} ms | Now: ${fmtTime(model.now)}`,
  ],
  encounter: (model) => [`Run start: ${fmtTime(model.run.start)} | Now: ${fmtTime(model.now)}`],
}

function formatIndexFile(
  model: ReadModel,
  projection: Projection,
  entries: readonly EntryView[],
  readings: readonly ReadingView[],
  missing: readonly MissingSpan[],
  ranks: ReadonlyMap<string, number>,
  ranked: readonly string[],
  latest: ReadonlyMap<string, StatementView>,
  beliefs: readonly BeliefSnapshot[],
  hasDebriefState: boolean,
): string {
  const lateEntries: string[] = []
  const amended: string[] = []
  const lateReadings: string[] = []
  for (const e of entries) {
    const p = entryPath(e)
    for (const v of [...[...e.earlier].sort((a, b) => a.number - b.number), e]) {
      if (v.charted > v.care) {
        lateEntries.push(
          `- ${p} | v${v.number}/${e.versions} (${v.number === e.number ? 'current' : 'earlier'}) | ${encodeField(v.author.name)} | care ${fmtTime(v.care)} | charted ${fmtTime(v.charted)} | ${fmtLate(v.charted, v.care)}`,
        )
      }
    }
    if (e.versions > 1) amended.push(`- ${p} | ${e.kind} | ${plural(e.versions, 'version')} | latest by ${encodeField(e.author.name)} at ${fmtTime(e.charted)}`)
  }
  for (const row of VITALS) {
    const byDev = new Map<string, ReadingView[]>()
    for (const r of readings) {
      if (r.vital !== row.vital || !isLateReading(r)) continue
      const l = byDev.get(r.device)
      if (l) l.push(r)
      else byDev.set(r.device, [r])
    }
    for (const d of [...byDev.keys()].sort((a, b) => cmpDev(a, b, ranks))) {
      const g = byDev.get(d)!
      lateReadings.push(`- ${row.vital} | ${encodeField(d)} | ${plural(g.length, 'late reading')} (${fmtTime(g[0]!.collected)} through ${fmtTime(g.at(-1)!.collected)})`)
    }
  }
  const extraFolders: string[] = []
  if (beliefs.length > 0) {
    extraFolders.push(`- belief/: ${plural(beliefs.length, 'belief artifact')} (read-only inference, separate from state, observations, and chart entries)`)
  }
  if (hasDebriefState) {
    extraFolders.push('- debrief/: debrief/state.txt (debrief-only engine state, omitted from encounter reads)')
  }
  return `${[
    'Chart index',
    `Patient: ${encodeField(model.run.patient)}`,
    'Synthetic: yes',
    ...RUN_HEADER[projection](model),
    '',
    `Folders & entries (${plural(entries.length, 'entry', 'entries')})`,
    ...KINDS.map((k) => `- entries/${k.kind}/: ${k.label} (${plural(entries.filter((e) => e.kind === k.kind).length, 'entry', 'entries')})`),
    '- monitor/: monitor/statements.txt and active vital minute files (separate from chart entries)',
    ...extraFolders,
    '',
    'Late chart entries',
    ...(lateEntries.length > 0 ? lateEntries : ['None.']),
    '',
    'Amended chart entries',
    ...(amended.length > 0 ? amended : ['None.']),
    '',
    'Late monitor readings',
    ...(lateReadings.length > 0 ? lateReadings : ['None.']),
    '',
    'Missing monitor seconds (from statement at through the second before now)',
    ...(missing.length === 0
      ? ['None.']
      : missing.map((s) => `- ${s.vital} | ${encodeField(s.device)} | ${fmtTime(s.from)} through ${fmtTime(s.through)} (${spanSecs(s.from, s.through)} s missing)`)),
    '',
    'Monitor channels',
    ...VITALS.map((row) => {
      if (ranked.length === 0) return `- ${row.vital} (${row.label}, ${row.unit}): no source (no device statement)`
      const src = ranked.filter((d) => latest.get(d)?.channels[row.vital] === 'sourced')
      return `- ${row.vital} (${row.label}, ${row.unit}): ${src.length > 0 ? `sourced (${src.map(encodeField).join(', ')})` : 'no source'}`
    }),
  ].join('\n')}\n`
}

function resolveProjection(options: TreeOptions): Projection {
  if (options.projection !== undefined && options.encounter !== undefined) {
    if ((options.projection === 'encounter') !== options.encounter) {
      throw new Error('conflicting tree projection and encounter options')
    }
  }
  if (options.projection !== undefined) return options.projection
  return options.encounter === true ? 'encounter' : 'full'
}

export function tree(model: ReadModel, options: TreeOptions = { projection: 'full' }): ReadonlyMap<string, string> {
  const projection = resolveProjection(options)
  const entries = [...model.entries].sort(cmpEntries)
  const readings = [...model.readings].sort(cmpReadings)
  const statements = [...model.statements].sort(
    (a, b) => a.at - b.at || a.arrived - b.arrived || compareUtf8(a.device, b.device) || compareUtf8(a.boot, b.boot) || a.sequence - b.sequence,
  )
  const ranks = new Map<string, number>()
  const latest = new Map<string, StatementView>()
  for (const s of statements) {
    if (!ranks.has(s.device)) ranks.set(s.device, ranks.size)
    latest.set(s.device, s)
  }
  const missing = [...model.missing].sort(
    (a, b) => cmpDev(a.device, b.device, ranks) || (VITAL_INDEX.get(a.vital) ?? VITALS.length) - (VITAL_INDEX.get(b.vital) ?? VITALS.length) || a.from - b.from || a.through - b.through,
  )

  const includeBeliefs = projection === 'full' || options.allowLiveBelief === true
  const visibleBeliefs =
    includeBeliefs && options.beliefs !== undefined
      ? [...causalBeliefSnapshots(options.beliefs, model.now)].sort((a, b) => a.asOf - b.asOf || compareUtf8(a.askId, b.askId))
      : []
  const visibleState =
    projection === 'full' && options.debriefState !== undefined && options.debriefState !== null && options.debriefState.asOf <= model.now
      ? options.debriefState
      : null

  const raw = new Map<string, string>()
  const put = (path: string, body: string) => {
    if (raw.has(path)) throw new Error(`duplicate path: ${path}`)
    raw.set(path, body)
  }
  put(
    'index.txt',
    formatIndexFile(model, projection, entries, readings, missing, ranks, [...ranks.keys()], latest, visibleBeliefs, visibleState !== null),
  )
  for (const e of entries) put(entryPath(e), formatEntryFile(e))
  put('monitor/statements.txt', formatStatementsFile(statements))
  for (const row of VITALS) {
    const vReadings = readings.filter((r) => r.vital === row.vital)
    const vMissing = missing.filter((s) => s.vital === row.vital)
    const mins = new Set<PatientTime>()
    for (const r of vReadings) mins.add(floorTo(r.collected, MINUTE))
    for (const s of vMissing) {
      for (let m = floorTo(s.from, MINUTE), end = floorTo(s.through, MINUTE); m <= end; ) {
        mins.add(m)
        if (m === end) break
        m = add(m, MINUTE)
      }
    }
    for (const m of [...mins].sort((a, b) => a - b)) {
      put(`monitor/${vitalSlug(row.vital)}/${minParts(m).join('-')}.txt`, formatMinuteFile(row, m, vMissing, vReadings.filter((r) => floorTo(r.collected, MINUTE) === m)))
    }
  }
  for (const snapshot of visibleBeliefs) put(beliefPath(snapshot), formatBeliefFile(snapshot))
  if (visibleState !== null) put('debrief/state.txt', formatDebriefStateFile(visibleState))
  return new Map([...raw.entries()].sort(([a], [b]) => compareUtf8(a, b)))
}
