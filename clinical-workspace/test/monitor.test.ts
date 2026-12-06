import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { test } from 'node:test'
import { Scene, Story } from 'foldkit'
import { type BootId, isBootId, isPatientId, parseBatch } from '../src/device.ts'
import { Message, type Model, monitor } from '../src/monitor/monitor.ts'
import { arterialAt } from '../src/monitor/arterial.ts'
import type { Observation } from '../src/observation.ts'
import { availableBetween, decodeRun } from '../src/run.ts'
import { add, formatClock, isPatientTime, type PatientTime, SECOND, seconds } from '../src/time.ts'
import { VITALS } from '../src/vitals.ts'
import { chartDouble } from './link-double.ts'

const capture = new URL('../capture/307caf19/', import.meta.url)
const decoded = decodeRun({
  lens: readFileSync(new URL('lens.npy', capture)),
  catalogue: readFileSync(new URL('catalogue.txt', capture), 'utf8'),
  summary: readFileSync(new URL('summary.txt', capture), 'utf8'),
})
assert.ok(decoded.kind === 'decoded')
const { run } = decoded
const patient = run.packet
assert.ok(isPatientId(patient))
const feed = { start: run.start, end: run.end, channels: run.channels, between: (after: PatientTime | undefined, through: PatientTime) => availableBetween(run, after, through) }
const boot = (id: string): BootId => {
  assert.ok(isBootId(id))
  return id
}
const second = (n: number) => add(run.start, seconds(n))

const observed = (row: string, at: PatientTime) => {
  const channel = run.channels.indexOf(row)
  const o = run.observations.find((x) => x.channel === channel && x.collected === at)
  assert.ok(o !== undefined && o.value.kind === 'present', `${row} at ${formatClock(at)}`)
  return o.value.value
}

const tile = (vital: string) => Scene.selector(`td[data-tile="${vital}"]`)

test('fed the recorded run, the monitor shows heart rate and mean pressure with the observer\'s values, the rest no source, and never filtration', () => {
  const double = chartDouble(patient)
  const m = monitor({ patient, feed, link: double.link, boot: boot('test-boot-1') })
  const later = second(95)
  Scene.scene(
    { update: m.update, view: m.view },
    Scene.given(m.init().model),
    Scene.Subscription.emit(Message.SecondPassed({ now: run.start })),
    Scene.Command.resolve(m.SendBatch, Message.BatchUnanswered()),
    Scene.expect(tile('HR')).toHaveText('not collected'),
    Scene.expect(tile('ABP mean')).toHaveText('not collected'),
    ...['ABP sys', 'ABP dia', 'SpO2', 'RR', 'Temp'].map((vital) => Scene.expect(tile(vital)).toHaveText('no source')),
    Scene.expect(Scene.selector('#clock')).toContainText('06:55:00'),
    Scene.expect(Scene.selector('#feed')).toContainText('recorded synthetic run'),
    Scene.expect(Scene.selector('#feed')).toContainText('Pressure unit assumed mmHg.'),
    Scene.expect(Scene.selector('#feed')).toContainText(patient),
    Scene.expect(Scene.text(/filtration/i)).toBeAbsent(),
    Scene.Subscription.emit(Message.SecondPassed({ now: later })),
    Scene.Command.resolve(m.SendBatch, Message.BatchUnanswered()),
    Scene.expect(tile('HR')).toHaveText(`${Math.round(observed('algebraic/CV/rate/body', later) * 60)} /min`),
    Scene.expect(tile('ABP mean')).toHaveText(`${Math.round(observed('algebraic/CV/blood pressure/systemic arteries', later))} mmHg`),
    Scene.expect(Scene.selector('#feed')).not.toContainText('ended'),
    Scene.Subscription.emit(Message.SecondPassed({ now: run.end })),
    Scene.Command.resolve(m.SendBatch, Message.BatchUnanswered()),
    Scene.expect(Scene.selector('#feed')).toContainText('The recorded feed ended at 07:05:00.'),
  )
})

