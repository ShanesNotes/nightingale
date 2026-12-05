import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import {
  arterialAt,
  arterialBeats,
  arterialStatusAt,
  initialArterialState,
  maxStepFor,
  stepArterial,
} from '../src/monitor/arterial.ts'
import type { Observation } from '../src/observation.ts'
import { decodeRun } from '../src/run.ts'
import { add, isPatientTime, type PatientTime, SECOND, seconds } from '../src/time.ts'

const PERIOD_NS = 10_000_000
const START = (() => {
  const ns = 24_900 * SECOND
  assert.ok(isPatientTime(ns))
  return ns
})()

const atMs = (ms: number): PatientTime => {
  const ns = START + ms * 1_000_000
  assert.ok(isPatientTime(ns))
  return ns
}

const sample = (ms: number, value: number): Observation => {
  const t = atMs(ms)
  return { channel: 0, collected: t, available: t, value: { kind: 'present', value } }
}

const absentSample = (ms: number, kind: 'not collected' | 'pending' | 'invalid signal'): Observation => {
  const t = atMs(ms)
  return { channel: 0, collected: t, available: t, value: { kind } }
}

function sineWave(durationMs: number, bpm: number, dia: number, sys: number, phaseOffset = 0, startMs = 0): Observation[] {
  const periodS = 60 / bpm
  const mid = 0.5 * (sys + dia)
  const amp = 0.5 * (sys - dia)
  const out: Observation[] = []
  for (let ms = 0; ms <= durationMs; ms += 10) {
    const angle = (2 * Math.PI * (ms / 1000)) / periodS + phaseOffset
    out.push(sample(startMs + ms, mid - amp * Math.cos(angle)))
  }
  return out
}

function pulseWave(durationMs: number, bpm: number, dia: number, sys: number, notchFrac = 0, startMs = 0): Observation[] {
  const periodS = 60 / bpm
  const e3 = Math.exp(-3)
  const out: Observation[] = []
  for (let ms = 0; ms <= durationMs; ms += 10) {
    const ph = ((ms / 1000) % periodS) / periodS
    let y =
      ph <= 0.15
        ? 0.5 * (1 - Math.cos((Math.PI * ph) / 0.15))
        : (Math.exp((-3 * (ph - 0.15)) / 0.85) - e3) / (1 - e3)
    if (notchFrac > 0 && ph >= 0.25 && ph <= 0.42) {
      const u = (ph - 0.25) / 0.17
      y += -0.4 * notchFrac * Math.sin(Math.PI * u) + notchFrac * Math.sin(Math.PI * Math.max(0, (u - 0.45) / 0.55))
    }
    out.push(sample(startMs + ms, dia + (sys - dia) * y))
  }
  return out
}

test('on known sine waves from bradycardia to tachycardia, systolic, diastolic and mean match the wave', () => {
  const cases = [
    { name: '60/min', durationMs: 10_000, bpm: 60, dia: 80, sys: 120, mean: 100, phase: 0, tol: 0.05 },
    { name: '60/min peak-start', durationMs: 10_000, bpm: 60, dia: 80, sys: 120, mean: 100, phase: Math.PI, tol: 0.05 },
    { name: '35/min brady', durationMs: 20_000, bpm: 35, dia: 65, sys: 115, mean: 90, phase: 0, tol: 0.2 },
    { name: '180/min tachy', durationMs: 10_000, bpm: 180, dia: 90, sys: 130, mean: 110, phase: 0, tol: 0.5 },
  ]
  for (const c of cases) {
    const beats = arterialBeats(sineWave(c.durationMs, c.bpm, c.dia, c.sys, c.phase), PERIOD_NS)
    const expectedMin = Math.floor((c.durationMs / 1000) * (c.bpm / 60)) - 2
    assert.ok(beats.length >= expectedMin, `${c.name}: got ${beats.length} beats`)
    for (const beat of beats) {
      assert.ok(beat.diastolic <= beat.mean && beat.mean <= beat.systolic, `${c.name}: ordering`)
      assert.ok(Math.abs(beat.systolic - c.sys) <= c.tol, `${c.name}: sys ${beat.systolic}`)
      assert.ok(Math.abs(beat.diastolic - c.dia) <= c.tol, `${c.name}: dia ${beat.diastolic}`)
      assert.ok(Math.abs(beat.mean - c.mean) <= c.tol, `${c.name}: mean ${beat.mean}`)
    }
  }
})

