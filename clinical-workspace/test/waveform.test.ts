import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { maxStepFor } from '../src/monitor/arterial.ts'
import {
  appendWaveform,
  initialWaveformState,
  WAVEFORM_WINDOW_NS,
  waveformGeometry,
  waveformScale,
} from '../src/monitor/waveform.ts'
import type { Observation } from '../src/observation.ts'
import { decodeRun } from '../src/run.ts'
import { isPatientTime, type PatientTime, SECOND } from '../src/time.ts'

const PERIOD_NS = 10_000_000
const MAX_STEP_NS = maxStepFor(PERIOD_NS)
const BASE = 24_900 * SECOND
assert.ok(isPatientTime(BASE))

const atMs = (ms: number): PatientTime => {
  const t = BASE + ms * 1_000_000
  assert.ok(isPatientTime(t))
  return t
}

const present = (ms: number, value: number): Observation => {
  const t = atMs(ms)
  return { channel: 1, collected: t, available: t, value: { kind: 'present', value } }
}

const absent = (ms: number, kind: 'not collected' | 'pending' | 'invalid signal'): Observation => {
  const t = atMs(ms)
  return { channel: 1, collected: t, available: t, value: { kind } }
}

test('an empty waveform holds zero segments and the default 0 to 160 mmHg grid', () => {
  const geom = waveformGeometry(initialWaveformState(), MAX_STEP_NS)
  assert.deepEqual(geom.segments, [])
  assert.equal(geom.presentCount, 0)
  assert.equal(geom.span, null)
  assert.deepEqual(geom.scale, { min: 0, max: 160, ticks: [0, 40, 80, 120, 160] })
})

test('a contiguous 10 s synthetic wave prunes to the 6 s rolling window and renders one continuous segment', () => {
  const obs: Observation[] = []
  for (let ms = 0; ms <= 10_000; ms += 10) {
    obs.push(present(ms, 100 - 25 * Math.cos((2 * Math.PI * ms) / 1000)))
  }
  const state = appendWaveform(initialWaveformState(), obs, atMs(10_000), MAX_STEP_NS)
  const geom = waveformGeometry(state, MAX_STEP_NS)
  assert.equal(geom.segments.length, 1)
  assert.equal(geom.presentCount, 601)
  assert.equal(geom.span?.from, atMs(4_000))
  assert.equal(geom.span?.to, atMs(10_000))
  assert.equal(geom.secondMarks.length, 7)
  assert.equal(geom.scale.min, 0)
  assert.equal(geom.scale.max, 160)
  assert.ok(geom.segments[0]!.endsWith(`${(geom.plot.left + geom.plot.width).toFixed(1)} ${(geom.plot.top + geom.plot.height * (1 - 75 / 160)).toFixed(1)}`))
})

test('interruptions and timing breaks split the SVG path without drawing a bridge line across missing data', () => {
  const obs: Observation[] = []
  for (let ms = 0; ms <= 1_000; ms += 10) obs.push(present(ms, 95))
  for (let ms = 1_010; ms <= 1_500; ms += 10) obs.push(absent(ms, 'invalid signal'))
  for (let ms = 1_510; ms <= 2_500; ms += 10) obs.push(present(ms, 105))
  for (let ms = 3_000; ms <= 3_500; ms += 10) obs.push(present(ms, 110))

  const state = appendWaveform(initialWaveformState(), obs, atMs(3_500), MAX_STEP_NS)
  const geom = waveformGeometry(state, MAX_STEP_NS)
  assert.equal(geom.segments.length, 3, 'absent run and 500 ms timing break each start a separate segment')
  assert.equal(geom.presentCount, 101 + 100 + 51)
})

test('an isolated single sample renders a visible tick and delayed pending observations upgrade to present', () => {
  const t0 = atMs(0)
  const tLate = atMs(50)
  const pendingObs: Observation = { channel: 1, collected: t0, available: tLate, value: { kind: 'pending' } }
  const presentObs: Observation = { channel: 1, collected: t0, available: tLate, value: { kind: 'present', value: 112 } }

  let state = appendWaveform(initialWaveformState(), [pendingObs], t0, MAX_STEP_NS)
  assert.equal(waveformGeometry(state, MAX_STEP_NS).segments.length, 0)
  state = appendWaveform(state, [presentObs], tLate, MAX_STEP_NS)
  const geom = waveformGeometry(state, MAX_STEP_NS)
  assert.equal(geom.segments.length, 1)
  assert.equal(geom.presentCount, 1)
  assert.ok(geom.segments[0]!.includes(' l 1 0'))
})

test('vertical pressure scale holds 0 to 160 mmHg in normal range and expands cleanly beyond it', () => {
  assert.deepEqual(waveformScale([{ kind: 'present', t: atMs(0), v: 153 }]), { min: 0, max: 160, ticks: [0, 40, 80, 120, 160] })
  const high = waveformScale([{ kind: 'present', t: atMs(0), v: 215 }])
  assert.equal(high.min, 0)
  assert.equal(high.max, 240)
  assert.equal(high.ticks.at(-1), 240)
  const neg = waveformScale([{ kind: 'present', t: atMs(0), v: -12 }])
  assert.equal(neg.min, -40)
  assert.equal(neg.max, 160)
})

test('incremental and batch ingestion of the committed bedside capture produce identical waveform paths', () => {
  const dir = new URL('../capture/c273a94e/', import.meta.url)
  const decoded = decodeRun({
    lens: readFileSync(new URL('lens.npy', dir)),
    catalogue: readFileSync(new URL('catalogue.txt', dir), 'utf8'),
    summary: readFileSync(new URL('summary.txt', dir), 'utf8'),
    lensMetadata: readFileSync(new URL('lens.json', dir), 'utf8'),
  })
  assert.ok(decoded.kind === 'decoded')
  const { run } = decoded
  const abpCh = run.channels.indexOf('algebraic/CV/blood pressure/systemic arteries')
  const head = run.start + 12 * SECOND
  assert.ok(isPatientTime(head))
  const abp = run.observations.filter((o) => o.channel === abpCh && o.collected <= head)
  const maxStep = maxStepFor(run.periodNs)

  const batchState = appendWaveform(initialWaveformState(), abp, head, maxStep, WAVEFORM_WINDOW_NS)
  let incremental = initialWaveformState()
  for (let i = 0; i < abp.length; i += 5) {
    const chunk = abp.slice(i, i + 5)
    incremental = appendWaveform(incremental, chunk, chunk.at(-1)!.collected, maxStep, WAVEFORM_WINDOW_NS)
  }

  const batchGeom = waveformGeometry(batchState, maxStep)
  const incGeom = waveformGeometry(incremental, maxStep)
  assert.equal(batchGeom.segments.length, 1)
  assert.equal(batchGeom.presentCount, 601)
  assert.deepEqual(incGeom.segments, batchGeom.segments)
})
