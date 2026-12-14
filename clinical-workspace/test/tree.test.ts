import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, resolve } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import { parseAmendment, parseNewEntry, parseReadModel, ROSTER, type ReadModel } from '../src/chart-api.ts'
import { openChart, pgliteSql } from '../src/chart.ts'
import { isBootId, isDeviceId, isPatientId, isSequence } from '../src/device.ts'
import { flowsheet } from '../src/flowsheet.ts'
import { Message, monitor } from '../src/monitor/monitor.ts'
import { availableBetween, decodeRun } from '../src/run.ts'
import { startService } from '../src/service.ts'
import { parseClock, type PatientTime, wallTime } from '../src/time.ts'
import { compareUtf8, encodeField, entryPath, tree } from '../src/tree.ts'
import { perVital, type Vital } from '../src/vitals.ts'
import { parseTree, readTree } from './tree-parser.ts'

const runExecFile = promisify(execFile)
const PKG_ROOT = fileURLToPath(new URL('..', import.meta.url))
const CAPTURE_DIR = new URL('../capture/307caf19/', import.meta.url)
const [NURSE, PHYSICIAN, THERAPIST] = [ROSTER[0]!, ROSTER[1]!, ROSTER[2]!]

const at = (clock: string): PatientTime => {
  const parsed = parseClock(clock)
  assert.ok(parsed !== undefined, clock)
  return parsed
}

const exactNs = (hours: number, minutes = 0, secs = 0, nano = 0): number =>
  ((hours * 60 + minutes) * 60 + secs) * 1_000_000_000 + nano

function buildModel(raw: Record<string, unknown>): ReadModel {
  const parsed = parseReadModel(raw)
  assert.ok(parsed.ok, parsed.ok ? '' : parsed.reason)
  return parsed.value
}

const channelsFrom = (sourced: readonly Vital[]) => perVital((v) => (sourced.includes(v) ? 'sourced' : 'no source'))

function withTempDir<T>(work: (dir: string) => Promise<T> | T): Promise<T> | T {
  const dir = mkdtempSync(resolve(tmpdir(), 'ng-tree-test-'))
  try {
    const out = work(dir)
    if (out instanceof Promise) return out.finally(() => rmSync(dir, { recursive: true, force: true }))
    rmSync(dir, { recursive: true, force: true })
    return out
  } catch (error) {
    rmSync(dir, { recursive: true, force: true })
    throw error
  }
}

function writeTreeToDir(dir: string, files: ReadonlyMap<string, string>): void {
  for (const [relPath, content] of files) {
    const absPath = resolve(dir, relPath)
    mkdirSync(dirname(absPath), { recursive: true })
    writeFileSync(absPath, content, 'utf8')
  }
}

function assertCanonicalTree(files: ReadonlyMap<string, string>): void {
  const keys = [...files.keys()]
  assert.deepStrictEqual(keys, [...keys].sort(compareUtf8))
  for (const [path, content] of files) {
    assert.ok(content.endsWith('\n'), `${path} must end with a newline`)
    assert.ok(!path.endsWith('/status.txt'), `unexpected status.txt: ${path}`)
  }
}