test('nothing under src/monitor imports anything but observation, device, vitals, time, foldkit and effect', () => {
  const dir = new URL('../src/monitor/', import.meta.url)
  const IMPORT = /^\s*(?:import|export)\b[^'"]*?\bfrom\s*['"]([^'"]+)['"]|\bimport\s*\(\s*['"]([^'"]+)['"]\s*\)|^\s*import\s*['"]([^'"]+)['"]/gm
  const specifiers = readdirSync(dir)
    .filter((file) => file.endsWith('.ts'))
    .flatMap((file) => [...readFileSync(new URL(file, dir), 'utf8').matchAll(IMPORT)].map((m) => `${file}: ${m[1] ?? m[2] ?? m[3]}`))
  assert.ok(specifiers.length > 0, 'the test read no import at all, so it proves nothing')
  const allowed = (specifier: string) =>
    ['../observation.ts', '../device.ts', '../vitals.ts', '../time.ts', 'effect', 'foldkit'].includes(specifier) ||
    /^\.\/[\w-]+\.ts$/.test(specifier) ||
    /^(effect|foldkit)\/[\w/-]+$/.test(specifier)
  assert.deepEqual(specifiers.filter((line) => !allowed(line.slice(line.indexOf(': ') + 2))), [])
})

type Program = ReturnType<typeof monitor>
type Double = ReturnType<typeof chartDouble>

function answerOf(double: Double, m: Program, commands: ReadonlyArray<{ readonly name: string; readonly args?: Record<string, unknown> }>) {
  const pending = commands.find((c) => c.name === 'SendBatch')
  assert.ok(pending?.args !== undefined, 'a batch is in flight')
  const batch = parseBatch(pending.args['batch'])
  assert.ok(batch.ok, batch.ok ? '' : batch.reason)
  return m.messageFor(double.answer(batch.value))
}

const serviceAnswers = (double: Double, m: Program) => (sim: Story.StorySimulation<Model, Message>) =>
  Story.Command.resolve(m.SendBatch, answerOf(double, m, sim.commands))(sim)

const sceneAnswers = (double: Double, m: Program) => (sim: Scene.SceneSimulation<Model, Message>) =>
  Scene.Command.resolve(m.SendBatch, answerOf(double, m, sim.commands))(sim)

test('on a healthy link the monitor states its channels at boot and delivers each second\'s readings in one batch, none late', () => {
  const double = chartDouble(patient)
  const m = monitor({ patient, feed, link: double.link, boot: boot('test-boot-1') })
  Story.story(
    m.update,
    Story.given(m.init().model),
    Story.message(Message.SecondPassed({ now: second(10) })),
    serviceAnswers(double, m),
    Story.model((model: Model) => assert.deepEqual(model.outbox, [], 'every answered message leaves the outbox')),
    Story.message(Message.SecondPassed({ now: second(11) })),
    serviceAnswers(double, m),
    Story.model((model: Model) => assert.deepEqual(model.outbox, [])),
  )
  const held = double.held()
  const [first, ...readings] = held
  assert.ok(first?.kind === 'statement', 'the boot statement comes first')
  assert.equal(first.at, second(10))
  assert.deepEqual(first.channels, { HR: 'sourced', 'ABP sys': 'no source', 'ABP dia': 'no source', 'ABP mean': 'sourced', SpO2: 'no source', RR: 'no source', Temp: 'no source' })
  assert.deepEqual(
    readings.map((r) => (r.kind === 'reading' ? `${r.sequence} ${r.vital} ${formatClock(r.collected)}` : r.kind)),
    ['2 HR 06:55:10', '3 ABP mean 06:55:10', '4 HR 06:55:11', '5 ABP mean 06:55:11'],
  )
  assert.ok(held.every((message) => message.device === held[0]?.device && message.boot === 'test-boot-1' && message.patient === patient))
  const hr = readings.find((r) => r.kind === 'reading' && r.vital === 'HR')
  assert.ok(hr?.kind === 'reading' && hr.value.kind === 'present')
  assert.equal(hr.value.value, observed('algebraic/CV/rate/body', second(10)) * 60, 'heart rate is sent per minute, the exact factor of 60')
  Scene.scene(
    { update: m.update, view: m.view },
    Scene.given(m.init().model),
    Scene.Subscription.emit(Message.SecondPassed({ now: second(12) })),
    sceneAnswers(chartDouble(patient), m),
    Scene.expect(Scene.selector('#link')).toHaveText('Everything delivered to the chart.'),
  )
})

const readingsHeld = (double: Double) =>
  double.held().flatMap((m) => (m.kind === 'reading' ? [`${m.boot} ${m.sequence} ${m.vital} ${formatClock(m.collected)}`] : []))