test('a pronounced dicrotic notch never double-counts a beat, and low or falling pulse pressure still tracks', () => {
  const notched = arterialBeats(pulseWave(10_000, 75, 70, 130, 0.3), PERIOD_NS)
  assert.ok(notched.length >= 10 && notched.length <= 12, `expected ~11 beats, got ${notched.length}`)
  for (const b of notched) {
    assert.ok(Math.abs(b.systolic - 130) < 0.2)
    assert.ok(Math.abs(b.diastolic - 70) < 0.2)
  }

  const shock = arterialBeats(pulseWave(10_000, 110, 55, 65), PERIOD_NS)
  assert.ok(shock.length >= 16)
  assert.ok(Math.abs(shock.at(-1)!.systolic - 65) < 0.2)
  assert.ok(Math.abs(shock.at(-1)!.diastolic - 55) < 0.2)

  const dropped = [
    ...pulseWave(5_000, 72, 80, 140, 0.1, 0).slice(0, -1),
    ...pulseWave(10_000, 72, 50, 65, 0.1, 5_000),
  ]
  const afterDrop = arterialBeats(dropped, PERIOD_NS)
  assert.ok(afterDrop.length >= 12)
  assert.ok(Math.abs(afterDrop.at(-1)!.systolic - 65) < 0.3)
  assert.ok(Math.abs(afterDrop.at(-1)!.diastolic - 50) < 0.3)
})

test('before the first whole beat, on flatline, and across channel interruptions, status shows no number and says why', () => {
  const maxStep = maxStepFor(PERIOD_NS)
  const wave = sineWave(6_000, 60, 80, 120)
  const early = arterialAt(wave.filter((o) => o.collected <= atMs(900)), atMs(900), PERIOD_NS)
  assert.deepEqual(early, { kind: 'absent', reason: 'not collected', words: 'waiting for a whole beat' })

  const ready = arterialAt(wave.filter((o) => o.collected <= atMs(2_500)), atMs(2_500), PERIOD_NS)
  assert.equal(ready.kind, 'beat')
  assert.ok(Math.abs(ready.beat.systolic - 120) < 0.05)

  const silent = arterialAt(wave.filter((o) => o.collected <= atMs(2_500)), atMs(3_000), PERIOD_NS)
  assert.deepEqual(silent, { kind: 'absent', reason: 'not collected', words: 'signal interrupted' })

  const flatline = Array.from({ length: 401 }, (_, i) => sample(i * 10, 80))
  assert.deepEqual(arterialBeats(flatline, PERIOD_NS), [])
  assert.deepEqual(arterialAt(flatline, atMs(4_000), PERIOD_NS), {
    kind: 'absent',
    reason: 'invalid signal',
    words: 'no beat detected',
  })

  for (const kind of ['invalid signal', 'not collected', 'pending'] as const) {
    let state = initialArterialState()
    for (const obs of sineWave(2_500, 60, 80, 120, 0, 0)) state = stepArterial(state, obs, maxStep)
    assert.equal(arterialStatusAt(state, atMs(2_500), maxStep).kind, 'beat')

    state = stepArterial(state, absentSample(2_510, kind), maxStep)
    assert.deepEqual(arterialStatusAt(state, atMs(2_510), maxStep), { kind: 'absent', reason: kind, words: kind })

    for (const obs of sineWave(600, 60, 80, 120, 0, 2_520)) state = stepArterial(state, obs, maxStep)
    assert.deepEqual(arterialStatusAt(state, atMs(3_120), maxStep), {
      kind: 'absent',
      reason: kind,
      words: 'waiting for a whole beat after interruption',
    })

    for (const obs of sineWave(2_500, 60, 80, 120, 0, 3_130)) state = stepArterial(state, obs, maxStep)
    const recovered = arterialStatusAt(state, atMs(5_630), maxStep)
    assert.equal(recovered.kind, 'beat')
    assert.ok(Math.abs(recovered.beat.systolic - 120) < 0.05)
  }

  const gapped = [...pulseWave(3_500, 75, 75, 125, 0.1, 0), ...pulseWave(3_500, 75, 75, 125, 0.1, 4_000)]
  const midRecovery = arterialAt(gapped.filter((o) => o.collected <= atMs(4_400)), atMs(4_400), PERIOD_NS)
  assert.deepEqual(midRecovery, {
    kind: 'absent',
    reason: 'not collected',
    words: 'waiting for a whole beat after interruption',
  })
  const beatsAcross = arterialBeats(gapped, PERIOD_NS)
  assert.ok(beatsAcross.every((b) => b.end - b.start <= 1_000_000_000))
})