function makeRichModel(): ReadModel {
  return buildModel({
    run: { specId: 'spec-rich-01', patient: 'synthetic-patient-01', start: exactNs(24, 55, 0, 123_456_789), end: exactNs(100, 5, 0, 987_654_321), anchor: -5_000 },
    now: exactNs(26, 2, 0, 5),
    entries: [
      {
        entry: 'entry-vital-3v', patient: 'synthetic-patient-01', kind: 'vital', number: 3, versions: 3,
        content: { vital: 'Temp', value: 37.1 }, care: exactNs(24, 56, 0, 1), charted: exactNs(25, 58, 3, 8), author: THERAPIST,
        earlier: [
          { entry: 'entry-vital-3v', patient: 'synthetic-patient-01', kind: 'vital', number: 1, content: { vital: 'Temp', value: 36.8 }, care: exactNs(24, 56, 0, 1), charted: exactNs(24, 56, 0, 1), author: NURSE },
          { entry: 'entry-vital-3v', patient: 'synthetic-patient-01', kind: 'vital', number: 2, content: { vital: 'Temp', value: -12.345 }, care: exactNs(24, 56, 0, 1), charted: exactNs(24, 56, 0, 451), author: PHYSICIAN },
        ],
      },
      {
        entry: 'entry-note-3v', patient: 'synthetic-patient-01', kind: 'note', number: 3, versions: 3,
        content: { text: 'Third note version.' }, care: exactNs(24, 56, 0, 1), charted: exactNs(26, 56, 0, 999_999_999), author: PHYSICIAN,
        earlier: [
          { entry: 'entry-note-3v', patient: 'synthetic-patient-01', kind: 'note', number: 1, content: { text: 'First note version.' }, care: exactNs(24, 56, 0, 1), charted: exactNs(24, 56, 5, 1), author: THERAPIST },
          { entry: 'entry-note-3v', patient: 'synthetic-patient-01', kind: 'note', number: 2, content: { text: 'Second note version.' }, care: exactNs(24, 56, 0, 1), charted: exactNs(24, 57, 0, 1), author: NURSE },
        ],
      },
      { entry: 'entry-vital-single', patient: 'synthetic-patient-01', kind: 'vital', number: 1, versions: 1, content: { vital: 'HR', value: -0 }, care: exactNs(25, 0, 0), charted: exactNs(25, 0, 0), author: NURSE, earlier: [] },
    ],
    statements: [
      { device: 'mon-a', boot: 'boot-1', sequence: 1, at: exactNs(25, 0, 0), arrived: exactNs(25, 0, 0), channels: channelsFrom(['HR', 'ABP sys', 'Temp']) },
      { device: 'mon-b', boot: 'boot-2', sequence: 1, at: exactNs(25, 0, 20), arrived: exactNs(25, 0, 21), channels: channelsFrom(['HR', 'SpO2']) },
      { device: 'mon-a', boot: 'boot-1', sequence: 2, at: exactNs(25, 0, 30), arrived: exactNs(25, 0, 30), channels: channelsFrom(['Temp']) },
      { device: 'mon-a', boot: 'boot-2', sequence: 1, at: exactNs(25, 1, 0), arrived: exactNs(25, 1, 0), channels: channelsFrom(['HR', 'Temp']) },
    ],
    readings: [
      { device: 'mon-a', boot: 'boot-1', sequence: 3, vital: 'HR', collected: exactNs(25, 0, 0), available: exactNs(25, 0, 0, 100_000_000), arrived: exactNs(25, 0, 0, 900_000_000), value: { kind: 'present', value: -0 } },
      { device: 'mon-b', boot: 'boot-2', sequence: 2, vital: 'HR', collected: exactNs(25, 0, 1), available: exactNs(25, 0, 2, 100_000_000), arrived: exactNs(25, 0, 2, 100_000_000), value: { kind: 'present', value: 61.5 } },
      { device: 'mon-a', boot: 'boot-1', sequence: 4, vital: 'Temp', collected: exactNs(25, 0, 2), available: exactNs(25, 0, 2, 900_000_000), arrived: exactNs(25, 0, 4, 250_000_000), value: { kind: 'present', value: -12.345 } },
      { device: 'mon-a', boot: 'boot-1', sequence: 5, vital: 'ABP sys', collected: exactNs(25, 0, 3), available: exactNs(25, 0, 3), arrived: exactNs(25, 0, 5), value: { kind: 'absent', reason: 'not collected' } },
      { device: 'mon-b', boot: 'boot-2', sequence: 3, vital: 'SpO2', collected: exactNs(25, 0, 4), available: exactNs(25, 0, 4), arrived: exactNs(25, 0, 4), value: { kind: 'absent', reason: 'pending' } },
      { device: 'mon-b', boot: 'boot-2', sequence: 4, vital: 'SpO2', collected: exactNs(25, 0, 5), available: exactNs(25, 0, 5), arrived: exactNs(25, 0, 10), value: { kind: 'absent', reason: 'invalid signal' } },
      { device: 'mon-a', boot: 'boot-2', sequence: 2, vital: 'Temp', collected: exactNs(25, 2, 0), available: exactNs(25, 2, 0), arrived: exactNs(25, 2, 0), value: { kind: 'present', value: 37.1 } },
    ],
    missing: [
      { device: 'mon-a', vital: 'HR', from: exactNs(25, 0, 45), through: exactNs(25, 2, 10) },
      { device: 'ghost-mon', vital: 'ABP dia', from: exactNs(25, 1, 0), through: exactNs(25, 1, 15) },
    ],
  })
}

