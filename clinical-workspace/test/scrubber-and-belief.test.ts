import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { Scene, Story } from 'foldkit'
import { parseBeliefSnapshots, signBeliefMessage } from '../src/belief.ts'
import { parseAmendment, parseNewEntry, parseReadModel, ROSTER } from '../src/chart-api.ts'
import { openChart, pgliteSql } from '../src/chart.ts'
import { isBootId, isPatientId, parseBatch } from '../src/device.ts'
import { Message as MonitorMessage, monitor } from '../src/monitor/monitor.ts'
import { type Feed, recordedMonitorSnapshotAt } from '../src/monitor/snapshot.ts'
import type { Observation } from '../src/observation.ts'
import { availableBetween, decodeRun } from '../src/run.ts'
import { startService } from '../src/service.ts'
import { add, isPatientTime, parseAsOfClock, type PatientTime, seconds, wallTime } from '../src/time.ts'
import { beliefPath, debriefStateSnapshot, tree } from '../src/tree.ts'
import { VITALS } from '../src/vitals.ts'
import { FetchChart, FetchChartAsOf, init, Message, type Model, update } from '../src/workspace/program.ts'
import { makeView } from '../src/workspace/view.ts'
import { readModel } from './fixtures.ts'
import { chartDouble } from './link-double.ts'
import { parseTree } from './tree-parser.ts'

const [NURSE, PHYSICIAN] = [ROSTER[0]!, ROSTER[1]!]
const hex = (s: string) => createHash('sha256').update(s).digest('hex')

const at = (clock: string): PatientTime => {
  const t = parseAsOfClock(clock)
  assert.ok(t !== undefined, clock)
  return t
}

const bindingFor = (clock: string) => ({
  engine_commit: '2204ed18',
  model_hash: hex('model'),
  packet_hashes_digest: hex('packets'),
  artifact_digest: hex('artifact'),
  frozen_digest: hex('frozen'),
  snapshot_digest: hex(`snap-${clock}`),
  as_of_ns: String(at(clock)),
  non_clinical_notice: 'Synthetic replay belief fixture; never clinical care.',
})

function syntheticBedsideFeed(start: PatientTime, end: PatientTime): Feed {
  const hrRow = 'algebraic/CV/rate/body'
  const abpRow = 'algebraic/CV/blood pressure/systemic arteries'
  const observations: Observation[] = []
  for (let ms = 0; start + ms * 1_000_000 <= end; ms += 10) {
    const collected = start + ms * 1_000_000
    assert.ok(isPatientTime(collected))
    const delayedHr = ms >= 8_000 && ms < 12_000
    const availableHr = delayedHr ? add(start, seconds(15)) : collected
    const hrVal = ms < 8_000 ? 1.0 : 1.5
    if (ms % 1_000 === 0) {
      observations.push({ channel: 0, collected, available: availableHr, value: { kind: 'present', value: hrVal } })
    }
    const pulse = ms < 10_000 ? 20 : 34
    const mean = ms < 10_000 ? 96 : 84
    observations.push({
      channel: 1,
      collected,
      available: collected,
      value: { kind: 'present', value: mean - pulse * Math.cos((2 * Math.PI * ms) / 1_000) },
    })
  }
  return {
    start,
    end,
    channels: [hrRow, abpRow],
    lens: [
      { row: hrRow, windowNs: 1_000_000_000, statistic: 'sample', unit: '1/s' },
      { row: abpRow, windowNs: 10_000_000, statistic: 'sample', unit: 'mmHg' },
    ],
    periodNs: 10_000_000,
    between: (after, through) =>
      observations.filter((obs) => {
        const released = obs.value.kind === 'pending' ? obs.collected : obs.available
        return (after === undefined || released > after) && released <= through
      }),
  }
}

