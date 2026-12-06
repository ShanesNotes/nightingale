import type { DeviceAbsence } from '../device.ts'
import type { Observation } from '../observation.ts'
import { add, floorTo, isPatientTime, later, type PatientTime, SECOND, seconds } from '../time.ts'

export type WaveformSample =
  | { readonly kind: 'present'; readonly t: PatientTime; readonly v: number }
  | { readonly kind: 'absent'; readonly t: PatientTime; readonly reason: DeviceAbsence }

export type WaveformState = {
  readonly cursor: PatientTime | null
  readonly head: PatientTime | null
  readonly samples: readonly WaveformSample[]
}

export type WaveformScale = {
  readonly min: number
  readonly max: number
  readonly ticks: readonly number[]
}

export type WaveformGeometry = {
  readonly width: number
  readonly height: number
  readonly plot: { readonly left: number; readonly top: number; readonly width: number; readonly height: number }
  readonly scale: WaveformScale
  readonly segments: readonly string[]
  readonly gridLines: readonly { readonly value: number; readonly y: number }[]
  readonly secondMarks: readonly { readonly t: PatientTime; readonly x: number }[]
  readonly span: { readonly from: PatientTime; readonly to: PatientTime } | null
  readonly presentCount: number
  readonly latest: WaveformSample | null
}

export const WAVEFORM_WINDOW_S = 6
export const WAVEFORM_WINDOW_NS = WAVEFORM_WINDOW_S * SECOND
export const WAVEFORM_WIDTH = 640
export const WAVEFORM_HEIGHT = 180

const PLOT = { left: 46, top: 14, width: WAVEFORM_WIDTH - 74, height: WAVEFORM_HEIGHT - 38 }
const DEFAULT_MAX_MMHG = 160
const SCALE_STEP_MMHG = 40
const ORIGIN: PatientTime = (() => {
  const z = 0
  if (!isPatientTime(z)) throw new RangeError('0 is not a patient time')
  return z
})()

export function initialWaveformState(): WaveformState {
  return { cursor: null, head: null, samples: [] }
}

export function isWaveformState(value: unknown): value is WaveformState {
  return (
    typeof value === 'object' &&
    value !== null &&
    'cursor' in value &&
    'head' in value &&
    'samples' in value &&
    Array.isArray(value.samples)
  )
}

const releaseTime = (obs: Observation): PatientTime => (obs.value.kind === 'pending' ? obs.collected : obs.available)

const toSample = (obs: Observation): WaveformSample =>
  obs.value.kind === 'present'
    ? { kind: 'present', t: obs.collected, v: obs.value.value }
    : { kind: 'absent', t: obs.collected, reason: obs.value.kind }

export function appendWaveform(
  state: WaveformState,
  observations: readonly Observation[],
  head: PatientTime,
  maxStepNs: number,
  windowNs = WAVEFORM_WINDOW_NS,
): WaveformState {
  const nextHead = state.head === null ? head : later(state.head, head)
  const fresh = state.cursor === null ? observations : observations.filter((obs) => releaseTime(obs) > state.cursor!)
  if (fresh.length === 0 && state.head === nextHead) return state

  let cursor = state.cursor
  const nextSamples = state.samples.slice()
  for (const obs of fresh) {
    const released = releaseTime(obs)
    if (cursor === null || released > cursor) cursor = released
    const sample = toSample(obs)
    const last = nextSamples.at(-1)
    if (last !== undefined && sample.t <= last.t) {
      let replaced = false
      for (let i = nextSamples.length - 1; i >= 0 && nextSamples[i]!.t >= sample.t; i -= 1) {
        if (nextSamples[i]!.t === sample.t) {
          if (nextSamples[i]!.kind === 'absent' && sample.kind === 'present') nextSamples[i] = sample
          replaced = true
          break
        }
      }
      if (!replaced) {
        let idx = nextSamples.length
        while (idx > 0 && nextSamples[idx - 1]!.t > sample.t) idx -= 1
        nextSamples.splice(idx, 0, sample)
      }
    } else {
      nextSamples.push(sample)
    }
  }

  const keepSince = nextHead - windowNs - maxStepNs
  let drop = 0
  while (drop < nextSamples.length && nextSamples[drop]!.t < keepSince) drop += 1
  const pruned = drop > 0 ? nextSamples.slice(drop) : nextSamples

  return { cursor, head: nextHead, samples: pruned }
}