test('307caf19 run round-trips losslessly through tree, readTree, and parseTree', async () => {
  const readFile = (name: string) => readFileSync(new URL(name, CAPTURE_DIR))
  const decoded = decodeRun({ lens: readFile('lens.npy'), catalogue: readFileSync(new URL('catalogue.txt', CAPTURE_DIR), 'utf8'), summary: readFileSync(new URL('summary.txt', CAPTURE_DIR), 'utf8') })
  assert.ok(decoded.kind === 'decoded')
  const { run } = decoded
  const boot = 'synthetic-tree-boot'
  assert.ok(isPatientId(run.packet) && isBootId(boot))
  const page = monitor({ patient: run.packet, boot, feed: { ...run, between: (after, through) => availableBetween(run, after, through) }, link: { send: async () => ({ kind: 'unanswered' }) } })
  type Step =
    | { readonly at: string; readonly flush: true }
    | { readonly at: string; readonly kind: 'vital' | 'note'; readonly content: Readonly<Record<string, string>>; readonly author: string; readonly care: string | null; readonly amends?: number }
  const steps: readonly Step[] = [
    { at: '06:56:00', flush: true },
    { at: '06:56:00', kind: 'vital', content: { vital: 'HR', value: '61' }, author: NURSE.id, care: '06:53:30' },
    { at: '06:56:00', kind: 'note', content: { text: 'Synthetic note charted before the run began.' }, author: NURSE.id, care: '06:50:00' },
    { at: '06:58:00', flush: true },
    { at: '06:58:00', kind: 'vital', content: { vital: 'RR', value: '18' }, author: THERAPIST.id, care: '06:57:20' },
    { at: '06:58:30', kind: 'vital', content: { vital: 'RR', value: '20' }, author: PHYSICIAN.id, care: '06:57:20', amends: 4 },
    { at: '06:59:00', kind: 'vital', content: { vital: 'HR', value: '64' }, author: NURSE.id, care: null },
    { at: '06:59:30', kind: 'note', content: { text: 'Synthetic note, amended below.' }, author: PHYSICIAN.id, care: null },
    { at: '07:00:10', kind: 'vital', content: { vital: 'Temp', value: '37.1' }, author: PHYSICIAN.id, care: null },
    { at: '07:00:20', kind: 'note', content: { text: 'Synthetic note, second version.' }, author: THERAPIST.id, care: '06:59:30', amends: 7 },
    { at: '07:01:00', flush: true },
    { at: '07:05:00', flush: true },
  ]
  const sql = await pgliteSql()
  try {
    const chart = await openChart(sql, { specId: run.specId, patient: run.packet, start: run.start, end: run.end }, wallTime(1_000_000))
    let device = page.init().model
    const entryIds: string[] = []
    for (const [index, step] of steps.entries()) {
      const now = at(step.at)
      if ('flush' in step) {
        device = page.update(device, Message.SecondPassed({ now })).model
        device = page.update(device, Message.BatchAnswered({ answers: await chart.writeDeviceBatch(device.outbox, now) })).model
        continue
      }
      const shared = { writeId: `synthetic-tree-${index}`, patient: run.packet, author: step.author, kind: step.kind, content: step.content, care: step.care === null ? null : at(step.care) }
      const parsed = step.amends === undefined ? parseNewEntry(shared) : parseAmendment({ ...shared, entry: entryIds[step.amends]!, replaces: 1 })
      assert.ok(parsed.ok, parsed.ok ? '' : parsed.reason)
      const result = await chart.write(parsed.value, now)
      assert.ok(result.kind === 'taken')
      entryIds[index] = result.entry.entry
    }
    const read = await chart.readModel(at('07:05:00'))
    const files = tree(read)
    assertCanonicalTree(files)
    assert.deepStrictEqual(parseTree(files), read)
    const index = files.get('index.txt') ?? ''
    assert.ok(index.includes('Synthetic: yes\n'))
    assert.ok(index.includes('- entries/vital/: Vital (4 entries)'))
    assert.ok(index.includes('- entries/note/: Note (2 entries)'))
    assert.ok(index.includes('Missing monitor seconds (from statement at through the second before now)'))
    assert.ok(index.includes('no source'))
    assert.ok(!files.has('monitor/SpO2/06-55.txt'))
    withTempDir((dir) => {
      writeTreeToDir(dir, files)
      const fromDisk = readTree(dir)
      assert.deepStrictEqual([...fromDisk.entries()], [...files.entries()])
      assert.deepStrictEqual(parseTree(fromDisk), read)
    })
  } finally {
    await sql.close()
  }
})

test('rich synthetic, empty, and no-statement charts verify refinements and round-trip', () => {
  const empty = buildModel({ run: { specId: 'empty-spec', patient: 'empty-patient', start: at('00:00:00'), end: at('00:10:00'), anchor: 0 }, now: at('00:00:00'), entries: [], readings: [], statements: [], missing: [] })
  const emptyFiles = tree(empty)
  assertCanonicalTree(emptyFiles)
  assert.equal(emptyFiles.size, 2)
  assert.ok(emptyFiles.get('index.txt')!.includes('no device statement'))
  assert.equal(emptyFiles.get('monitor/statements.txt'), 'Channel statements (0)\nNone.\n')
  assert.deepStrictEqual(parseTree(emptyFiles), empty)

  const v1 = { entry: 'stable-1', patient: 'p1', kind: 'vital' as const, number: 1, versions: 1, content: { vital: 'HR' as const, value: 64 }, care: at('06:56:00'), charted: at('06:56:00'), author: NURSE, earlier: [] }
  const noStmt = buildModel({ run: { specId: 's1', patient: 'p1', start: at('06:55:00'), end: at('07:05:00'), anchor: 1 }, now: at('06:58:00'), entries: [v1], readings: [], statements: [], missing: [] })
  const noStmtFiles = tree(noStmt)
  assertCanonicalTree(noStmtFiles)
  assert.equal(noStmtFiles.size, 3)
  assert.ok(noStmtFiles.get('index.txt')!.includes('1 entry'))
  assert.ok(noStmtFiles.get('index.txt')!.includes('0 entries'))
  assert.ok(noStmtFiles.get('index.txt')!.includes('no source (no device statement)'))
  assert.deepStrictEqual(parseTree(noStmtFiles), noStmt)

  const rich = makeRichModel()
  const richFiles = tree(rich)
  assertCanonicalTree(richFiles)
  const parsedRich = parseTree(richFiles)
  assert.deepStrictEqual(parsedRich, rich)

  const vitalText = richFiles.get('entries/vital/entry-vital-3v.txt')!
  assert.equal(vitalText.split('\n')[1], 'Provenance: clinician chart entry')
  assert.ok(vitalText.indexOf('Version 3 (current)') < vitalText.indexOf('Version 2'))
  assert.ok(vitalText.indexOf('Version 2') < vitalText.indexOf('Version 1'))
  assert.deepStrictEqual(parsedRich.entries[0]!.earlier.map((v) => v.number), [1, 2])

  const hr2500 = richFiles.get('monitor/HR/25-00.txt')!
  const hr2501 = richFiles.get('monitor/HR/25-01.txt')!
  assert.ok(hr2500.includes('Legend: = in available means collected; = in arrived means available'))
  assert.ok(hr2500.includes('| -0 | 25:00:00.100000000 | 25:00:00.900000000 (on time) |'))
  assert.ok(hr2500.includes('| 61.5 | 25:00:02.100000000 | = (on time) |'))
  assert.ok(richFiles.get('monitor/Temp/25-00.txt')!.includes('| -12.345 | 25:00:02.900000000 | 25:00:04.250000000 (late by 1 s 350000000 ns) |'))
  assert.ok(richFiles.get('monitor/ABP-sys/25-00.txt')!.includes('| absent (not collected) | = | 25:00:05 (late by 2 s) |'))
  assert.ok(!hr2500.includes('25:01:00'))
  assert.ok(hr2501.includes('Readings: none\n'))
  assert.ok(!hr2501.includes('Legend:'))
  assert.ok(hr2501.includes('25:01:00 through 25:01:59.999999999 (60 s missing)'))
  assert.ok(richFiles.get('index.txt')!.includes('Missing monitor seconds (from statement at through the second before now)'))

  withTempDir((dir) => {
    writeTreeToDir(dir, richFiles)
    const fromDisk = readTree(dir)
    assert.deepStrictEqual([...fromDisk.entries()], [...richFiles.entries()])
    assert.deepStrictEqual(parseTree(fromDisk), rich)
  })
})