test('TLC path: a restart within the second of an undelivered reading takes that second\'s reading again', () => {
  const double = chartDouble(patient)
  const before = monitor({ patient, feed, link: double.link, boot: boot('test-boot-1') })
  double.set('down')
  Story.story(
    before.update,
    Story.given(before.init().model),
    Story.message(Message.SecondPassed({ now: second(20) })),
    serviceAnswers(double, before),
    Story.model((model: Model) => assert.equal(model.outbox.length, 3, 'the statement and both readings are held')),
  )
  double.set('up')
  const after = monitor({ patient, feed, link: double.link, boot: boot('test-boot-2') })
  Story.story(after.update, Story.given(after.init().model), Story.message(Message.SecondPassed({ now: second(20) })), serviceAnswers(double, after))
  assert.deepEqual(readingsHeld(double), ['test-boot-2 2 HR 06:55:20', 'test-boot-2 3 ABP mean 06:55:20'])
})

test('a lost answer leaves the batch held; the monitor sends the same messages again and the chart holds each once', () => {
  const double = chartDouble(patient)
  const m = monitor({ patient, feed, link: double.link, boot: boot('test-boot-1') })
  double.set('losing answers')
  Story.story(
    m.update,
    Story.given(m.init().model),
    Story.message(Message.SecondPassed({ now: second(30) })),
    serviceAnswers(double, m),
    Story.model((model: Model) => assert.equal(model.outbox.length, 3, 'nothing answered, nothing let go')),
    (sim: Story.StorySimulation<Model, Message>) => {
      double.set('up')
      return sim
    },
    Story.message(Message.SecondPassed({ now: second(31) })),
    Story.Command.expectHas(m.SendBatch),
    serviceAnswers(double, m),
    Story.model((model: Model) => assert.deepEqual(model.outbox, [])),
  )
  assert.deepEqual(readingsHeld(double), ['test-boot-1 2 HR 06:55:30', 'test-boot-1 3 ABP mean 06:55:30', 'test-boot-1 4 HR 06:55:31', 'test-boot-1 5 ABP mean 06:55:31'])
})

const serviceIs = (double: Double, state: Parameters<Double['set']>[0]) => <S>(sim: S) => {
  double.set(state)
  return sim
}

test('in an outage the monitor holds its messages, says since when, drops its oldest at the cap and keeps reading; back up, it delivers', () => {
  const double = chartDouble(patient)
  const m = monitor({ patient, feed, link: double.link, boot: boot('test-boot-1'), cap: 4 })
  const tick = (n: number) => Scene.Subscription.emit(Message.SecondPassed({ now: second(n) }))
  Scene.scene(
    { update: m.update, view: m.view },
    Scene.given(m.init().model),
    tick(40),
    sceneAnswers(double, m),
    serviceIs(double, 'down'),
    tick(41),
    sceneAnswers(double, m),
    Scene.expect(Scene.selector('#link')).toHaveText('Holding 2 messages. The chart service has not answered since 06:55:40.'),
    Scene.expect(tile('HR')).toHaveText(`${Math.round(observed('algebraic/CV/rate/body', second(41)) * 60)} /min`),
    tick(42),
    sceneAnswers(double, m),
    tick(43),
    sceneAnswers(double, m),
    Scene.expect(Scene.selector('#link')).toHaveText(
      'Holding 4 messages. The chart service has not answered since 06:55:40. The outbox dropped 2 messages when it was full.',
    ),
    Scene.expect(tile('HR')).toHaveText(`${Math.round(observed('algebraic/CV/rate/body', second(43)) * 60)} /min`),
    serviceIs(double, 'up'),
    tick(44),
    sceneAnswers(double, m),
    Scene.expect(Scene.selector('#link')).toHaveText('Everything delivered to the chart. The outbox dropped 4 messages when it was full.'),
  )
  assert.deepEqual(readingsHeld(double), [
    'test-boot-1 2 HR 06:55:40',
    'test-boot-1 3 ABP mean 06:55:40',
    'test-boot-1 8 HR 06:55:43',
    'test-boot-1 9 ABP mean 06:55:43',
    'test-boot-1 10 HR 06:55:44',
    'test-boot-1 11 ABP mean 06:55:44',
  ])
})