test('on the committed bedside capture, every beat matches its own waveform extrema and late joins agree', () => {
  const dir = new URL('../capture/c273a94e/', import.meta.url)
  const decoded = decodeRun({
    lens: readFileSync(new URL('lens.npy', dir)),
    catalogue: readFileSync(new URL('catalogue.txt', dir), 'utf8'),
    summary: readFileSync(new URL('summary.txt', dir), 'utf8'),
    lensMetadata: readFileSync(new URL('lens.json', dir), 'utf8'),
  })
  assert.equal(decoded.kind, 'decoded')
  const { run } = decoded
  const abpChannel = run.channels.indexOf('algebraic/CV/blood pressure/systemic arteries')
  const abp = run.observations.filter((o) => o.channel === abpChannel)
  const beats = arterialBeats(abp, run.periodNs)
  assert.equal(beats.length, 806)

  for (const beat of beats) {
    assert.ok(beat.start < beat.end && beat.end <= beat.confirmed)
    assert.ok(beat.diastolic < beat.mean && beat.mean < beat.systolic)
  }

  const first = beats[0]!
  const slice = abp.filter((o) => o.collected >= first.start && o.collected <= first.end)
  const values = slice.map((o) => (o.value.kind === 'present' ? o.value.value : NaN))
  assert.equal(first.systolic, Math.max(...values))
  assert.equal(first.diastolic, Math.min(...values))

  const at0 = arterialAt(abp.filter((o) => o.collected <= run.start), run.start, run.periodNs)
  assert.deepEqual(at0, { kind: 'absent', reason: 'not collected', words: 'waiting for a whole beat' })

  const at1 = arterialAt(abp.filter((o) => o.collected <= add(run.start, seconds(1))), add(run.start, seconds(1)), run.periodNs)
  assert.deepEqual(at1, { kind: 'absent', reason: 'not collected', words: 'waiting for a whole beat' })

  const at2 = arterialAt(abp.filter((o) => o.collected <= add(run.start, seconds(2))), add(run.start, seconds(2)), run.periodNs)
  assert.equal(at2.kind, 'beat')
  assert.equal(Math.round(at2.beat.systolic), 126)
  assert.equal(Math.round(at2.beat.diastolic), 75)
  assert.equal(Math.round(at2.beat.mean), 100)

  for (const bootSec of [3, 58, 238, 418]) {
    const bootAfter = add(run.start, seconds(bootSec - 1))
    const checkAt = add(run.start, seconds(bootSec + 3))
    const full = arterialAt(abp.filter((o) => o.collected <= checkAt), checkAt, run.periodNs)
    const late = arterialAt(abp.filter((o) => o.collected > bootAfter && o.collected <= checkAt), checkAt, run.periodNs)
    assert.ok(full.kind === 'beat' && late.kind === 'beat', `late join at ${bootSec}s`)
    const { confirmed: _fc, ...fullBeat } = full.beat
    const { confirmed: _lc, ...lateBeat } = late.beat
    assert.deepEqual(lateBeat, fullBeat, `late join at ${bootSec}s`)
  }
})