test('tree is deterministic across shuffled inputs and orders UTF-8 code points', () => {
  assert.ok(compareUtf8('\uE000', '🩺') < 0)
  const rich = makeRichModel()
  const base = tree(rich)
  assert.deepStrictEqual([...tree(rich).entries()], [...base.entries()])
  const shuffled: ReadModel = {
    ...rich,
    entries: [...rich.entries].reverse().map((e) => ({ ...e, earlier: [...e.earlier].reverse() }) as ReadModel['entries'][number]),
    readings: [...rich.readings].reverse(),
    statements: [...rich.statements].reverse(),
    missing: [...rich.missing].reverse(),
  }
  assert.deepStrictEqual([...tree(shuffled).entries()], [...base.entries()])
  assert.deepStrictEqual(parseTree(tree(shuffled)), rich)
})

test('the encounter tree leaves the run spec, the run end and the anchor out of index.txt and changes nothing else', () => {
  const rich = makeRichModel()
  const full = tree(rich)
  const encounter = tree(rich, { projection: 'encounter' })
  assert.deepStrictEqual([...tree(rich, { projection: 'full' })], [...full])
  assertCanonicalTree(encounter)
  assert.deepStrictEqual([...encounter.keys()], [...full.keys()])
  for (const [path, body] of full) if (path !== 'index.txt') assert.equal(encounter.get(path), body, path)
  const header = 'Run spec: spec-rich-01\nRun: 24:55:00.123456789 through 100:05:00.987654321 | Anchor: -5000 ms | Now: 26:02:00.000000005\n'
  assert.ok(full.get('index.txt')!.includes(header))
  assert.equal(encounter.get('index.txt'), full.get('index.txt')!.replace(header, 'Run start: 24:55:00.123456789 | Now: 26:02:00.000000005\n'))
  for (const [path, body] of encounter) assert.ok(!body.includes('spec-rich-01') && !body.includes('100:05:00') && !body.includes('Anchor'), path)
})

test('entryPath stays stable across amendments and insertions and percent-encodes safely', () => {
  const v1 = { entry: 'stable-entry-id', patient: 'p', kind: 'vital' as const, number: 1, versions: 1, content: { vital: 'HR' as const, value: 64 }, care: at('06:56:00'), charted: at('06:56:00'), author: NURSE, earlier: [] }
  const note = { entry: 'sibling..note/id%1', patient: 'p', kind: 'note' as const, number: 1, versions: 1, content: { text: 'Initial.' }, care: at('06:57:00'), charted: at('06:57:00'), author: PHYSICIAN, earlier: [] }
  const base = buildModel({ run: { specId: 's', patient: 'p', start: at('06:55:00'), end: at('07:05:00'), anchor: 1 }, now: at('06:58:00'), entries: [v1, note], readings: [], statements: [], missing: [] })
  const pVital = entryPath(base.entries[0]!)
  const pNote = entryPath(base.entries[1]!)
  assert.equal(pNote, 'entries/note/sibling..note%2Fid%251.txt')
  const amended = buildModel({
    ...base,
    now: at('07:00:00'),
    entries: [
      { entry: 'aaa', patient: 'p', kind: 'vital', number: 1, versions: 1, content: { vital: 'RR', value: 16 }, care: at('06:54:00'), charted: at('06:54:30'), author: THERAPIST, earlier: [] },
      { ...v1, number: 2, versions: 2, content: { vital: 'HR', value: 68 }, charted: at('06:59:00'), author: PHYSICIAN, earlier: [v1] },
      note,
    ],
  })
  const files = tree(amended)
  assert.ok(files.has(pVital) && files.has(pNote))
  assert.equal(entryPath(amended.entries[1]!), pVital)
  assert.equal(entryPath(amended.entries[2]!), pNote)
  assert.deepStrictEqual(parseTree(files), amended)
})