test('as_of(t) scrubber over PGlite and HTTP preserves strict charted_ns and max(available_ns, arrived_ns) causal isolation across forward and backward scrubs', async () => {
  const patient = 'synthetic-scrub-patient'
  assert.ok(isPatientId(patient))
  const start = at('06:55:00')
  const end = at('06:55:30')
  const feed = syntheticBedsideFeed(start, end)
  const sql = await pgliteSql()
  let liveNow = at('06:55:25')
  const chart = await openChart(sql, { specId: 'scrub-spec', patient, start, end }, wallTime(1_000_000))
  const service = await startService({ chart, now: () => liveNow, port: 0 })

  try {
    const channels = {
      HR: 'sourced',
      'ABP sys': 'no source',
      'ABP dia': 'no source',
      'ABP mean': 'no source',
      SpO2: 'no source',
      RR: 'no source',
      Temp: 'no source',
    }
    const devMsgs1 = parseBatch([
      { kind: 'statement', device: 'bedside-mon', boot: 'b1', patient, sequence: 1, at: at('06:55:00'), channels },
      { kind: 'reading', device: 'bedside-mon', boot: 'b1', patient, sequence: 2, vital: 'HR', collected: at('06:55:05'), available: at('06:55:05'), value: { kind: 'present', value: 60 } },
      { kind: 'reading', device: 'bedside-mon', boot: 'b1', patient, sequence: 3, vital: 'HR', collected: at('06:55:09'), available: at('06:55:16'), value: { kind: 'present', value: 88 } },
    ])
    assert.ok(devMsgs1.ok)
    await chart.writeDeviceBatch(devMsgs1.value, at('06:55:05'))

    const devMsgsDelayedArrival = parseBatch([
      { kind: 'reading', device: 'bedside-mon', boot: 'b1', patient, sequence: 4, vital: 'HR', collected: at('06:55:08'), available: at('06:55:08'), value: { kind: 'present', value: 90 } },
    ])
    assert.ok(devMsgsDelayedArrival.ok)
    await chart.writeDeviceBatch(devMsgsDelayedArrival.value, at('06:55:15'))

    const rrV1 = parseNewEntry({
      writeId: 'scrub-w1',
      patient,
      author: NURSE.id,
      kind: 'vital',
      content: { vital: 'RR', value: '18' },
      care: at('06:55:04'),
    })
    assert.ok(rrV1.ok)
    const takenRr = await chart.write(rrV1.value, at('06:55:06'))
    assert.equal(takenRr.kind, 'taken')

    const rrV2 = parseAmendment({
      writeId: 'scrub-w2',
      patient,
      author: PHYSICIAN.id,
      entry: takenRr.entry.entry,
      replaces: 1,
      kind: 'vital',
      content: { vital: 'RR', value: '22' },
      care: at('06:55:04'),
    })
    assert.ok(rrV2.ok)
    assert.equal((await chart.write(rrV2.value, at('06:55:20'))).kind, 'taken')

    const lateNote = parseNewEntry({
      writeId: 'scrub-w3',
      patient,
      author: PHYSICIAN.id,
      kind: 'note',
      content: { text: 'Retrospective note about 06:55:07 charted at 06:55:20.' },
      care: at('06:55:07'),
    })
    assert.ok(lateNote.ok)
    assert.equal((await chart.write(lateNote.value, at('06:55:20'))).kind, 'taken')

    const fetchAsOf = async (instant: PatientTime) => {
      const res = await fetch(`${service.url}/api/chart?as_of=${instant}`)
      assert.equal(res.status, 200)
      const parsed = parseReadModel(await res.json())
      assert.ok(parsed.ok, parsed.ok ? '' : parsed.reason)
      return parsed.value
    }

    assert.equal((await fetch(`${service.url}/api/chart?as_of=-5`)).status, 400)
    assert.equal((await fetch(`${service.url}/api/chart?as_of=not-a-time`)).status, 400)

    const m10First = await fetchAsOf(at('06:55:10'))
    assert.deepEqual(m10First.readings.map((r) => [r.sequence, r.value.kind === 'present' ? r.value.value : 0]), [[2, 60]])
    assert.equal(m10First.entries.length, 1)
    assert.equal(m10First.entries[0]?.kind === 'vital' ? m10First.entries[0].content.value : null, 18)
    assert.equal(m10First.entries[0]?.versions, 1)

    const mBefore15 = await fetchAsOf(at('06:55:14.999999999'))
    assert.deepEqual(mBefore15.readings.map((r) => r.sequence), [2])

    const m15 = await fetchAsOf(at('06:55:15'))
    assert.deepEqual(m15.readings.map((r) => r.sequence), [2, 4])
    assert.equal(m15.entries.length, 1)

    const m16 = await fetchAsOf(at('06:55:16'))
    assert.deepEqual(m16.readings.map((r) => r.sequence), [2, 4, 3])

    const m20 = await fetchAsOf(at('06:55:20'))
    assert.equal(m20.entries.length, 2)
    const rrAt20 = m20.entries.find((e) => e.kind === 'vital')
    assert.ok(rrAt20?.kind === 'vital')
    assert.equal(rrAt20.content.value, 22)
    assert.equal(rrAt20.versions, 2)

    const m10Rewound = await fetchAsOf(at('06:55:10'))
    assert.deepStrictEqual(m10Rewound, m10First)
    assert.deepStrictEqual(
      [...tree(m10Rewound, { encounter: true }).entries()],
      [...tree(m10First, { encounter: true }).entries()],
    )

    const viewWithFeed = makeView(VITALS, { feed })
    const initialLive = await fetchAsOf(liveNow)
    const started = update(init().model, Message.GotChart({ chart: initialLive, at: wallTime(2_000_000) })).model

    Scene.scene(
      { update, view: viewWithFeed },
      Scene.given(started),
      Scene.expect(Scene.selector('#as-of-scrubber')).toBeAbsent(),
      Scene.expect(Scene.selector('#debrief-monitor')).toBeAbsent(),
      Scene.click('#enter-debrief'),
      Scene.Command.expectExact(FetchChartAsOf({ asOf: liveNow })),
      Scene.Command.resolve(FetchChartAsOf, Message.GotChartAsOf({ chart: initialLive, asOf: liveNow, at: wallTime(2_001_000) })),
      Scene.expect(Scene.selector('#as-of-scrubber')).toExist(),
      Scene.expect(Scene.selector('#chart')).toBeDisabled(),
      Scene.expect(Scene.selector('#chart-note')).toBeDisabled(),
      Scene.type('#as-of-clock', '06:55:10'),
      Scene.click('#as-of-go'),
      Scene.Command.expectExact(FetchChartAsOf({ asOf: at('06:55:10') })),
      Scene.Command.resolve(FetchChartAsOf, Message.GotChartAsOf({ chart: m10First, asOf: at('06:55:10'), at: wallTime(2_002_000) })),
      Scene.expect(Scene.selector('#as-of-status')).toContainText('06:55:10'),
      Scene.expect(Scene.selector('td[data-cell="RR charted 06:55"]')).toContainText('18 /min'),
      Scene.expect(Scene.selector('td[data-cell="RR charted 06:55"]')).not.toContainText('edited'),
      Scene.expect(Scene.selector('#note-list')).toHaveText('No notes charted yet.'),
      Scene.expect(Scene.selector('td[data-cell="HR monitor 06:55"]')).toContainText('60 /min'),
      Scene.expect(Scene.selector('td[data-cell="HR monitor 06:55"]')).not.toContainText('late'),
      Scene.expect(Scene.selector('td[data-debrief-tile="HR"]')).toHaveText('60 /min'),
      Scene.expect(Scene.selector('td[data-debrief-tile="ABP sys"]')).toHaveText('116 mmHg'),
      Scene.expect(Scene.selector('td[data-debrief-tile="ABP dia"]')).toHaveText('76 mmHg'),
      Scene.expect(Scene.selector('#debrief-waveform-svg')).toExist(),
      Scene.click('#as-of-fwd-10'),
      Scene.Command.expectExact(FetchChartAsOf({ asOf: at('06:55:20') })),
      Scene.Command.resolve(FetchChartAsOf, Message.GotChartAsOf({ chart: m20, asOf: at('06:55:20'), at: wallTime(2_003_000) })),
      Scene.expect(Scene.selector('td[data-cell="RR charted 06:55"]')).toContainText('22 /min'),
      Scene.expect(Scene.selector('td[data-cell="RR charted 06:55"]')).toContainText('edited'),
      Scene.expect(Scene.selector('#note-list')).toContainText('Retrospective note about 06:55:07'),
      Scene.expect(Scene.selector('td[data-cell="HR monitor 06:55"]')).toContainText('1 late'),
      Scene.expect(Scene.selector('td[data-debrief-tile="HR"]')).toHaveText('90 /min'),
      Scene.expect(Scene.selector('td[data-debrief-tile="ABP sys"]')).toHaveText('118 mmHg'),
      Scene.expect(Scene.selector('td[data-debrief-tile="ABP dia"]')).toHaveText('50 mmHg'),
      Scene.click('#as-of-back-10'),
      Scene.Command.expectExact(FetchChartAsOf({ asOf: at('06:55:10') })),
      Scene.Command.resolve(FetchChartAsOf, Message.GotChartAsOf({ chart: m10Rewound, asOf: at('06:55:10'), at: wallTime(2_004_000) })),
      Scene.expect(Scene.selector('td[data-cell="RR charted 06:55"]')).toContainText('18 /min'),
      Scene.expect(Scene.selector('td[data-cell="RR charted 06:55"]')).not.toContainText('edited'),
      Scene.expect(Scene.selector('#note-list')).toHaveText('No notes charted yet.'),
      Scene.expect(Scene.selector('td[data-debrief-tile="HR"]')).toHaveText('60 /min'),
      Scene.expect(Scene.selector('td[data-debrief-tile="ABP sys"]')).toHaveText('116 mmHg'),
      Scene.expect(Scene.selector('td[data-debrief-tile="ABP dia"]')).toHaveText('76 mmHg'),
      Scene.click('#return-live'),
      Scene.Command.expectExact(FetchChart()),
      Scene.Command.resolve(FetchChart, Message.GotChart({ chart: initialLive, at: wallTime(2_005_000) })),
      Scene.expect(Scene.selector('#as-of-scrubber')).toBeAbsent(),
      Scene.expect(Scene.selector('#chart')).toBeEnabled(),
    )
  } finally {
    await service.close()
    await sql.close()
  }
})