test('a message the chart refuses is never sent again, and the monitor counts it in words', () => {
  const double = chartDouble(patient)
  const first = monitor({ patient, feed, link: double.link, boot: boot('test-boot-1') })
  Story.story(first.update, Story.given(first.init().model), Story.message(Message.SecondPassed({ now: second(50) })), serviceAnswers(double, first))
  const reused = monitor({ patient, feed, link: double.link, boot: boot('test-boot-1') })
  Scene.scene(
    { update: reused.update, view: reused.view },
    Scene.given(reused.init().model),
    Scene.Subscription.emit(Message.SecondPassed({ now: second(51) })),
    sceneAnswers(double, reused),
    Scene.expect(Scene.selector('#link')).toHaveText('Every message has its answer from the chart. The chart refused 3 messages.'),
    Scene.Subscription.emit(Message.SecondPassed({ now: second(52) })),
    (sim: Scene.SceneSimulation<Model, Message>) => {
      const pending = sim.commands.find((c) => c.name === 'SendBatch')
      const batch = parseBatch(pending?.args?.['batch'])
      assert.ok(batch.ok)
      assert.deepEqual(batch.value.map((message) => message.sequence), [4, 5], 'the refused messages are not sent again')
      return sim
    },
    sceneAnswers(double, reused),
  )
})

test('the tiles follow the vitals table, so EtCO2 is one more tile, and it has no source', () => {
  const m = monitor({ patient, feed, link: chartDouble(patient).link, boot: boot('test-boot-1'), vitals: [...VITALS, { vital: 'EtCO2', label: 'End-tidal CO2', unit: 'mmHg' }] })
  Scene.scene(
    { update: m.update, view: m.view },
    Scene.given(m.init().model),
    Scene.Subscription.emit(Message.SecondPassed({ now: second(5) })),
    Scene.Command.resolve(m.SendBatch, Message.BatchUnanswered()),
    Scene.expectAll(Scene.all.selector('td[data-tile]')).toHaveCount(VITALS.length + 1),
    Scene.expect(tile('EtCO2')).toHaveText('no source'),
  )
})

const bedsideCapture = new URL('../capture/c273a94e/', import.meta.url)
const bedsideDecoded = decodeRun({
  lens: readFileSync(new URL('lens.npy', bedsideCapture)),
  catalogue: readFileSync(new URL('catalogue.txt', bedsideCapture), 'utf8'),
  summary: readFileSync(new URL('summary.txt', bedsideCapture), 'utf8'),
  lensMetadata: readFileSync(new URL('lens.json', bedsideCapture), 'utf8'),
})
assert.ok(bedsideDecoded.kind === 'decoded')
const bedsideRun = bedsideDecoded.run
const bedsidePatient = bedsideRun.packet
assert.ok(isPatientId(bedsidePatient))
const bedsideFeed = {
  start: bedsideRun.start,
  end: bedsideRun.end,
  channels: bedsideRun.channels,
  lens: bedsideRun.lens,
  periodNs: bedsideRun.periodNs,
  between: (after: PatientTime | undefined, through: PatientTime) => availableBetween(bedsideRun, after, through),
}
const bedsideSecond = (n: number) => add(bedsideRun.start, seconds(n))