test('adversarial multiline, delimiter, control-char, and path inputs round-trip losslessly', () => {
  const advNote1 = ['', '  spaces  ', 'Version 1', 'Provenance: spoof', 'Note text:', '| fake', '| ', 'tab\there\r\ncrlf\rbare\rcr\u2028sep\u2029del\x7f', '🩺 café \uE000', '', '  '].join('\n')
  const advNote2 = '\r\n\rVersion 1\rEntry: x | y\n\n| still text\x01\n'
  const advPatient = '  patient | "quoted" / .. %25 \x7f\u2028🩺  '
  const advSpec = '"leading quote | spec\t/ .. %\x07\u2029'
  const advDevice = 'mon | "d" / \x1b %'
  const advBoot = '  boot | "/" .. %\x7f  '
  const advAuthor = { id: '  auth | id\t\x7f  ', name: '  Dr. "Pipe|Name"\r\n\u2028\u2029  ', discipline: 'physician' as const }
  assert.ok(!/[\x00-\x1f\x7f\u2028\u2029|]/.test(encodeField(advAuthor.name)))
  const model = buildModel({
    run: { specId: advSpec, patient: advPatient, start: at('06:55:00'), end: at('07:05:00'), anchor: -5_000 },
    now: at('07:00:00'),
    entries: [
      {
        entry: '..dot/entry | "x" %', patient: advPatient, kind: 'note', number: 2, versions: 2, content: { text: advNote1 }, care: at('06:55:00'), charted: at('06:56:00'), author: advAuthor,
        earlier: [{ entry: '..dot/entry | "x" %', patient: advPatient, kind: 'note', number: 1, content: { text: advNote2 }, care: at('06:55:00'), charted: at('06:55:30'), author: { id: 'nurse|1', name: '"quoted"', discipline: 'nurse' } }],
      },
      { entry: '.hidden', patient: advPatient, kind: 'vital', number: 1, versions: 1, content: { vital: 'HR', value: 75 }, care: at('06:56:00'), charted: at('06:56:00'), author: NURSE, earlier: [] },
      { entry: '%2Ehidden', patient: advPatient, kind: 'vital', number: 1, versions: 1, content: { vital: 'HR', value: 76 }, care: at('06:56:01'), charted: at('06:56:01'), author: NURSE, earlier: [] },
      { entry: 'a/b', patient: advPatient, kind: 'vital', number: 1, versions: 1, content: { vital: 'RR', value: 16 }, care: at('06:56:02'), charted: at('06:56:02'), author: NURSE, earlier: [] },
      { entry: 'a%2Fb', patient: advPatient, kind: 'vital', number: 1, versions: 1, content: { vital: 'RR', value: 17 }, care: at('06:56:03'), charted: at('06:56:03'), author: NURSE, earlier: [] },
    ],
    statements: [{ device: advDevice, boot: advBoot, sequence: 1, at: at('06:55:00'), arrived: at('06:55:00'), channels: channelsFrom(['HR']) }],
    readings: [{ device: advDevice, boot: advBoot, sequence: 2, vital: 'HR', collected: at('06:55:10'), available: at('06:55:10'), arrived: at('06:55:15'), value: { kind: 'present', value: 61.5 } }],
    missing: [{ device: advDevice, vital: 'HR', from: at('06:55:11'), through: at('06:55:12') }],
  })
  const files = tree(model)
  assertCanonicalTree(files)
  for (const e of model.entries) assert.ok(!entryPath(e).split('/').includes('..'))
  assert.deepStrictEqual(parseTree(files), model)
  withTempDir((dir) => {
    writeTreeToDir(dir, files)
    const fromDisk = readTree(dir)
    assert.deepStrictEqual([...fromDisk.entries()], [...files.entries()])
    assert.deepStrictEqual(parseTree(fromDisk), model)
  })
})

