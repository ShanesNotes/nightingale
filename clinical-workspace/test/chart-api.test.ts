import assert from 'node:assert/strict'
import { test } from 'node:test'
import { parseAmendment, parseNewEntry, parseReadModel, parseVersions, parseWriteResult, ROSTER } from '../src/chart-api.ts'

const nurse = ROSTER.find((c) => c.discipline === 'nurse')!
const at = (seconds: number) => 24_900_000_000_000 + seconds * 1_000_000_000

const v1 = {
  entry: 'test-entry-1',
  patient: 'test-patient',
  kind: 'vital',
  number: 1,
  content: { vital: 'RR', value: 17 },
  care: at(60),
  charted: at(70),
  author: nurse,
}

const version = {
  ...v1,
  number: 2,
  content: { vital: 'RR', value: 18 },
  charted: at(95),
}

const readModel = {
  run: { specId: 'test-spec', patient: 'test-patient', start: at(0), end: at(600), anchor: 1_000_000 },
  now: at(120),
  entries: [{ ...version, versions: 2, earlier: [v1] }],
  readings: [
    {
      device: 'test-monitor',
      boot: 'test-boot',
      sequence: 2,
      vital: 'HR',
      collected: at(1),
      available: at(1),
      arrived: at(3),
      value: { kind: 'present', value: 61.5 },
    },
  ],
  statements: [
    {
      device: 'test-monitor',
      boot: 'test-boot',
      sequence: 1,
      at: at(0),
      arrived: at(3),
      channels: { HR: 'sourced', 'ABP sys': 'no source', 'ABP dia': 'no source', 'ABP mean': 'sourced', SpO2: 'no source', RR: 'no source', Temp: 'no source' },
    },
  ],
  missing: [{ device: 'test-monitor', vital: 'ABP mean', from: at(1), through: at(2) }],
}

test('a new entry and an amendment parse from what the workspace sends', () => {
  assert.deepEqual(parseNewEntry({ writeId: 'test-write-1', patient: 'test-patient', author: nurse.id, kind: 'vital' as const, content: { vital: 'RR', value: '18' }, care: null }), {
    ok: true,
    value: { operation: 'new entry', writeId: 'test-write-1', patient: 'test-patient', author: nurse.id, kind: 'vital' as const, content: { vital: 'RR', value: 18 }, care: { kind: 'now' } },
  })
  const amendment = { writeId: 'test-write-2', patient: 'test-patient', author: nurse.id, entry: 'test-entry-1', replaces: 1, kind: 'vital', content: { vital: 'RR', value: '19.5' }, care: at(60) }
  assert.deepEqual(parseAmendment(amendment), {
    ok: true,
    value: {
      operation: 'amendment',
      kind: 'vital',
      writeId: 'test-write-2',
      patient: 'test-patient',
      author: nurse.id,
      entry: 'test-entry-1',
      replaces: 1,
      content: { vital: 'RR', value: 19.5 },
      care: { kind: 'at', at: at(60) },
    },
  })
})

test('empty or invalid value text is refused at the boundary, never parsed as zero', () => {
  for (const text of ['', '   ', 'twelve', '12 bpm']) {
    const parsed = parseNewEntry({ writeId: 'test-write-1', patient: 'test-patient', author: nurse.id, kind: 'vital' as const, content: { vital: 'HR', value: text }, care: null })
    assert.deepEqual(parsed.ok ? undefined : parsed.refusal, { kind: 'content does not fit kind', reason: 'The value is not a number' }, JSON.stringify(text))
  }
})

test('the read model, the versions of an entry and a write result parse back unchanged', () => {
  assert.deepEqual(parseReadModel(JSON.parse(JSON.stringify(readModel))), { ok: true, value: readModel })
  assert.deepEqual(parseVersions([version, { ...version, number: 1, content: { ...version.content, value: 17 } }]), { ok: true, value: [version, { ...version, number: 1, content: { ...version.content, value: 17 } }] })
  const taken = { kind: 'taken', entry: { ...version, versions: 2, earlier: [v1] } }
  assert.deepEqual(parseWriteResult(taken), { ok: true, value: taken })
  for (const kind of ['care time after now', 'write id reused with other content']) {
    const refused = { kind: 'refused', refusal: { kind } }
    assert.deepEqual(parseWriteResult(refused), { ok: true, value: refused }, kind)
  }
})

test('a content the workspace could not have sent is refused as malformed at the boundary', () => {
  const entry = { writeId: 'test-write-1', patient: 'test-patient', author: nurse.id, kind: 'vital' as const, content: { vital: 'RR', value: '18' }, care: null }
  const amendment = { ...entry, entry: 'test-entry-1', replaces: 1 }
  const newEntries: Record<string, unknown> = {
    'not an object': '18',
    'no write id': { ...entry, writeId: undefined },
    'an author off the roster': { ...entry, author: 'someone' },
    'no author': { ...entry, author: undefined },
    'a vital the table lacks': { ...entry, content: { ...entry.content, vital: 'EtCO2' } },
    'a value sent as a number': { ...entry, content: { ...entry.content, value: 18 } },
    'a care time as clock text': { ...entry, care: '06:56:00' },
    'no patient': { ...entry, patient: '' },
  }
  for (const [name, content] of Object.entries(newEntries)) assert.equal(parseNewEntry(content).ok, false, name)
  const amendments = { 'replaces version zero': { ...amendment, replaces: 0 }, 'no entry': { ...amendment, entry: '' }, 'no write id': { ...amendment, writeId: '' } }
  for (const [name, content] of Object.entries(amendments)) {
    assert.equal(parseAmendment(content).ok, false, name)
  }
  assert.equal(parseWriteResult({ kind: 'refused', refusal: { kind: 'too late' } }).ok, false, 'an unknown refusal kind')
  assert.equal(parseReadModel({ ...readModel, readings: [{ ...readModel.readings[0], value: { kind: 'present', value: null } }] }).ok, false, 'a reading without its value')

  const validEntry = { ...version, versions: 2, earlier: [v1] }
  const v3 = { ...version, number: 3 }
  const badEntries: Record<string, unknown> = {
    'charted before care': { ...v1, versions: 1, earlier: [], charted: at(59) },
    'current number differs from versions': { ...validEntry, versions: 3 },
    'missing earlier': { ...version, versions: 2 },
    'wrong earlier length': { ...validEntry, earlier: [] },
    'skipped version number': { ...v3, versions: 3, earlier: [v1, v3] },
    'reversed earlier versions': { ...v3, versions: 3, earlier: [version, v1] },
    'different entry id in earlier': { ...validEntry, earlier: [{ ...v1, entry: 'test-entry-2' }] },
    'different patient in earlier': { ...validEntry, earlier: [{ ...v1, patient: 'other-patient' }] },
    'wrong kind in earlier': { ...validEntry, earlier: [{ ...v1, kind: 'note', content: { text: 'Wrong kind.' } }] },
    'changed fixed field in earlier': { ...validEntry, earlier: [{ ...v1, content: { vital: 'HR', value: 60 } }] },
  }
  for (const [name, bad] of Object.entries(badEntries)) {
    assert.equal(parseReadModel({ ...readModel, entries: [bad] }).ok, false, name)
  }
  assert.equal(parseVersions([{ ...v1, charted: at(59) }]).ok, false, 'parseVersions refuses charted before care')
})