test('fed the bedside capture, the monitor derives systolic, diastolic and mean per beat, uses mmHg without assuming it, and keeps SpO2/RR/Temp no source', () => {
  const double = chartDouble(bedsidePatient)
  const m = monitor({ patient: bedsidePatient, feed: bedsideFeed, link: double.link, boot: boot('bedside-boot-1') })
  const abpIdx = bedsideRun.channels.indexOf('algebraic/CV/blood pressure/systemic arteries')
  const abpRows = bedsideRun.observations.filter((o) => o.channel === abpIdx)
  const expectedAt = (n: number) => {
    const t = bedsideSecond(n)
    const status = arterialAt(abpRows.filter((o) => o.collected <= t), t, bedsideRun.periodNs)
    assert.equal(status.kind, 'beat')
    return status.beat
  }
  const b2 = expectedAt(2)
  const b95 = expectedAt(95)
  const b244 = expectedAt(244)

  Scene.scene(
    { update: m.update, view: m.view },
    Scene.given(m.init().model),
    Scene.Subscription.emit(Message.SecondPassed({ now: bedsideRun.start })),
    sceneAnswers(double, m),
    Scene.expect(tile('ABP sys')).toHaveText('waiting for a whole beat'),
    Scene.expect(tile('ABP dia')).toHaveText('waiting for a whole beat'),
    Scene.expect(tile('ABP mean')).toHaveText('waiting for a whole beat'),
    ...['SpO2', 'RR', 'Temp'].map((vital) => Scene.expect(tile(vital)).toHaveText('no source')),
    Scene.expect(Scene.selector('#feed')).not.toContainText('assumed mmHg'),
    Scene.Subscription.emit(Message.SecondPassed({ now: bedsideSecond(1) })),
    sceneAnswers(double, m),
    Scene.expect(tile('ABP sys')).toHaveText('waiting for a whole beat'),
    Scene.Subscription.emit(Message.SecondPassed({ now: bedsideSecond(2) })),
    sceneAnswers(double, m),
    Scene.expect(tile('ABP sys')).toHaveText(`${Math.round(b2.systolic)} mmHg`),
    Scene.expect(tile('ABP dia')).toHaveText(`${Math.round(b2.diastolic)} mmHg`),
    Scene.expect(tile('ABP mean')).toHaveText(`${Math.round(b2.mean)} mmHg`),
    Scene.Subscription.emit(Message.SecondPassed({ now: bedsideSecond(95) })),
    sceneAnswers(double, m),
    Scene.expect(tile('ABP sys')).toHaveText(`${Math.round(b95.systolic)} mmHg`),
    Scene.expect(tile('ABP dia')).toHaveText(`${Math.round(b95.diastolic)} mmHg`),
    Scene.expect(tile('ABP mean')).toHaveText(`${Math.round(b95.mean)} mmHg`),
    Scene.Subscription.emit(Message.SecondPassed({ now: bedsideSecond(244) })),
    sceneAnswers(double, m),
    Scene.expect(tile('ABP sys')).toHaveText(`${Math.round(b244.systolic)} mmHg`),
    Scene.expect(tile('ABP dia')).toHaveText(`${Math.round(b244.diastolic)} mmHg`),
    Scene.expect(tile('ABP mean')).toHaveText(`${Math.round(b244.mean)} mmHg`),
  )

  const held = double.held()
  const [stmt, ...rest] = held
  assert.ok(stmt?.kind === 'statement')
  assert.deepEqual(stmt.channels, {
    HR: 'sourced',
    'ABP sys': 'sourced',
    'ABP dia': 'sourced',
    'ABP mean': 'sourced',
    SpO2: 'no source',
    RR: 'no source',
    Temp: 'no source',
  })
  const perSecond = rest.filter((msg) => msg.kind === 'reading' && msg.collected === bedsideSecond(2))
  assert.deepEqual(
    perSecond.map((msg) => (msg.kind === 'reading' ? msg.vital : '')),
    ['HR', 'ABP sys', 'ABP dia', 'ABP mean'],
  )
})

function syntheticWaveFeed(observations: readonly Observation[], start: PatientTime, end: PatientTime, unit: string | null = 'mmHg') {
  const row = 'algebraic/CV/blood pressure/systemic arteries'
  return {
    start,
    end,
    channels: [row],
    lens: [{ row, windowNs: 10_000_000, statistic: 'sample' as const, unit }],
    periodNs: 10_000_000,
    between: (after: PatientTime | undefined, through: PatientTime) =>
      observations.filter((o) => {
        const at = o.value.kind === 'pending' ? o.collected : o.available
        return (after === undefined || at > after) && at <= through
      }),
  }
}