export function waveformScale(samples: readonly WaveformSample[]): WaveformScale {
  let minV = Infinity
  let maxV = -Infinity
  for (const sample of samples) {
    if (sample.kind !== 'present') continue
    if (sample.v < minV) minV = sample.v
    if (sample.v > maxV) maxV = sample.v
  }
  if (!Number.isFinite(minV) || !Number.isFinite(maxV)) {
    return { min: 0, max: DEFAULT_MAX_MMHG, ticks: [0, 40, 80, 120, 160] }
  }
  const min = minV < 0 ? Math.floor(minV / SCALE_STEP_MMHG) * SCALE_STEP_MMHG : 0
  const max = Math.max(DEFAULT_MAX_MMHG, Math.ceil(maxV / SCALE_STEP_MMHG) * SCALE_STEP_MMHG)
  const range = max - min
  const step = range <= 200 ? 40 : range <= 400 ? 50 : Math.ceil(range / 5 / 20) * 20
  const ticks: number[] = []
  for (let v = min; v <= max; v += step) ticks.push(v)
  if (ticks.at(-1) !== max) ticks.push(max)
  return { min, max, ticks }
}

const coord = (value: number) => value.toFixed(1)

export function waveformGeometry(
  state: WaveformState,
  maxStepNs: number,
  windowNs = WAVEFORM_WINDOW_NS,
): WaveformGeometry {
  const to = state.head
  if (to === null) {
    const scale = waveformScale([])
    return {
      width: WAVEFORM_WIDTH,
      height: WAVEFORM_HEIGHT,
      plot: PLOT,
      scale,
      segments: [],
      gridLines: scale.ticks.map((value) => ({
        value,
        y: PLOT.top + PLOT.height * (1 - (value - scale.min) / (scale.max - scale.min)),
      })),
      secondMarks: [],
      span: null,
      presentCount: 0,
      latest: null,
    }
  }

  const windowStartRaw = to - windowNs
  const from: PatientTime = windowStartRaw > 0 && isPatientTime(windowStartRaw) ? windowStartRaw : ORIGIN
  const visible = state.samples.filter((s) => s.t >= windowStartRaw && s.t <= to)
  const scale = waveformScale(visible)
  const yRange = scale.max - scale.min

  const xOf = (t: number) => PLOT.left + PLOT.width * (1 - (to - t) / windowNs)
  const yOf = (v: number) => PLOT.top + PLOT.height * (1 - (v - scale.min) / yRange)

  const segments: string[] = []
  let run: { readonly x: number; readonly y: number }[] = []
  let lastPresentT: PatientTime | null = null
  let presentCount = 0

  const flush = () => {
    if (run.length === 0) return
    if (run.length === 1) {
      const p = run[0]!
      segments.push(`M ${coord(p.x)} ${coord(p.y)} l 1 0`)
    } else {
      const parts = run.map((p, i) => `${i === 0 ? 'M' : 'L'} ${coord(p.x)} ${coord(p.y)}`)
      segments.push(parts.join(' '))
    }
    run = []
  }

  for (const sample of visible) {
    if (sample.kind !== 'present') {
      flush()
      lastPresentT = null
      continue
    }
    presentCount += 1
    if (lastPresentT !== null && (sample.t <= lastPresentT || sample.t - lastPresentT > maxStepNs)) {
      flush()
    }
    run.push({ x: xOf(sample.t), y: yOf(sample.v) })
    lastPresentT = sample.t
  }
  flush()

  const gridLines = scale.ticks.map((value) => ({ value, y: yOf(value) }))
  const secondMarks: { readonly t: PatientTime; readonly x: number }[] = []
  const firstWhole = floorTo(from, SECOND)
  for (let s = firstWhole; s <= to; s = add(s, seconds(1))) {
    if (s >= windowStartRaw) secondMarks.push({ t: s, x: xOf(s) })
  }

  const latest = state.samples.at(-1) ?? null
  return {
    width: WAVEFORM_WIDTH,
    height: WAVEFORM_HEIGHT,
    plot: PLOT,
    scale,
    segments,
    gridLines,
    secondMarks,
    span: { from, to },
    presentCount,
    latest,
  }
}
