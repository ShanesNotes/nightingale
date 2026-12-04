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
import { Message, monitor } from '../src/monitor/monitor.ts'
import { availableBetween, decodeRun } from '../src/run.ts'
import { startService } from '../src/service.ts'
import { parseClock, type PatientTime, wallTime } from '../src/time.ts'
import { compareUtf8, entryPath, tree } from '../src/tree.ts'
import { perVital, VITALS, type Vital } from '../src/vitals.ts'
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

function channelsFrom(sourced: readonly Vital[]) {
  return perVital((v) => (sourced.includes(v) ? 'sourced' : 'no source'))
}

function withTempDir<T>(work: (dir: string) => Promise<T> | T): Promise<T> | T {
  const dir = mkdtempSync(resolve(tmpdir(), 'ng-tree-test-'))
  try {
    const out = work(dir)
    if (out instanceof Promise) {
      return out.finally(() => rmSync(dir, { recursive: true, force: true }))
    }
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
  const sorted = [...keys].sort(compareUtf8)
  assert.deepStrictEqual(keys, sorted)
  for (const [path, content] of files) {
    assert.ok(content.endsWith('\n'), `${path} must end with a newline`)
  }
}

function rotate<T>(items: readonly T[], offset: number): readonly T[] {
  if (items.length <= 1) return items
  const k = ((offset % items.length) + items.length) % items.length
  return [...items.slice(k), ...items.slice(0, k)]
}

function interleave<T>(items: readonly T[]): readonly T[] {
  const out: T[] = []
  let left = 0
  let right = items.length - 1
  while (left <= right) {
    if (left === right) {
      out.push(items[left]!)
    } else {
      out.push(items[right]!, items[left]!)
    }
    left += 1
    right -= 1
  }
  return out
}

function makeRichModel(): ReadModel {
  return buildModel({
    run: {
      specId: 'spec-rich-01',
      patient: 'synthetic-patient-01',
      start: exactNs(24, 55, 0, 123_456_789),
      end: exactNs(100, 5, 0, 987_654_321),
      anchor: 1_700_000_000_123,
    },
    now: exactNs(26, 2, 0, 5),
    entries: [
      {
        entry: 'entry-vital-3v',
        patient: 'synthetic-patient-01',
        kind: 'vital',
        number: 3,
        versions: 3,
        content: { vital: 'Temp', value: 37.1 },
        care: exactNs(24, 56, 0, 1),
        charted: exactNs(25, 58, 3, 8),
        author: THERAPIST,
        earlier: [
          {
            entry: 'entry-vital-3v',
            patient: 'synthetic-patient-01',
            kind: 'vital',
            number: 1,
            content: { vital: 'Temp', value: 36.8 },
            care: exactNs(24, 56, 0, 1),
            charted: exactNs(24, 56, 0, 1),
            author: NURSE,
          },
          {
            entry: 'entry-vital-3v',
            patient: 'synthetic-patient-01',
            kind: 'vital',
            number: 2,
            content: { vital: 'Temp', value: -12.345 },
            care: exactNs(24, 56, 0, 1),
            charted: exactNs(24, 56, 0, 451),
            author: PHYSICIAN,
          },
        ],
      },
      {
        entry: 'entry-note-3v',
        patient: 'synthetic-patient-01',
        kind: 'note',
        number: 3,
        versions: 3,
        content: { text: 'Third note version.' },
        care: exactNs(24, 56, 0, 1),
        charted: exactNs(26, 56, 0, 999_999_999),
        author: PHYSICIAN,
        earlier: [
          {
            entry: 'entry-note-3v',
            patient: 'synthetic-patient-01',
            kind: 'note',
            number: 1,
            content: { text: 'First note version.' },
            care: exactNs(24, 56, 0, 1),
            charted: exactNs(24, 56, 5, 1),
            author: THERAPIST,
          },
          {
            entry: 'entry-note-3v',
            patient: 'synthetic-patient-01',
            kind: 'note',
            number: 2,
            content: { text: 'Second note version.' },
            care: exactNs(24, 56, 0, 1),
            charted: exactNs(24, 57, 0, 1),
            author: NURSE,
          },
        ],
      },
      {
        entry: 'entry-vital-single',
        patient: 'synthetic-patient-01',
        kind: 'vital',
        number: 1,
        versions: 1,
        content: { vital: 'HR', value: 0 },
        care: exactNs(25, 0, 0),
        charted: exactNs(25, 0, 0),
        author: NURSE,
        earlier: [],
      },
    ],
    statements: [
      {
        device: 'mon-a',
        boot: 'boot-1',
        sequence: 1,
        at: exactNs(25, 0, 0),
        arrived: exactNs(25, 0, 0),
        channels: channelsFrom(['HR', 'ABP sys', 'Temp']),
      },
      {
        device: 'mon-b',
        boot: 'boot-2',
        sequence: 1,
        at: exactNs(25, 0, 20),
        arrived: exactNs(25, 0, 21),
        channels: channelsFrom(['HR', 'SpO2']),
      },
      {
        device: 'mon-a',
        boot: 'boot-1',
        sequence: 2,
        at: exactNs(25, 0, 30),
        arrived: exactNs(25, 0, 30),
        channels: channelsFrom(['Temp']),
      },
      {
        device: 'mon-a',
        boot: 'boot-2',
        sequence: 1,
        at: exactNs(25, 1, 0),
        arrived: exactNs(25, 1, 0),
        channels: channelsFrom(['HR', 'Temp']),
      },
    ],
    readings: [
      {
        device: 'mon-a',
        boot: 'boot-1',
        sequence: 3,
        vital: 'HR',
        collected: exactNs(25, 0, 0),
        available: exactNs(25, 0, 0, 100_000_000),
        arrived: exactNs(25, 0, 0, 900_000_000),
        value: { kind: 'present', value: 0 },
      },
      {
        device: 'mon-b',
        boot: 'boot-2',
        sequence: 2,
        vital: 'HR',
        collected: exactNs(25, 0, 1),
        available: exactNs(25, 0, 2, 100_000_000),
        arrived: exactNs(25, 0, 2, 100_000_000),
        value: { kind: 'present', value: 61.5 },
      },
      {
        device: 'mon-a',
        boot: 'boot-1',
        sequence: 4,
        vital: 'Temp',
        collected: exactNs(25, 0, 2),
        available: exactNs(25, 0, 2, 900_000_000),
        arrived: exactNs(25, 0, 4, 250_000_000),
        value: { kind: 'present', value: -12.345 },
      },
      {
        device: 'mon-a',
        boot: 'boot-1',
        sequence: 5,
        vital: 'ABP sys',
        collected: exactNs(25, 0, 3),
        available: exactNs(25, 0, 3),
        arrived: exactNs(25, 0, 5),
        value: { kind: 'absent', reason: 'not collected' },
      },
      {
        device: 'mon-b',
        boot: 'boot-2',
        sequence: 3,
        vital: 'SpO2',
        collected: exactNs(25, 0, 4),
        available: exactNs(25, 0, 4),
        arrived: exactNs(25, 0, 4),
        value: { kind: 'absent', reason: 'pending' },
      },
      {
        device: 'mon-b',
        boot: 'boot-2',
        sequence: 4,
        vital: 'SpO2',
        collected: exactNs(25, 0, 5),
        available: exactNs(25, 0, 5),
        arrived: exactNs(25, 0, 10),
        value: { kind: 'absent', reason: 'invalid signal' },
      },
      {
        device: 'mon-a',
        boot: 'boot-2',
        sequence: 2,
        vital: 'Temp',
        collected: exactNs(25, 2, 0),
        available: exactNs(25, 2, 0),
        arrived: exactNs(25, 2, 0),
        value: { kind: 'present', value: 37.1 },
      },
    ],
    missing: [
      {
        device: 'mon-a',
        vital: 'HR',
        from: exactNs(25, 0, 45),
        through: exactNs(25, 2, 10),
      },
      {
        device: 'ghost-mon',
        vital: 'ABP dia',
        from: exactNs(25, 1, 0),
        through: exactNs(25, 1, 15),
      },
    ],
  })
}

test('recorded run 307caf19 round-trips losslessly through tree, readTree, and parseTree', async () => {
  const readFile = (name: string) => readFileSync(new URL(name, CAPTURE_DIR))
  const decoded = decodeRun({
    lens: readFile('lens.npy'),
    catalogue: readFileSync(new URL('catalogue.txt', CAPTURE_DIR), 'utf8'),
    summary: readFileSync(new URL('summary.txt', CAPTURE_DIR), 'utf8'),
  })
  assert.ok(decoded.kind === 'decoded')
  const { run } = decoded
  const boot = 'synthetic-recorded-tree'
  assert.ok(isPatientId(run.packet) && isBootId(boot))

  const page = monitor({
    patient: run.packet,
    boot,
    feed: { ...run, between: (after, through) => availableBetween(run, after, through) },
    link: { send: async () => ({ kind: 'unanswered' }) },
  })

  type Step =
    | { readonly at: string; readonly flush: true }
    | {
        readonly at: string
        readonly kind: 'vital' | 'note'
        readonly content: Readonly<Record<string, string>>
        readonly author: string
        readonly care: string | null
        readonly amends?: number
      }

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
      const shared = {
        writeId: `synthetic-tree-${index}`,
        patient: run.packet,
        author: step.author,
        kind: step.kind,
        content: step.content,
        care: step.care === null ? null : at(step.care),
      }
      const parsed =
        step.amends === undefined
          ? parseNewEntry(shared)
          : parseAmendment({ ...shared, entry: entryIds[step.amends], replaces: 1 })
      assert.ok(parsed.ok, parsed.ok ? '' : parsed.reason)
      const result = await chart.write(parsed.value, now)
      assert.ok(result.kind === 'taken', JSON.stringify(result))
      entryIds[index] = result.entry.entry
    }

    const read = await chart.readModel(at('07:05:00'))
    const files = tree(read)
    assertCanonicalTree(files)
    assert.deepStrictEqual(parseTree(files), read)

    const index = files.get('index.txt') ?? ''
    assert.ok(index.includes('Synthetic: yes (recorded run)'))
    assert.ok(index.includes('- vital: 4'))
    assert.ok(index.includes('- note: 2'))
    assert.ok(index.includes('- total: 6'))
    assert.ok(index.includes('no source'))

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

test('generated charts round-trip: empty chart and rich >=24h multi-version multi-device chart', () => {
  const empty = buildModel({
    run: {
      specId: 'empty-spec',
      patient: 'empty-patient',
      start: at('00:00:00'),
      end: at('00:10:00'),
      anchor: 0,
    },
    now: at('00:00:00'),
    entries: [],
    readings: [],
    statements: [],
    missing: [],
  })

  const emptyFiles = tree(empty)
  assertCanonicalTree(emptyFiles)
  assert.equal(emptyFiles.size, 9)
  assert.ok(emptyFiles.get('index.txt')?.includes('no device statement'))
  assert.deepStrictEqual(parseTree(emptyFiles), empty)

  const rich = makeRichModel()
  const richFiles = tree(rich)
  assertCanonicalTree(richFiles)
  assert.deepStrictEqual(parseTree(richFiles), rich)

  const hr2501 = richFiles.get('monitor/HR/25-01.txt')
  assert.ok(hr2501 !== undefined)
  assert.ok(hr2501.includes('Readings\nNone.\n'))
  assert.ok(!richFiles.get('monitor/HR/25-00.txt')?.includes('from 25:01:00'))
  assert.ok(hr2501.includes('from 25:01:00'))
  assert.ok(richFiles.get('index.txt')?.includes('no source'))

  withTempDir((dir) => {
    writeTreeToDir(dir, richFiles)
    const fromDisk = readTree(dir)
    assert.deepStrictEqual([...fromDisk.entries()], [...richFiles.entries()])
    assert.deepStrictEqual(parseTree(fromDisk), rich)
  })
})

test('tree is byte-for-byte deterministic across repeated calls and shuffled input orders', () => {
  const canonical = buildModel({
    run: {
      specId: 'det-spec',
      patient: 'det-patient',
      start: at('06:55:00'),
      end: at('07:05:00'),
      anchor: 1_000_000,
    },
    now: at('07:00:00'),
    entries: [
      {
        entry: 'tie-a',
        patient: 'det-patient',
        kind: 'vital',
        number: 1,
        versions: 1,
        content: { vital: 'HR', value: 60 },
        care: at('06:55:00'),
        charted: at('06:55:00'),
        author: NURSE,
        earlier: [],
      },
      {
        entry: 'tie-\uE000',
        patient: 'det-patient',
        kind: 'note',
        number: 1,
        versions: 1,
        content: { text: 'BMP private-use code point.' },
        care: at('06:55:00'),
        charted: at('06:55:01'),
        author: PHYSICIAN,
        earlier: [],
      },
      {
        entry: 'tie-🩺',
        patient: 'det-patient',
        kind: 'note',
        number: 1,
        versions: 1,
        content: { text: 'Supplementary plane code point.' },
        care: at('06:55:00'),
        charted: at('06:55:01'),
        author: THERAPIST,
        earlier: [],
      },
    ],
    statements: [
      {
        device: 'dev-alpha',
        boot: 'b1',
        sequence: 1,
        at: at('06:55:00'),
        arrived: at('06:55:00'),
        channels: channelsFrom(['HR']),
      },
      {
        device: 'dev-beta',
        boot: 'b1',
        sequence: 1,
        at: at('06:55:00'),
        arrived: at('06:55:01'),
        channels: channelsFrom(['HR', 'Temp']),
      },
      {
        device: 'dev-beta',
        boot: 'b2',
        sequence: 1,
        at: at('06:55:00'),
        arrived: at('06:55:01'),
        channels: channelsFrom(['Temp']),
      },
    ],
    readings: [
      {
        device: 'dev-alpha',
        boot: 'b1',
        sequence: 2,
        vital: 'HR',
        collected: at('06:55:01'),
        available: at('06:55:01'),
        arrived: at('06:55:01'),
        value: { kind: 'present', value: 70 },
      },
      {
        device: 'dev-beta',
        boot: 'b1',
        sequence: 2,
        vital: 'HR',
        collected: at('06:55:01'),
        available: at('06:55:01'),
        arrived: at('06:55:02'),
        value: { kind: 'present', value: 71 },
      },
      {
        device: 'dev-beta',
        boot: 'b1',
        sequence: 3,
        vital: 'HR',
        collected: at('06:55:01'),
        available: at('06:55:01'),
        arrived: at('06:55:02'),
        value: { kind: 'present', value: 72 },
      },
      {
        device: 'dev-beta',
        boot: 'b2',
        sequence: 2,
        vital: 'Temp',
        collected: at('06:55:01'),
        available: at('06:55:01'),
        arrived: at('06:55:02'),
        value: { kind: 'present', value: 36.6 },
      },
    ],
    missing: [
      { device: 'dev-alpha', vital: 'HR', from: at('06:55:02'), through: at('06:55:04') },
      { device: 'dev-beta', vital: 'HR', from: at('06:55:02'), through: at('06:55:03') },
      { device: 'dev-beta', vital: 'Temp', from: at('06:55:02'), through: at('06:55:02') },
      { device: 'dev-unlisted', vital: 'RR', from: at('06:55:10'), through: at('06:55:12') },
    ],
  })

  const baseline = tree(canonical)
  const repeat = tree(canonical)
  assert.deepStrictEqual([...repeat.entries()], [...baseline.entries()])

  const permutations: readonly ReadModel[] = [
    buildModel({
      ...canonical,
      entries: [...canonical.entries].reverse(),
      readings: [...canonical.readings].reverse(),
      statements: [...canonical.statements].reverse(),
      missing: [...canonical.missing].reverse(),
    }),
    buildModel({
      ...canonical,
      entries: interleave(canonical.entries),
      readings: rotate(interleave(canonical.readings), 1),
      statements: rotate(canonical.statements, 2),
      missing: interleave(rotate(canonical.missing, 1)),
    }),
  ]

  for (const shuffled of permutations) {
    const out = tree(shuffled)
    assert.deepStrictEqual([...out.entries()], [...baseline.entries()])
    assert.deepStrictEqual(parseTree(out), canonical)
  }
})

test('entry paths stay stable across amendments and earlier or later insertions', () => {
  const v1Entry = {
    entry: 'stable-entry-id',
    patient: 'stable-patient',
    kind: 'vital' as const,
    number: 1,
    versions: 1,
    content: { vital: 'HR' as const, value: 64 },
    care: at('06:56:00'),
    charted: at('06:56:00'),
    author: NURSE,
    earlier: [],
  }
  const siblingNote = {
    entry: 'sibling..note/id%1',
    patient: 'stable-patient',
    kind: 'note' as const,
    number: 1,
    versions: 1,
    content: { text: 'Initial sibling note.' },
    care: at('06:57:00'),
    charted: at('06:57:00'),
    author: PHYSICIAN,
    earlier: [],
  }

  const base = buildModel({
    run: { specId: 'stable-spec', patient: 'stable-patient', start: at('06:55:00'), end: at('07:05:00'), anchor: 1_000_000 },
    now: at('06:58:00'),
    entries: [v1Entry, siblingNote],
    readings: [],
    statements: [],
    missing: [],
  })

  const baseFiles = tree(base)
  const pVital = entryPath(base.entries[0]!)
  const pNote = entryPath(base.entries[1]!)
  assert.ok(baseFiles.has(pVital))
  assert.ok(baseFiles.has(pNote))

  const amended = buildModel({
    ...base,
    now: at('07:00:00'),
    entries: [
      {
        ...v1Entry,
        number: 2,
        versions: 2,
        content: { vital: 'HR', value: 68 },
        charted: at('06:59:00'),
        author: PHYSICIAN,
        earlier: [{ ...v1Entry }],
      },
      siblingNote,
    ],
  })

  const amendedFiles = tree(amended)
  assert.equal(entryPath(amended.entries[0]!), pVital)
  assert.equal(entryPath(amended.entries[1]!), pNote)
  assert.ok(amendedFiles.has(pVital))
  assert.ok(amendedFiles.has(pNote))

  const inserted = buildModel({
    ...amended,
    now: at('07:02:00'),
    entries: [
      {
        entry: 'aaa-earlier-entry',
        patient: 'stable-patient',
        kind: 'vital',
        number: 1,
        versions: 1,
        content: { vital: 'RR', value: 16 },
        care: at('06:54:00'),
        charted: at('06:54:30'),
        author: THERAPIST,
        earlier: [],
      },
      ...amended.entries,
      {
        entry: 'zzz-later-entry',
        patient: 'stable-patient',
        kind: 'note',
        number: 1,
        versions: 1,
        content: { text: 'Later note.' },
        care: at('07:01:00'),
        charted: at('07:01:00'),
        author: NURSE,
        earlier: [],
      },
    ],
  })

  const insertedFiles = tree(inserted)
  for (const e of inserted.entries) {
    assert.ok(insertedFiles.has(entryPath(e)))
  }
  assert.equal(entryPath(inserted.entries[1]!), pVital)
  assert.equal(entryPath(inserted.entries[2]!), pNote)
  assert.deepStrictEqual(parseTree(insertedFiles), inserted)
})

test('compareUtf8 orders supplementary code points after BMP U+E000 unlike UTF-16 comparison', () => {
  assert.ok(compareUtf8('\uE000', '🩺') < 0)
  assert.ok(compareUtf8('🩺', '\uE000') > 0)
  assert.equal(compareUtf8('🩺', '🩺'), 0)
})

test('adversarial note texts, adversarial ids/names, and disk CRLF/CR round-trip intact', () => {
  const adversarialNote1 = [
    '',
    '  leading space and blank lines  ',
    'Version 1',
    'Version 2',
    'Earlier versions',
    'Earlier versions: none',
    'Current version (version 1 of 1)',
    'Author: spoof',
    'Author id: fake',
    'Discipline: nurse',
    'Care time: 06:55:00',
    'Charted time: 06:55:00 (on time)',
    'Text:',
    '| fake',
    '| ',
    'crlf\r\nbare\rcr\r\nend',
    '<script>text</script>',
    'Unicode 🩺❤️‍🔥 心拍数 café \uE000',
    '',
    '  ',
  ].join('\n')

  const adversarialNote2 = '\r\n\rVersion 1\rAuthor: x | y\n\n| still text\n'

  const advPatient = '  patient | "quoted" / .. %25 🩺  '
  const advSpec = '"leading quote | spec / .. %'
  const advEntryDot = '..dot/entry | "x" %'
  const advEntryLeadingDot = '.hidden'
  const advEntryEncodedDot = '%2Ehidden'
  const advEntrySlash = 'a/b'
  const advEntryEncodedSlash = 'a%2Fb'
  const advEntryMidDots = 'mid..dots'
  const advDevice = 'mon: sourced at 06:55:00 (boot: x, sequence: 1) | "d" / .. %'
  const advBoot = '  boot, sequence: 9 | "/" .. %  '
  const advAuthor = { id: '  auth | id / .. %  ', name: '  Dr. "Pipe|Name" / .. % \r\n  ', discipline: 'physician' as const }

  const model = buildModel({
    run: {
      specId: advSpec,
      patient: advPatient,
      start: at('06:55:00'),
      end: at('07:05:00'),
      anchor: -5_000,
    },
    now: at('07:00:00'),
    entries: [
      {
        entry: advEntryDot,
        patient: advPatient,
        kind: 'note',
        number: 2,
        versions: 2,
        content: { text: adversarialNote1 },
        care: at('06:55:00'),
        charted: at('06:56:00'),
        author: advAuthor,
        earlier: [
          {
            entry: advEntryDot,
            patient: advPatient,
            kind: 'note',
            number: 1,
            content: { text: adversarialNote2 },
            care: at('06:55:00'),
            charted: at('06:55:30'),
            author: { id: 'nurse-adv|1', name: '"quoted-name"', discipline: 'nurse' },
          },
        ],
      },
      {
        entry: advEntryLeadingDot,
        patient: advPatient,
        kind: 'vital',
        number: 1,
        versions: 1,
        content: { vital: 'HR', value: 75 },
        care: at('06:56:00'),
        charted: at('06:56:00'),
        author: NURSE,
        earlier: [],
      },
      {
        entry: advEntryEncodedDot,
        patient: advPatient,
        kind: 'vital',
        number: 1,
        versions: 1,
        content: { vital: 'HR', value: 76 },
        care: at('06:56:01'),
        charted: at('06:56:01'),
        author: NURSE,
        earlier: [],
      },
      {
        entry: advEntrySlash,
        patient: advPatient,
        kind: 'vital',
        number: 1,
        versions: 1,
        content: { vital: 'RR', value: 16 },
        care: at('06:56:02'),
        charted: at('06:56:02'),
        author: NURSE,
        earlier: [],
      },
      {
        entry: advEntryEncodedSlash,
        patient: advPatient,
        kind: 'vital',
        number: 1,
        versions: 1,
        content: { vital: 'RR', value: 17 },
        care: at('06:56:03'),
        charted: at('06:56:03'),
        author: NURSE,
        earlier: [],
      },
      {
        entry: advEntryMidDots,
        patient: advPatient,
        kind: 'vital',
        number: 1,
        versions: 1,
        content: { vital: 'Temp', value: 36.9 },
        care: at('06:57:00'),
        charted: at('06:57:00'),
        author: THERAPIST,
        earlier: [],
      },
    ],
    statements: [
      {
        device: advDevice,
        boot: advBoot,
        sequence: 1,
        at: at('06:55:00'),
        arrived: at('06:55:00'),
        channels: channelsFrom(['HR']),
      },
    ],
    readings: [
      {
        device: advDevice,
        boot: advBoot,
        sequence: 2,
        vital: 'HR',
        collected: at('06:55:10'),
        available: at('06:55:10'),
        arrived: at('06:55:15'),
        value: { kind: 'present', value: 61.5 },
      },
    ],
    missing: [{ device: advDevice, vital: 'HR', from: at('06:55:11'), through: at('06:55:12') }],
  })

  const files = tree(model)
  assertCanonicalTree(files)
  for (const e of model.entries) {
    const p = entryPath(e)
    assert.ok(!p.split('/').includes('..'), `unsafe path segment in ${p}`)
    assert.equal(p.split('/').length, 3)
  }
  assert.deepStrictEqual(parseTree(files), model)

  withTempDir((dir) => {
    writeTreeToDir(dir, files)
    const fromDisk = readTree(dir)
    assert.deepStrictEqual([...fromDisk.entries()], [...files.entries()])
    assert.deepStrictEqual(parseTree(fromDisk), model)
  })
})

test('parseTree strictly rejects tampered, spoofed, malformed, extra, and missing files', () => {
  const base = makeRichModel()
  const baseFiles = tree(base)

  const mutate = (edit: (draft: Map<string, string>) => void): Map<string, string> => {
    const draft = new Map(baseFiles)
    edit(draft)
    return draft
  }

  const replaceIn = (draft: Map<string, string>, path: string, find: string, replacement: string): void => {
    const prev = draft.get(path)
    assert.ok(prev !== undefined, path)
    assert.ok(prev.includes(find), `${path} missing ${JSON.stringify(find)}`)
    draft.set(path, prev.replace(find, replacement))
  }

  const cases: readonly [string, (draft: Map<string, string>) => void][] = [
    ['missing index.txt', (d) => d.delete('index.txt')],
    ['missing statements.txt', (d) => d.delete('monitor/statements.txt')],
    ['missing status.txt', (d) => d.delete('monitor/HR/status.txt')],
    ['missing minute file', (d) => d.delete('monitor/HR/25-01.txt')],
    ['extra stale file at root', (d) => d.set('stale.txt', 'x\n')],
    ['extra dotfile in entries', (d) => d.set('entries/vital/.DS_Store', 'x\n')],
    ['extra unknown entry kind folder', (d) => d.set('entries/other/foo.txt', 'x\n')],
    ['extra unknown monitor vital folder', (d) => d.set('monitor/EtCO2/status.txt', 'x\n')],
    ['extra empty minute file', (d) => d.set('monitor/RR/25-00.txt', 'Vital: RR (Respiratory rate, /min)\nMinute: 25:00\n\nChannel status\n- mon-a: no source (from 25:00:00)\n- mon-b: no source (from 25:00:20)\n\nMissing in this minute\nNone.\n\nReadings\nNone.\n')],
    ['missing trailing newline', (d) => d.set('index.txt', d.get('index.txt')!.slice(0, -1))],
    ['extra trailing blank line', (d) => d.set('index.txt', `${d.get('index.txt')!}\n`)],
    ['CRLF on header lines', (d) => d.set('index.txt', d.get('index.txt')!.replace('\n', '\r\n'))],
    ['wrong vital count in index.txt', (d) => replaceIn(d, 'index.txt', '- vital: 2', '- vital: 9')],
    ['wrong total count in index.txt', (d) => replaceIn(d, 'index.txt', '- total: 3', '- total: 4')],
    ['extra fake late chart entry in index.txt', (d) => replaceIn(d, 'index.txt', 'Late chart entries\n', 'Late chart entries\n- fake | vital | version 1 of 1 (current) | author: x | care: 25:00:00 | charted: 25:00:00 | on time\n')],
    ['missing late chart entry in index.txt', (d) => replaceIn(d, 'index.txt', '- entries/vital/entry-vital-3v.txt | vital | version 2 of 3 (earlier)', '- entries/vital/entry-vital-3v.txt | vital | version 3 of 3 (current)')],
    ['wrong amended chart entry in index.txt', (d) => replaceIn(d, 'index.txt', '3 versions | latest by', '2 versions | latest by')],
    ['wrong monitor channels in index.txt', (d) => replaceIn(d, 'index.txt', '- SpO2 (SpO2, %): sourced (mon-b)', '- SpO2 (SpO2, %): no source')],
    ['malformed run anchor in index.txt', (d) => replaceIn(d, 'index.txt', 'Run anchor: 1700000000123 ms', 'Run anchor: 1700000000123')],
    ['renamed entry file path', (d) => {
      const content = d.get('entries/vital/entry-vital-single.txt')!
      d.delete('entries/vital/entry-vital-single.txt')
      d.set('entries/vital/spoofed.txt', content)
    }],
    ['entry patient mismatch with index.txt', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Patient: synthetic-patient-01', 'Patient: someone-else')],
    ['entry versions mismatch', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Versions: 1', 'Versions: 2')],
    ['entry wrong earlier version number', (d) => replaceIn(d, 'entries/vital/entry-vital-3v.txt', 'Version 2\n', 'Version 3\n')],
    ['entry missing earlier version', (d) => replaceIn(d, 'entries/vital/entry-vital-3v.txt', '\nVersion 2\nAuthor: Synthetic Physician B\nAuthor id: synthetic-physician\nDiscipline: physician\nCare time: 24:56:00.000000001\nCharted time: 24:56:00.000000451 (late by 450 ns)\nVital: Temp (Temperature, °C)\nValue: -12.345 °C\n', '\n')],
    ['entry earlier version fixed field changed', (d) => replaceIn(d, 'entries/vital/entry-vital-3v.txt', 'Vital: Temp (Temperature, °C)\nValue: 36.8', 'Vital: HR (Heart rate, /min)\nValue: 36.8')],
    ['entry charted time before care time', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Care time: 25:00:00\nCharted time: 25:00:00 (on time)', 'Care time: 25:00:05\nCharted time: 25:00:00 (on time)')],
    ['entry wrong lateness label', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Charted time: 25:00:00 (on time)', 'Charted time: 25:00:00 (late by 1 s)')],
    ['spoofed line after note text without | prefix', (d) => replaceIn(d, 'entries/note/entry-note-3v.txt', '| First note version.', '| First note version.\nAuthor: injected')],
    ['note with zero | lines', (d) => replaceIn(d, 'entries/note/entry-note-3v.txt', '| Third note version.', '')],
    ['non-canonical hour padding', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Care time: 25:00:00', 'Care time: 025:00:00')],
    ['non-canonical zero subseconds', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Care time: 25:00:00', 'Care time: 25:00:00.000000000')],
    ['non-canonical trailing zero float', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Value: 0 /min', 'Value: 0.0 /min')],
    ['negative zero float', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Value: 0 /min', 'Value: -0 /min')],
    ['statements wrong count', (d) => replaceIn(d, 'monitor/statements.txt', 'Count: 4', 'Count: 3')],
    ['statements out of canonical order', (d) => {
      const lines = d.get('monitor/statements.txt')!.split('\n')
      const tmp = lines[3]!
      lines[3] = lines[4]!
      lines[4] = tmp
      d.set('monitor/statements.txt', lines.join('\n'))
    }],
    ['statements invalid source', (d) => replaceIn(d, 'monitor/statements.txt', 'HR: sourced', 'HR: maybe')],
    ['status wrong reading count', (d) => replaceIn(d, 'monitor/HR/status.txt', 'Readings: 2', 'Readings: 3')],
    ['status wrong missing seconds', (d) => replaceIn(d, 'monitor/HR/status.txt', 'Missing seconds: 86', 'Missing seconds: 85')],
    ['status span ends before start', (d) => replaceIn(d, 'monitor/HR/status.txt', 'from: 25:00:45 | through: 25:02:10', 'from: 25:02:10 | through: 25:00:45')],
    ['status wrong minute summary count', (d) => replaceIn(d, 'monitor/HR/status.txt', '- 25-00.txt (2 readings, 15 missing s)', '- 25-00.txt (1 readings, 15 missing s)')],
    ['status omits existing minute file', (d) => replaceIn(d, 'monitor/HR/status.txt', '- 25-01.txt (0 readings, 60 missing s)\n', '')],
    ['status lists absent minute file', (d) => replaceIn(d, 'monitor/HR/status.txt', '- 25-02.txt (0 readings, 11 missing s)', '- 25-02.txt (0 readings, 11 missing s)\n- 25-03.txt (0 readings, 0 missing s)')],
    ['minute file header mismatch', (d) => replaceIn(d, 'monitor/HR/25-00.txt', 'Minute: 25:00', 'Minute: 25:01')],
    ['minute file wrong missing clipping', (d) => replaceIn(d, 'monitor/HR/25-00.txt', '25:00:45 through 25:00:59.999999999', '25:00:45 through 25:00:59')],
    ['minute file available before collected', (d) => replaceIn(d, 'monitor/HR/25-00.txt', 'available: 25:00:00.100000000', 'available: 24:59:59')],
    ['minute file wrong reading lateness text', (d) => replaceIn(d, 'monitor/Temp/25-00.txt', 'late by 1 s 350000000 ns', 'on time')],
    ['unquoted field with leading space', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Author: Synthetic Nurse A', 'Author:  Synthetic Nurse A')],
    ['malformed quoted field with trailing space', (d) => replaceIn(d, 'entries/vital/entry-vital-single.txt', 'Entry: entry-vital-single', 'Entry: "entry-vital-single" ')],
  ]

  for (const [label, edit] of cases) {
    assert.throws(() => parseTree(mutate(edit)), Error, `expected parseTree to reject: ${label}`)
  }

  withTempDir((dir) => {
    writeFileSync(resolve(dir, 'index.txt'), Buffer.from([0xff, 0xfe, 0x0a]))
    assert.throws(() => readTree(dir), Error)
  })
})

test('CLI scripts/tree.ts exports atomically, removes stale files, and round-trips against saved JSON', async () => {
  const cliPatient = 'cli-patient'
  const cliDevice = 'cli-monitor'
  const cliBoot = 'cli-boot'
  assert.ok(isPatientId(cliPatient) && isDeviceId(cliDevice) && isBootId(cliBoot))
  const [seq1, seq2, seq3] = [1, 2, 3]
  assert.ok(isSequence(seq1) && isSequence(seq2) && isSequence(seq3))

  const sql = await pgliteSql()
  let now = at('06:56:00')
  const chart = await openChart(
    sql,
    { specId: 'cli-spec', patient: cliPatient, start: at('06:55:00'), end: at('07:05:00') },
    wallTime(1_000_000),
  )
  const service = await startService({ chart, now: () => now, port: 0 })

  try {
    const v1 = parseNewEntry({
      writeId: 'cli-w1',
      patient: cliPatient,
      author: NURSE.id,
      kind: 'vital',
      content: { vital: 'HR', value: '61.5' },
      care: at('06:55:30'),
    })
    assert.ok(v1.ok)
    const takenV1 = await chart.write(v1.value, now)
    assert.ok(takenV1.kind === 'taken')

    now = at('06:57:00')
    const n1 = parseNewEntry({
      writeId: 'cli-w2',
      patient: cliPatient,
      author: PHYSICIAN.id,
      kind: 'note',
      content: { text: 'Initial CLI note\nVersion 1 lookalike' },
      care: null,
    })
    assert.ok(n1.ok)
    const takenN1 = await chart.write(n1.value, now)
    assert.ok(takenN1.kind === 'taken')

    now = at('06:57:30')
    const n2 = parseAmendment({
      writeId: 'cli-w3',
      patient: cliPatient,
      author: THERAPIST.id,
      entry: takenN1.entry.entry,
      replaces: 1,
      kind: 'note',
      content: { text: 'Amended CLI note\r\nwith CRLF and 🩺' },
      care: at('06:56:45'),
    })
    assert.ok(n2.ok)
    const takenN2 = await chart.write(n2.value, now)
    assert.ok(takenN2.kind === 'taken')

    const answers = await chart.writeDeviceBatch(
      [
        {
          kind: 'statement',
          device: cliDevice,
          boot: cliBoot,
          patient: cliPatient,
          sequence: seq1,
          at: at('06:55:00'),
          channels: channelsFrom(['HR', 'SpO2']),
        },
        {
          kind: 'reading',
          device: cliDevice,
          boot: cliBoot,
          patient: cliPatient,
          sequence: seq2,
          vital: 'HR',
          collected: at('06:55:00'),
          available: at('06:55:00'),
          value: { kind: 'present', value: 61.5 },
        },
        {
          kind: 'reading',
          device: cliDevice,
          boot: cliBoot,
          patient: cliPatient,
          sequence: seq3,
          vital: 'SpO2',
          collected: at('06:55:00'),
          available: at('06:55:00'),
          value: { kind: 'absent', reason: 'pending' },
        },
      ],
      now,
    )
    assert.equal(answers.length, 3)

    await withTempDir(async (dir) => {
      const outDir = resolve(dir, 'exported-tree')
      const savedJson = resolve(dir, 'chart.json')

      mkdirSync(resolve(outDir, 'entries/vital'), { recursive: true })
      writeFileSync(resolve(outDir, 'stale.txt'), 'stale root file\n', 'utf8')
      writeFileSync(resolve(outDir, 'entries/vital/ghost.txt'), 'stale nested file\n', 'utf8')

      const { stdout } = await runExecFile(
        process.execPath,
        ['scripts/tree.ts', outDir, service.url, '--save-chart', savedJson],
        { cwd: PKG_ROOT, encoding: 'utf8' },
      )

      const files = readTree(outDir)
      assert.equal(files.has('stale.txt'), false)
      assert.equal(files.has('entries/vital/ghost.txt'), false)
      assert.equal(stdout, `tree: wrote ${files.size} files to ${outDir}\n`)

      const savedParsed = parseReadModel(JSON.parse(readFileSync(savedJson, 'utf8')))
      assert.ok(savedParsed.ok, savedParsed.ok ? '' : savedParsed.reason)
      assert.deepStrictEqual(parseTree(files), savedParsed.value)

      const outDirEnv = resolve(dir, 'exported-via-env')
      await runExecFile(process.execPath, ['scripts/tree.ts', outDirEnv], {
        cwd: PKG_ROOT,
        env: { ...process.env, CHART_SERVICE_URL: service.url },
        encoding: 'utf8',
      })
      assert.deepStrictEqual([...readTree(outDirEnv).entries()], [...files.entries()])

      const linkDir = resolve(dir, 'tree-link')
      symlinkSync(outDir, linkDir)
      for (const badArgs of [
        ['scripts/tree.ts', outDir, service.url, '--save-chart', resolve(outDir, 'chart.json')],
        ['scripts/tree.ts', outDir, service.url, '--save-chart', resolve(outDir, 'nested/chart.json')],
        ['scripts/tree.ts', outDir, service.url, '--save-chart', outDir],
        ['scripts/tree.ts', resolve(outDir, 'sub'), service.url, '--save-chart', outDir],
        ['scripts/tree.ts', outDir, service.url, '--save-chart', resolve(linkDir, 'chart.json')],
      ]) {
        await assert.rejects(runExecFile(process.execPath, badArgs, { cwd: PKG_ROOT, encoding: 'utf8' }))
      }
      assert.deepStrictEqual([...readTree(outDir).entries()], [...files.entries()])

      await assert.rejects(
        runExecFile(process.execPath, ['scripts/tree.ts', '/', service.url], { cwd: PKG_ROOT, encoding: 'utf8' }),
      )
      await assert.rejects(
        runExecFile(process.execPath, ['scripts/tree.ts', resolve(dir, 'fail-dir'), 'http://127.0.0.1:1'], {
          cwd: PKG_ROOT,
          encoding: 'utf8',
        }),
      )
    })
  } finally {
    await service.close()
    await sql.close()
  }
})