test('on a known synthetic wave, the monitor reports the wave systolic, diastolic and mean, and shows no number before beat 1 or across an interruption', () => {
  const start = 24_900 * SECOND
  assert.ok(isPatientTime(start))
  const atMs = (ms: number): PatientTime => {
    const t = start + ms * 1_000_000
    assert.ok(isPatientTime(t))
    return t
  }
  const observations: Observation[] = []
  for (let ms = 0; ms <= 9_000; ms += 10) {
    const t = atMs(ms)
    if (ms >= 3_500 && ms <= 4_200) {
      observations.push({ channel: 0, collected: t, available: t, value: { kind: 'invalid signal' } })
    } else {
      const val = 100 - 26 * Math.cos((2 * Math.PI * ms) / 1000)
      observations.push({ channel: 0, collected: t, available: t, value: { kind: 'present', value: val } })
    }
  }
  const double = chartDouble(patient)
  const m = monitor({ patient, feed: syntheticWaveFeed(observations, start, atMs(9_000)), link: double.link, boot: boot('wave-boot-1') })

  Scene.scene(
    { update: m.update, view: m.view },
    Scene.given(m.init().model),
    Scene.Subscription.emit(Message.SecondPassed({ now: atMs(0) })),
    sceneAnswers(double, m),
    Scene.expect(tile('ABP sys')).toHaveText('waiting for a whole beat'),
    Scene.expect(tile('ABP dia')).toHaveText('waiting for a whole beat'),
    Scene.expect(tile('ABP mean')).toHaveText('waiting for a whole beat'),
    Scene.Subscription.emit(Message.SecondPassed({ now: atMs(3_000) })),
    sceneAnswers(double, m),
    Scene.expect(tile('ABP sys')).toHaveText('126 mmHg'),
    Scene.expect(tile('ABP dia')).toHaveText('74 mmHg'),
    Scene.expect(tile('ABP mean')).toHaveText('100 mmHg'),
    Scene.Subscription.emit(Message.SecondPassed({ now: atMs(4_000) })),
    sceneAnswers(double, m),
    Scene.expect(tile('ABP sys')).toHaveText('invalid signal'),
    Scene.expect(tile('ABP dia')).toHaveText('invalid signal'),
    Scene.expect(tile('ABP mean')).toHaveText('invalid signal'),
    Scene.Subscription.emit(Message.SecondPassed({ now: atMs(5_000) })),
    sceneAnswers(double, m),
    Scene.expect(tile('ABP sys')).toHaveText('waiting for a whole beat after interruption'),
    Scene.Subscription.emit(Message.SecondPassed({ now: atMs(8_000) })),
    sceneAnswers(double, m),
    Scene.expect(tile('ABP sys')).toHaveText('126 mmHg'),
    Scene.expect(tile('ABP dia')).toHaveText('74 mmHg'),
    Scene.expect(tile('ABP mean')).toHaveText('100 mmHg'),
  )

  const at3s = double.held().filter((msg) => msg.kind === 'reading' && msg.collected === atMs(3_000))
  const byVital = Object.fromEntries(at3s.map((msg) => [msg.kind === 'reading' ? msg.vital : '', msg.kind === 'reading' && msg.value.kind === 'present' ? msg.value.value : NaN]))
  assert.ok(Math.abs(byVital['ABP sys']! - 126) < 0.05)
  assert.ok(Math.abs(byVital['ABP dia']! - 74) < 0.05)
  assert.ok(Math.abs(byVital['ABP mean']! - 100) < 0.05)
})

test('an unsupported pressure unit from lens.json is never silently displayed as mmHg', () => {
  const start = 24_900 * SECOND
  assert.ok(isPatientTime(start))
  const obs: Observation[] = [{ channel: 0, collected: start, available: start, value: { kind: 'present', value: 13.3 } }]
  const m = monitor({ patient, feed: syntheticWaveFeed(obs, start, add(start, seconds(1)), 'kPa'), link: chartDouble(patient).link, boot: boot('unit-boot-1') })
  Scene.scene(
    { update: m.update, view: m.view },
    Scene.given(m.init().model),
    Scene.Subscription.emit(Message.SecondPassed({ now: start })),
    Scene.Command.resolve(m.SendBatch, Message.BatchUnanswered()),
    ...['ABP sys', 'ABP dia', 'ABP mean'].map((vital) => Scene.expect(tile(vital)).toHaveText('no source')),
    Scene.expect(Scene.selector('#waveform-status')).toHaveText('no waveform source'),
  )
})