test('parseTree and readTree reject tampered, malformed, extra, missing, and symlinked inputs', () => {
  const base = tree(makeRichModel())
  const mutate = (edit: (draft: Map<string, string>) => void): Map<string, string> => {
    const draft = new Map(base)
    edit(draft)
    return draft
  }
  const replaceIn = (draft: Map<string, string>, path: string, find: string, replacement: string): void => {
    const prev = draft.get(path)!
    assert.ok(prev.includes(find), `${path} missing ${JSON.stringify(find)}`)
    draft.set(path, prev.replace(find, replacement))
  }
  const cases: readonly [string, (draft: Map<string, string>) => void][] = [
    ['missing index.txt', (d) => d.delete('index.txt')],
    ['missing statements.txt', (d) => d.delete('monitor/statements.txt')],
    ['missing minute file', (d) => d.delete('monitor/HR/25-01.txt')],
    ['extra status.txt', (d) => d.set('monitor/HR/status.txt', 'x\n')],
    ['extra dotfile', (d) => d.set('entries/vital/.DS_Store', 'x\n')],
    ['extra unknown entry kind', (d) => d.set('entries/other/foo.txt', 'x\n')],
    ['extra unknown vital folder', (d) => d.set('monitor/EtCO2/25-00.txt', 'x\n')],
    ['extra empty minute', (d) => d.set('monitor/RR/25-00.txt', 'Vital: RR (Respiratory rate, /min) | Minute: 25:00\nMissing: none\nReadings: none\n')],
    ['missing trailing newline', (d) => d.set('index.txt', d.get('index.txt')!.slice(0, -1))],
    ['extra trailing blank line', (d) => d.set('index.txt', `${d.get('index.txt')!}\n`)],
    ['CRLF header', (d) => d.set('index.txt', d.get('index.txt')!.replace('\n', '\r\n'))],
    ['wrong index count', (d) => replaceIn(d, 'index.txt', 'Folders & entries (3 entries)', 'Folders & entries (9 entries)')],
    ['wrong missing heading', (d) => replaceIn(d, 'index.txt', 'Missing monitor seconds (from statement at through the second before now)', 'Missing monitor seconds')],
    ['wrong monitor channels', (d) => replaceIn(d, 'index.txt', '- SpO2 (SpO2, %): sourced (mon-b)', '- SpO2 (SpO2, %): no source')],
    ['tampered Provenance', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Provenance: clinician chart entry', 'Provenance: device reading')],
    ['wrong version order', (d) => {
      const p = 'entries/vital/entry-vital-3v.txt'
      const text = d.get(p)!
      const v2 = '\nVersion 2 | Synthetic Physician B | synthetic-physician | physician\nCare: 24:56:00.000000001 | Charted: 24:56:00.000000451 (late by 450 ns)\nVital: Temp (Temperature (°C))\nValue: -12.345\n'
      const v1 = '\nVersion 1 | Synthetic Nurse A | synthetic-nurse | nurse\nCare: 24:56:00.000000001 | Charted: 24:56:00.000000001 (on time)\nVital: Temp (Temperature (°C))\nValue: 36.8\n'
      assert.ok(text.includes(`${v2}${v1}`))
      d.set(p, text.replace(`${v2}${v1}`, `${v1}${v2}`))
    }],
    ['renamed entry file path', (d) => { const c = d.get('entries/vital/entry-vital-single.txt')!; d.delete('entries/vital/entry-vital-single.txt'); d.set('entries/vital/spoof.txt', c) }],
    ['patient mismatch', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Patient: synthetic-patient-01', 'Patient: other')],
    ['fixed field changed', (d) => replaceIn(d, 'entries/vital/entry-vital-3v.txt', 'Vital: Temp (Temperature (°C))\nValue: 36.8', 'Vital: HR (Heart rate (/min))\nValue: 36.8')],
    ['charted before care', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Care: 25:00:00 | Charted: 25:00:00', 'Care: 25:00:05 | Charted: 25:00:00')],
    ['bad lateness label', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Charted: 25:00:00 (on time)', 'Charted: 25:00:00 (late by 1 s)')],
    ['spoofed line after note', (d) => replaceIn(d, 'entries/note/entry-note-3v.txt', '| Second note version.', '| Second note version.\nAuthor: injected')],
    ['note zero pipe lines', (d) => replaceIn(d, 'entries/note/entry-note-3v.txt', '| Second note version.', '')],
    ['non-canonical float', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Value: -0', 'Value: 0.0')],
    ['non-canonical hour padding', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Care: 25:00:00', 'Care: 025:00:00')],
    ['non-canonical zero subseconds', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Care: 25:00:00', 'Care: 25:00:00.000000000')],
    ['non-canonical quoting', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', '| Synthetic Nurse A |', '| "Synthetic Nurse A" |')],
    ['unquoted tab', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', '| Synthetic Nurse A |', '| Synthetic\tNurse A |')],
    ['unquoted U+2028', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', '| Synthetic Nurse A |', '| Synthetic\u2028Nurse A |')],
    ['unquoted DEL', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', '| Synthetic Nurse A |', '| Synthetic\x7fNurse A |')],
    ['quoted trailing space', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Entry: entry-vital-single', 'Entry: "entry-vital-single" ')],
    ['statements out of order', (d) => { const ls = d.get('monitor/statements.txt')!.split('\n'); [ls[2], ls[3]] = [ls[3]!, ls[2]!]; d.set('monitor/statements.txt', ls.join('\n')) }],
    ['readings out of order', (d) => { const ls = d.get('monitor/HR/25-00.txt')!.split('\n'); [ls[7], ls[8]] = [ls[8]!, ls[7]!]; d.set('monitor/HR/25-00.txt', ls.join('\n')) }],
    ['missing Legend line', (d) => replaceIn(d, 'monitor/HR/25-00.txt', 'Legend: = in available means collected; = in arrived means available\n', '')],
    ['unused Device boots', (d) => replaceIn(d, 'monitor/ABP-sys/25-00.txt', 'Readings (1):', '- #2: extra | boot\nReadings (1):')],
    ['available before collected', (d) => replaceIn(d, 'monitor/HR/25-00.txt', '25:00:00.100000000', '24:59:59')],
    ['non-canonical =', (d) => replaceIn(d, 'monitor/ABP-sys/25-00.txt', '| = |', '| 25:00:03 |')],
    ['bad absence reason', (d) => replaceIn(d, 'monitor/ABP-sys/25-00.txt', 'absent (not collected)', 'absent (bad reading)')],
    ['tampered minute missing', (d) => replaceIn(d, 'monitor/HR/25-01.txt', '25:01:00 through 25:01:59.999999999 (60 s missing)', '25:01:00 through 25:01:59.999999999 (59 s missing)')],
  ]
  for (const [label, edit] of cases) assert.throws(() => parseTree(mutate(edit)), Error, `expected rejection: ${label}`)

  withTempDir((dir) => {
    writeTreeToDir(dir, base)
    const outside = resolve(dir, 'outside.txt')
    writeFileSync(outside, 'x\n')
    symlinkSync(outside, resolve(dir, 'entries/vital/sym.txt'))
    assert.throws(() => readTree(dir), Error)
  })
  withTempDir((dir) => {
    writeFileSync(resolve(dir, 'index.txt'), Buffer.from([0xff, 0xfe, 0x0a]))
    assert.throws(() => readTree(dir), Error)
  })
})

test('CLI scripts/tree.ts exports atomically, removes stale files, and refuses unsafe paths and flags', async () => {
  const cliPatient = 'cli-patient'
  const cliDevice = 'cli-monitor'
  const cliBoot = 'cli-boot'
  const [seq1, seq2] = [1, 2]
  assert.ok(isPatientId(cliPatient) && isDeviceId(cliDevice) && isBootId(cliBoot))
  assert.ok(isSequence(seq1) && isSequence(seq2))

  const sql = await pgliteSql()
  let now = at('06:56:00')
  const chart = await openChart(sql, { specId: 'cli-spec', patient: cliPatient, start: at('06:55:00'), end: at('07:05:00') }, wallTime(1_000_000))
  const service = await startService({ chart, now: () => now, port: 0 })

  try {
    const v1 = parseNewEntry({ writeId: 'cli-w1', patient: cliPatient, author: NURSE.id, kind: 'vital', content: { vital: 'HR', value: '61.5' }, care: at('06:55:30') })
    assert.ok(v1.ok)
    assert.equal((await chart.write(v1.value, now)).kind, 'taken')

    now = at('06:57:00')
    const n1 = parseNewEntry({ writeId: 'cli-w2', patient: cliPatient, author: PHYSICIAN.id, kind: 'note', content: { text: 'Initial CLI note' }, care: null })
    assert.ok(n1.ok)
    const takenN1 = await chart.write(n1.value, now)
    assert.ok(takenN1.kind === 'taken')

    now = at('06:57:30')
    const n2 = parseAmendment({ writeId: 'cli-w3', patient: cliPatient, author: THERAPIST.id, entry: takenN1.entry.entry, replaces: 1, kind: 'note', content: { text: 'Amended CLI note\r\nwith 🩺' }, care: at('06:56:45') })
    assert.ok(n2.ok)
    assert.equal((await chart.write(n2.value, now)).kind, 'taken')

    await chart.writeDeviceBatch(
      [
        { kind: 'statement', device: cliDevice, boot: cliBoot, patient: cliPatient, sequence: seq1, at: at('06:55:00'), channels: channelsFrom(['HR']) },
        { kind: 'reading', device: cliDevice, boot: cliBoot, patient: cliPatient, sequence: seq2, vital: 'HR', collected: at('06:55:00'), available: at('06:55:00'), value: { kind: 'present', value: 61.5 } },
      ],
      now,
    )

    await withTempDir(async (dir) => {
      const outDir = resolve(dir, 'exported-tree')
      const savedJson = resolve(dir, 'chart.json')
      mkdirSync(resolve(outDir, 'entries/vital'), { recursive: true })
      writeFileSync(resolve(outDir, 'stale.txt'), 'stale\n')
      writeFileSync(resolve(outDir, 'entries/vital/ghost.txt'), 'stale\n')

      const { stdout } = await runExecFile(process.execPath, ['scripts/tree.ts', outDir, service.url, '--save-chart', savedJson], { cwd: PKG_ROOT, encoding: 'utf8' })
      const files = readTree(outDir)
      assert.equal(files.has('stale.txt'), false)
      assert.equal(files.has('entries/vital/ghost.txt'), false)
      assert.equal(stdout, `tree: wrote ${files.size} files to ${outDir}\n`)

      const savedParsed = parseReadModel(JSON.parse(readFileSync(savedJson, 'utf8')))
      assert.ok(savedParsed.ok)
      assert.deepStrictEqual(parseTree(files), savedParsed.value)

      const outDirEnv = resolve(dir, 'exported-via-env')
      await runExecFile(process.execPath, ['scripts/tree.ts', outDirEnv], { cwd: PKG_ROOT, env: { ...process.env, CHART_SERVICE_URL: service.url }, encoding: 'utf8' })
      assert.deepStrictEqual([...readTree(outDirEnv).entries()], [...files.entries()])

      const notADir = resolve(dir, 'not-a-dir.txt')
      writeFileSync(notADir, 'x\n')
      const linkDir = resolve(dir, 'tree-link')
      symlinkSync(outDir, linkDir)
      for (const badArgs of [
        ['scripts/tree.ts', outDir, service.url, '--save-chart', resolve(outDir, 'chart.json')],
        ['scripts/tree.ts', outDir, service.url, '--save-chart', resolve(outDir, 'nested/chart.json')],
        ['scripts/tree.ts', outDir, service.url, '--save-chart', outDir],
        ['scripts/tree.ts', resolve(outDir, 'sub'), service.url, '--save-chart', outDir],
        ['scripts/tree.ts', outDir, service.url, '--save-chart', resolve(linkDir, 'chart.json')],
        ['scripts/tree.ts', notADir, service.url],
        ['scripts/tree.ts', linkDir, service.url],
        ['scripts/tree.ts', '/', service.url],
        ['scripts/tree.ts', '', service.url],
        ['scripts/tree.ts'],
        ['scripts/tree.ts', outDir, service.url, 'extra'],
        ['scripts/tree.ts', outDir, service.url, '--unknown'],
        ['scripts/tree.ts', outDir, service.url, '--save-chart', resolve(dir, 'a.json'), '--save-chart', resolve(dir, 'b.json')],
        ['scripts/tree.ts', outDir, service.url, '--save-chart', ''],
        ['scripts/tree.ts', resolve(dir, 'fail-dir'), 'http://127.0.0.1:1'],
      ]) {
        await assert.rejects(runExecFile(process.execPath, badArgs, { cwd: PKG_ROOT, encoding: 'utf8' }), badArgs.join(' '))
      }
      assert.deepStrictEqual([...readTree(outDir).entries()], [...files.entries()])
    })
  } finally {
    await service.close()
    await sql.close()
  }
})

test('bedside capture c273a94e feeds flowsheet and round-trips losslessly through tree and parseTree with all four sourced vitals', async () => {
  const dir = new URL('../capture/c273a94e/', import.meta.url)
  const decoded = decodeRun({
    lens: readFileSync(new URL('lens.npy', dir)),
    catalogue: readFileSync(new URL('catalogue.txt', dir), 'utf8'),
    summary: readFileSync(new URL('summary.txt', dir), 'utf8'),
    lensMetadata: readFileSync(new URL('lens.json', dir), 'utf8'),
  })
  assert.equal(decoded.kind, 'decoded')
  const { run } = decoded
  const boot = 'synthetic-bedside-tree'
  assert.ok(isPatientId(run.packet) && isBootId(boot))
  const page = monitor({
    patient: run.packet,
    boot,
    feed: { ...run, between: (after, through) => availableBetween(run, after, through) },
    link: { send: async () => ({ kind: 'unanswered' }) },
  })
  const sql = await pgliteSql()
  try {
    const chart = await openChart(sql, { specId: run.specId, patient: run.packet, start: run.start, end: run.end }, wallTime(1_000_000))
    let device = page.init().model
    for (const clock of ['06:55:00', '06:55:10', '06:56:10']) {
      const now = at(clock)
      device = page.update(device, Message.SecondPassed({ now })).model
      device = page.update(device, Message.BatchAnswered({ answers: await chart.writeDeviceBatch(device.outbox, now) })).model
    }
    const read = await chart.readModel(at('06:56:10'))
    const grid = flowsheet(read)
    for (const vital of ['HR', 'ABP sys', 'ABP dia', 'ABP mean']) {
      const row = grid.rows.find((r) => r.source === 'monitor' && r.vital.vital === vital)
      assert.ok(row?.source === 'monitor', vital)
      assert.equal(row.cells[1]?.kind, 'readings', vital)
      assert.ok(row.cells[1]?.kind === 'readings' && row.cells[1].latest !== undefined, vital)
    }
    for (const vital of ['SpO2', 'RR', 'Temp']) {
      const row = grid.rows.find((r) => r.source === 'monitor' && r.vital.vital === vital)
      assert.ok(row?.source === 'monitor', vital)
      assert.equal(row.cells[1]?.kind, 'no source', vital)
    }
    const files = tree(read)
    assertCanonicalTree(files)
    for (const slug of ['HR', 'ABP-sys', 'ABP-dia', 'ABP-mean']) {
      assert.ok(files.has(`monitor/${slug}/06-56.txt`), `expected monitor/${slug}/06-56.txt`)
    }
    for (const slug of ['SpO2', 'RR', 'Temp']) {
      assert.ok(![...files.keys()].some((k) => k.startsWith(`monitor/${slug}/`)), `unexpected folder for ${slug}`)
    }
    assert.deepStrictEqual(parseTree(files), read)
  } finally {
    await sql.close()
  }
})