test('standalone bedside monitor as_of(t) scrubbing matches committed bedside capture c273a94e forward and backward without emitting device batches', () => {
  const dir = new URL('../capture/c273a94e/', import.meta.url)
  const decoded = decodeRun({
    lens: readFileSync(new URL('lens.npy', dir)),
    catalogue: readFileSync(new URL('catalogue.txt', dir), 'utf8'),
    summary: readFileSync(new URL('summary.txt', dir), 'utf8'),
    lensMetadata: readFileSync(new URL('lens.json', dir), 'utf8'),
  })
  assert.equal(decoded.kind, 'decoded')
  const { run } = decoded
  const boot = 'scrub-bedside-boot'
  assert.ok(isPatientId(run.packet) && isBootId(boot))
  const feed: Feed = {
    start: run.start,
    end: run.end,
    channels: run.channels,
    lens: run.lens,
    periodNs: run.periodNs,
    between: (after, through) => availableBetween(run, after, through),
  }
  const double = chartDouble(run.packet)
  const m = monitor({ patient: run.packet, feed, link: double.link, boot })

  const t10 = add(run.start, seconds(10))
  const t95 = add(run.start, seconds(95))
  const snap10 = recordedMonitorSnapshotAt(feed, t10)
  const snap95 = recordedMonitorSnapshotAt(feed, t95)

  let outboxBeforeScrub = -1
  let seqBeforeScrub = -1

  Story.story(
    m.update,
    Story.given(m.init().model),
    Story.message(MonitorMessage.SecondPassed({ now: t10 })),
    Story.Command.expectHas(m.SendBatch),
    Story.Command.resolve(m.SendBatch, m.messageFor(double.answer(double.held()))),
    Story.model((model) => {
      outboxBeforeScrub = model.outbox.length
      seqBeforeScrub = model.sequence
    }),
    Story.message(MonitorMessage.Scrubbed({ asOf: t95 })),
    Story.Command.expectNone(),
    Story.model((model) => {
      assert.equal(model.scrubbedAsOf, t95)
      assert.equal(model.sequence, seqBeforeScrub, 'scrubbing emits zero device messages')
      assert.equal(model.outbox.length, outboxBeforeScrub)
      assert.deepEqual(model.abpStatus, snap95.abpStatus)
    }),
    Story.message(MonitorMessage.SecondPassed({ now: add(run.start, seconds(11)) })),
    Story.Command.expectNone(),
    Story.model((model) => assert.equal(model.now, t95, 'wall-clock ticks pause while scrubbed')),
    Story.message(MonitorMessage.Scrubbed({ asOf: t10 })),
    Story.Command.expectNone(),
    Story.model((model) => {
      assert.equal(model.now, t10)
      assert.deepEqual(model.abpStatus, snap10.abpStatus)
    }),
    Story.message(MonitorMessage.LiveResumed()),
    Story.Command.expectNone(),
    Story.model((model) => {
      assert.equal(model.scrubbedAsOf, null)
      assert.equal(model.now, t10)
    }),
  )
})