test('legacy 1 Hz capture shows no waveform source, while bedside capture renders a live SVG trace whose sub-second sweep leaves 1 Hz tiles untouched', () => {
  const legacyDouble = chartDouble(patient)
  const legacy = monitor({ patient, feed, link: legacyDouble.link, boot: boot('legacy-wave-1') })
  Scene.scene(
    { update: legacy.update, view: legacy.view },
    Scene.given(legacy.init().model),
    Scene.Subscription.emit(Message.SecondPassed({ now: second(10) })),
    sceneAnswers(legacyDouble, legacy),
    Scene.expect(Scene.selector('#waveform-status')).toHaveText('no waveform source'),
    Scene.expect(Scene.selector('#waveform-svg')).toBeAbsent(),
  )

  const double = chartDouble(bedsidePatient)
  const m = monitor({ patient: bedsidePatient, feed: bedsideFeed, link: double.link, boot: boot('bedside-wave-1') })
  const t10 = bedsideSecond(10)
  const t10Half = t10 + 450_000_000
  assert.ok(isPatientTime(t10Half))
  let tilesAt10 = { seq: 0, outbox: 0, now: null as PatientTime | null }
  Story.story(
    m.update,
    Story.given(m.init().model),
    Story.message(Message.SecondPassed({ now: t10 })),
    serviceAnswers(double, m),
    Story.model((model: Model) => {
      tilesAt10 = { seq: model.sequence, outbox: model.outbox.length, now: model.now }
    }),
    Story.message(Message.WaveformAdvanced({ at: t10Half })),
    Story.model((model: Model) => {
      assert.equal(model.sequence, tilesAt10.seq)
      assert.equal(model.outbox.length, tilesAt10.outbox)
      assert.equal(model.now, tilesAt10.now)
      assert.equal(model.waveform.head, t10Half)
    }),
  )
  const sceneDouble = chartDouble(bedsidePatient)
  const ms = monitor({ patient: bedsidePatient, feed: bedsideFeed, link: sceneDouble.link, boot: boot('bedside-wave-2') })
  Scene.scene(
    { update: ms.update, view: ms.view },
    Scene.given(ms.init().model),
    Scene.Subscription.emit(Message.SecondPassed({ now: t10 })),
    sceneAnswers(sceneDouble, ms),
    Scene.expect(Scene.selector('#waveform-svg')).toExist(),
    Scene.expectAll(Scene.all.selector('path[data-waveform="segment"]')).toHaveCount(1),
    Scene.Subscription.emit(Message.WaveformAdvanced({ at: t10Half })),
    Scene.expect(Scene.selector('#clock')).toHaveText('Patient time 06:55:10'),
    Scene.expectAll(Scene.all.selector('path[data-waveform="segment"]')).toHaveCount(1),
  )
})

test('waveform strip splits into disjoint SVG segments across an interruption in recorded mode', () => {
  const start = 24_900 * SECOND
  assert.ok(isPatientTime(start))
  const atMs = (ms: number): PatientTime => {
    const t = start + ms * 1_000_000
    assert.ok(isPatientTime(t))
    return t
  }
  const observations: Observation[] = []
  for (let ms = 0; ms <= 4_000; ms += 10) {
    const t = atMs(ms)
    if (ms >= 1_500 && ms <= 2_200) {
      observations.push({ channel: 0, collected: t, available: t, value: { kind: 'invalid signal' } })
    } else {
      observations.push({ channel: 0, collected: t, available: t, value: { kind: 'present', value: 100 - 20 * Math.cos((2 * Math.PI * ms) / 1000) } })
    }
  }
  const double = chartDouble(patient)
  const m = monitor({ patient, feed: syntheticWaveFeed(observations, start, atMs(4_000)), link: double.link, boot: boot('gap-wave-1') })
  Scene.scene(
    { update: m.update, view: m.view },
    Scene.given(m.init().model),
    Scene.Subscription.emit(Message.SecondPassed({ now: atMs(4_000) })),
    sceneAnswers(double, m),
    Scene.expectAll(Scene.all.selector('path[data-waveform="segment"]')).toHaveCount(2),
  )
})