test('read-only Belief panel renders provenance badges (untested, approximate, validated), C headroom cones, unscored S attribution, passive vs diagnostic split, and ng.belief/1 refusals', () => {
  const view = makeView(VITALS)
  const baseChart = readModel({ now: at('06:55:30') })
  const inDebrief = (): Model => {
    const m1 = update(init().model, Message.GotChart({ chart: baseChart, at: wallTime(1_000_000) })).model
    const m2 = update(m1, Message.EnteredDebrief()).model
    return update(m2, Message.GotChartAsOf({ chart: baseChart, asOf: at('06:55:30'), at: wallTime(1_000_100) })).model
  }

  for (const provenance of ['untested', 'approximate', 'validated'] as const) {
    const b = bindingFor('06:55:10')
    const beliefMsg = signBeliefMessage({
      schema_version: 'ng.belief/1',
      kind: 'belief',
      ask_id: `ask-${provenance}`,
      provenance,
      claim_mode: provenance === 'validated' ? 'calibrated_synthetic' : 'direction_only',
      support: { status: 'inside_support', distance: 0.14, excursion_count: 0, clamped: false },
      headroom_quantiles: [
        { target: 'pressure_fall', q05: -9.5, median: -6.2, q95: -3.1, two_step_cap_floor: 0.3724 },
        { target: 'rate_rise', q05: 0.04, median: 0.11, q95: 0.19, two_step_cap_floor: 0.0096 },
      ],
      gain_ranking: [
        { id: 'obs_hr', action_kind: 'passive_observation', bits: 0.22, se_bits: 0.02, delay_ns: '1000000000', utility: 0.22 },
        { id: 'stand', action_kind: 'diagnostic_maneuver', bits: 0.85, se_bits: 0.04, delay_ns: '5000000000', utility: 0.61 },
        { id: 'tilt', action_kind: 'diagnostic_maneuver', bits: 0.52, se_bits: 0.03, delay_ns: '5000000000', utility: 0.44 },
      ],
      binding: b,
    })
    const readoutMsg = signBeliefMessage({
      schema_version: 'ng.belief/1',
      kind: 'readout',
      ask_id: `ask-${provenance}`,
      provenance,
      claim_mode: provenance === 'validated' ? 'calibrated_synthetic' : 'direction_only',
      attributions: [
        { channel: 'leg_interstitium_water', value: 3.27, unit: 'mL' },
        { channel: 'sympathetic_traffic', value: 0.35, unit: 'au' },
      ],
      support: { status: 'inside_support', distance: 0.14, excursion_count: 0, clamped: false },
      binding: b,
    })

    Scene.scene(
      { update, view },
      Scene.given(inDebrief()),
      Scene.click('#toggle-belief'),
      Scene.type('#belief-json-input', JSON.stringify([beliefMsg, readoutMsg])),
      Scene.click('#belief-load'),
      Scene.Command.expectNone(),
      Scene.expect(Scene.selector('#belief-panel[data-fact-kind="belief"][data-readonly="true"]')).toExist(),
      Scene.expect(Scene.selector(`#belief-provenance[data-provenance="${provenance}"]`)).toHaveText(`Provenance: ${provenance}`),
      Scene.expect(Scene.selector('tr[data-headroom-target="pressure_fall"]')).toContainText('-6.2'),
      Scene.expect(Scene.selector('svg[data-cone-svg="pressure_fall"]')).toExist(),
      Scene.expect(Scene.selector('#belief-attributions[data-scored="false"]')).toContainText('unscored diagnostic'),
      Scene.expect(Scene.selector('tr[data-attribution-channel="leg_interstitium_water"]')).toContainText('3.27'),
      Scene.expect(Scene.selector('#belief-passive-observations li[data-check-id="obs_hr"]')).toContainText('0.22 ± 0.02 bits'),
      Scene.expect(Scene.selector('#belief-passive-observations li[data-check-id="stand"]')).toBeAbsent(),
      Scene.expect(Scene.selector('#belief-diagnostic-maneuvers li[data-check-id="stand"]')).toContainText('0.85 ± 0.04 bits'),
      Scene.expect(Scene.selector('#belief-diagnostic-maneuvers li[data-check-id="obs_hr"]')).toBeAbsent(),
      ...(['input', 'textarea', 'select', 'button'] as const).map((tag) => Scene.expectAll(Scene.all.selector(`#belief-display ${tag}`)).toHaveCount(0)),
    )
  }

  const readoutOnly = signBeliefMessage({
    schema_version: 'ng.belief/1',
    kind: 'readout',
    ask_id: 'ask-readout-only',
    provenance: 'approximate',
    claim_mode: 'direction_only',
    attributions: [{ channel: 'central_veins_water', value: -0.72, unit: 'mL' }],
    support: { status: 'inside_support', distance: 0.05, excursion_count: 0, clamped: false },
    binding: bindingFor('06:55:15'),
  })
  const refusalMsg = signBeliefMessage({
    schema_version: 'ng.belief/1',
    kind: 'refusal',
    ask_id: 'ask-refusal-only',
    reason_code: 'outside_support',
    detail: 'Particle support distance 4.8 exceeded envelope.',
    binding: bindingFor('06:55:25'),
  })

  Scene.scene(
    { update, view },
    Scene.given(inDebrief()),
    Scene.click('#toggle-belief'),
    Scene.type('#belief-json-input', JSON.stringify([readoutOnly, refusalMsg])),
    Scene.click('#belief-load'),
    Scene.expect(Scene.selector('#belief-refusal[data-reason-code="outside_support"]')).toContainText('Particle support distance 4.8 exceeded envelope.'),
    Scene.expect(Scene.selector('#belief-cones-table')).toBeAbsent(),
    Scene.type('#as-of-clock', '06:55:20'),
    Scene.click('#as-of-go'),
    Scene.Command.resolve(FetchChartAsOf, Message.GotChartAsOf({ chart: readModel({ now: at('06:55:20') }), asOf: at('06:55:20'), at: wallTime(1_001_000) })),
    Scene.expect(Scene.selector('#belief-card[data-belief-kind="readout"]')).toExist(),
    Scene.expect(Scene.selector('tr[data-attribution-channel="central_veins_water"]')).toContainText('-0.72'),
    Scene.expect(Scene.selector('#belief-no-cones')).toExist(),
    Scene.type('#as-of-clock', '06:55:10'),
    Scene.click('#as-of-go'),
    Scene.Command.resolve(FetchChartAsOf, Message.GotChartAsOf({ chart: readModel({ now: at('06:55:10') }), asOf: at('06:55:10'), at: wallTime(1_002_000) })),
    Scene.expect(Scene.selector('#belief-before-as-of')).toContainText('future artifacts withheld'),
    Scene.type('#belief-json-input', '{"schema_version":"ng.belief/1","kind":"belief"}'),
    Scene.click('#belief-load'),
    Scene.expect(Scene.selector('#belief-invalid')).toContainText('ng.belief/1 refused'),
  )
})