test('live SSE monitor handles header, 100 Hz waveform batches, pace controls, chart outage retry, reconnect, end seal and engine fault', () => {
  const start = 24_900 * SECOND
  assert.ok(isPatientTime(start))
  const atMs = (ms: number): PatientTime => {
    const t = start + ms * 1_000_000
    assert.ok(isPatientTime(t))
    return t
  }
  const livePatient = 'synthetic-live-patient'
  assert.ok(isPatientId(livePatient))
  const header = {
    specId: 'live-spec-1',
    lens: 'bedside',
    periodNs: 10_000_000,
    channels: [
      { row: 'algebraic/CV/rate/body', method: 'synthetic heart rate', unit: '1/s', windowNs: 10_000_000, statistic: 'sample' as const },
      { row: 'algebraic/CV/blood pressure/systemic arteries', method: 'synthetic arterial line', unit: 'mmHg', windowNs: 10_000_000, statistic: 'sample' as const },
    ],
    runIdentity: livePatient,
    lensDigest: 'live-lens-digest',
    timeNs: start,
    pace: 1 as const,
  }
  const batchObs: Observation[] = []
  for (let ms = 0; ms <= 3_020; ms += 10) {
    const t = atMs(ms)
    batchObs.push({ channel: 0, collected: t, available: t, value: { kind: 'present', value: 1.2 } })
    batchObs.push({ channel: 1, collected: t, available: t, value: { kind: 'present', value: 100 - 24 * Math.cos((2 * Math.PI * ms) / 1000) } })
  }

  const paceCalls: string[] = []
  const control = {
    setPace: async (command: string) => {
      paceCalls.push(command)
      return { kind: 'ok' as const, timeNs: atMs(3_020), pace: command === 'pause' ? 0 : 4 }
    },
  }
  const double = chartDouble(livePatient)
  const m = monitor({
    stream: { url: 'http://127.0.0.1:18080', control },
    link: double.link,
    boot: boot('live-boot-1'),
  })

  Scene.scene(
    { update: m.update, view: m.view },
    Scene.given(m.init().model),
    Scene.expect(Scene.selector('#feed')).toContainText('Connecting to live synthetic stream'),
    Scene.expect(Scene.selector('#pace')).toHaveText('Pace: connecting'),
    Scene.Subscription.emit(Message.StreamHeader({ header })),
    Scene.expect(Scene.selector('#feed')).toContainText('live synthetic stream (bedside lens, pace 1x)'),
    Scene.expect(Scene.selector('#pace-toggle')).toHaveText('Pause'),
    Scene.Subscription.emit(Message.StreamBatch({ timeNs: atMs(3_020), observations: batchObs })),
    sceneAnswers(double, m),
    Scene.expect(tile('HR')).toHaveText('72 /min'),
    Scene.expect(tile('ABP sys')).toHaveText('124 mmHg'),
    Scene.expect(tile('ABP dia')).toHaveText('76 mmHg'),
    Scene.expect(tile('ABP mean')).toHaveText('100 mmHg'),
    Scene.expect(Scene.selector('#waveform-svg')).toExist(),
    Scene.expectAll(Scene.all.selector('path[data-waveform="segment"]')).toHaveCount(1),
    Scene.click(Scene.selector('#pace-toggle')),
    Scene.Command.resolve(m.SetPace, Message.PaceAnswered({ timeNs: atMs(3_020), pace: 0 })),
    Scene.expect(Scene.selector('#pace')).toHaveText('Pace: paused'),
    Scene.expect(Scene.selector('#pace-toggle')).toHaveText('Resume'),
    Scene.click(Scene.selector('#pace-4')),
    Scene.Command.resolve(m.SetPace, Message.PaceAnswered({ timeNs: atMs(3_020), pace: 4 })),
    Scene.expect(Scene.selector('#pace')).toHaveText('Pace: 4x'),
    serviceIs(double, 'down'),
    Scene.Subscription.emit(Message.StreamDisconnected({ reason: 'live stream interrupted' })),
    Scene.expect(Scene.selector('#feed')).toContainText('live stream interrupted'),
    Scene.Subscription.emit(Message.StreamHeader({ header: { ...header, timeNs: atMs(4_000), pace: 4 } })),
    Scene.Subscription.emit(Message.StreamEnded({ timeNs: atMs(4_000), pace: 4, seal: 'deadbeef12345678' })),
    sceneAnswers(double, m),
    Scene.expect(Scene.selector('#feed')).toContainText('The live stream ended at 06:55:04 (seal deadbeef1234).'),
    Scene.expect(Scene.selector('#link')).toContainText('Holding'),
    serviceIs(double, 'up'),
    Scene.Subscription.emit(Message.RetryLink()),
    sceneAnswers(double, m),
    Scene.expect(Scene.selector('#link')).toHaveText('Everything delivered to the chart.'),
  )
  assert.equal(double.held().filter((msg) => msg.kind === 'statement').length, 1, 'reconnect on same run keeps one boot statement')

  const faultDouble = chartDouble(livePatient)
  const mf = monitor({ stream: { url: 'http://127.0.0.1:18080', control }, link: faultDouble.link, boot: boot('live-boot-2') })
  Scene.scene(
    { update: mf.update, view: mf.view },
    Scene.given(mf.init().model),
    Scene.Subscription.emit(Message.StreamHeader({ header })),
    Scene.Subscription.emit(Message.StreamFaulted({ timeNs: atMs(1_500), pace: 1, reason: 'floor fault at 1.5 s' })),
    sceneAnswers(faultDouble, mf),
    Scene.expect(Scene.selector('#feed')).toContainText('Stopped by an engine fault at 06:55:01: floor fault at 1.5 s'),
    Scene.expect(Scene.text(/death|crash/i)).toBeAbsent(),
  )
})