test('Four-Fact separation and GP 16 section 10 Human Gate 6 hold in both UI and tree(...) projections', () => {
  const view = makeView(VITALS)
  const b20 = signBeliefMessage({
    schema_version: 'ng.belief/1',
    kind: 'belief',
    ask_id: 'gate6-ask-20',
    provenance: 'approximate',
    claim_mode: 'direction_only',
    support: { status: 'inside_support', distance: 0.1, excursion_count: 0, clamped: false },
    headroom_quantiles: [{ target: 'pressure_fall', q05: -8, median: -5, q95: -2, two_step_cap_floor: 0.37 }],
    gain_ranking: [{ id: 'stand', action_kind: 'diagnostic_maneuver', bits: 0.7, se_bits: 0.03, delay_ns: '5000000000', utility: 0.5 }],
    binding: bindingFor('06:55:20'),
  })
  const b40 = signBeliefMessage({
    schema_version: 'ng.belief/1',
    kind: 'belief',
    ask_id: 'gate6-ask-40',
    provenance: 'validated',
    claim_mode: 'calibrated_synthetic',
    support: { status: 'inside_support', distance: 0.05, excursion_count: 0, clamped: false },
    headroom_quantiles: [{ target: 'pressure_fall', q05: -6, median: -4, q95: -2, two_step_cap_floor: 0.37 }],
    gain_ranking: [],
    binding: bindingFor('06:55:40'),
  })
  const parsedSnaps = parseBeliefSnapshots([b20, b40])
  assert.ok(parsedSnaps.ok)

  const engineState = debriefStateSnapshot({
    asOf: at('06:55:20'),
    seal: 'cb2ea472436afccb',
    quantities: [{ channel: 'pool/CV/water/central_veins', value: 312.5, unit: 'mL' }],
  })

  const chartAt30 = readModel({ now: at('06:55:30') })

  let encounterModel = update(init({ debriefState: engineState }).model, Message.GotChart({ chart: chartAt30, at: wallTime(1_000_000) })).model
  encounterModel = update(encounterModel, Message.LoadedBeliefJson({ raw: JSON.stringify(b20) })).model
  assert.equal(encounterModel.beliefSnapshots.length, 0, 'Human Gate 6 blocks loading live belief during active encounter without opt-in')

  Scene.scene(
    { update, view },
    Scene.given(encounterModel),
    Scene.expect(Scene.selector('#toggle-belief')).toBeAbsent(),
    Scene.expect(Scene.selector('#belief-panel')).toBeAbsent(),
    Scene.expect(Scene.selector('#debrief-state')).toBeAbsent(),
    Scene.click('#enter-debrief'),
    Scene.Command.resolve(FetchChartAsOf, Message.GotChartAsOf({ chart: chartAt30, asOf: at('06:55:30'), at: wallTime(1_001_000) })),
    Scene.expect(Scene.selector('#debrief-state[data-fact-kind="state"]')).toContainText('312.5'),
    Scene.click('#toggle-belief'),
    Scene.type('#belief-json-input', JSON.stringify(b20)),
    Scene.click('#belief-load'),
    Scene.expect(Scene.selector('#belief-panel[data-fact-kind="belief"]')).toExist(),
    Scene.expect(Scene.selector('#debrief-monitor[data-fact-kind="observation"]')).toExist(),
    Scene.expect(Scene.selector('#vitals[data-fact-kind="chart"]')).toExist(),
    Scene.click('#return-live'),
    Scene.Command.resolve(FetchChart, Message.GotChart({ chart: chartAt30, at: wallTime(1_002_000) })),
    Scene.expect(Scene.selector('#belief-panel')).toBeAbsent(),
    Scene.expect(Scene.selector('#debrief-state')).toBeAbsent(),
    Scene.expect(Scene.selector('#debrief-monitor')).toBeAbsent(),
  )

  const optInModel = update(
    init({ allowLiveBelief: true, initialBeliefJson: JSON.stringify(b20), debriefState: engineState }).model,
    Message.GotChart({ chart: chartAt30, at: wallTime(1_000_000) }),
  ).model
  Scene.scene(
    { update, view },
    Scene.given(optInModel),
    Scene.expect(Scene.selector('#belief-panel[data-fact-kind="belief"]')).toExist(),
    Scene.expect(Scene.selector('#debrief-state')).toBeAbsent(),
  )

  const bareTree = tree(chartAt30)
  assert.deepStrictEqual(parseTree(bareTree), chartAt30)

  const encounterTree = tree(chartAt30, { encounter: true, beliefs: parsedSnaps.value, debriefState: engineState })
  assert.equal(encounterTree.has('debrief/state.txt'), false)
  assert.equal([...encounterTree.keys()].some((k) => k.startsWith('belief/')), false)
  assert.equal(encounterTree.get('index.txt')?.includes('belief/'), false)
  assert.equal(encounterTree.get('index.txt')?.includes('debrief/'), false)
  assert.equal(encounterTree.get('index.txt')?.includes('07:05:00'), false)

  const encounterOptInTree = tree(chartAt30, {
    encounter: true,
    allowLiveBelief: true,
    beliefs: parsedSnaps.value,
    debriefState: engineState,
  })
  assert.equal(encounterOptInTree.has('debrief/state.txt'), false, 'State never leaks in encounter projection even with allowLiveBelief')
  assert.equal(encounterOptInTree.has(beliefPath({ askId: 'gate6-ask-20' })), true)
  assert.equal(encounterOptInTree.has(beliefPath({ askId: 'gate6-ask-40' })), false, 'future belief after model.now is withheld')

  const fullDebriefTree = tree(chartAt30, { projection: 'full', beliefs: parsedSnaps.value, debriefState: engineState })
  assert.equal(fullDebriefTree.has('debrief/state.txt'), true)
  assert.ok(fullDebriefTree.get('debrief/state.txt')?.includes('Fact kind: state'))
  assert.equal(fullDebriefTree.has(beliefPath({ askId: 'gate6-ask-20' })), true)
  assert.ok(fullDebriefTree.get(beliefPath({ askId: 'gate6-ask-20' }))?.includes('Fact kind: belief'))
  assert.equal(fullDebriefTree.has(beliefPath({ askId: 'gate6-ask-40' })), false, 'future belief after model.now is withheld in debrief tree too')
})
