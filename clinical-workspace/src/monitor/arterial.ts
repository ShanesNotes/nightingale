import type { DeviceAbsence } from '../device.ts'
import type { Observation } from '../observation.ts'
import { type PatientTime, SECOND } from '../time.ts'

export type Beat = {
  readonly start: PatientTime
  readonly end: PatientTime
  readonly confirmed: PatientTime
  readonly systolic: number
  readonly diastolic: number
  readonly mean: number
}

export type ArterialStatus =
  | { readonly kind: 'beat'; readonly beat: Beat }
  | { readonly kind: 'absent'; readonly reason: DeviceAbsence; readonly words: string }

type Point = { readonly t: PatientTime; readonly v: number }
type SpanStats = { readonly min: number; readonly max: number; readonly area: number }
type Interruption = { readonly reason: DeviceAbsence; readonly words: string }

export type ArterialState = {
  readonly phase: 'falling' | 'rising'
  readonly sawFall: boolean
  readonly initialMin: number
  readonly prev: Point | null
  readonly segmentStart: PatientTime | null
  readonly foot: Point | null
  readonly cur: SpanStats
  readonly trough: Point | null
  readonly toTrough: SpanStats
  readonly sinceTrough: SpanStats
  readonly peak: number
  readonly pulseEma: number | null
  readonly lastBeat: Beat | null
  readonly interruption: Interruption | null
}

const MIN_PULSE_MMHG = 4
const REFRACTORY_NS = 200_000_000
const DECAY_AFTER_NS = 1_500_000_000
const MAX_BEAT_NS = 3_000_000_000
const EMPTY_SPAN: SpanStats = { min: 0, max: 0, area: 0 }

export const maxStepFor = (periodNs: number): number => Math.max(periodNs * 5, 50_000_000)

export function initialArterialState(): ArterialState {
  return {
    phase: 'falling',
    sawFall: false,
    initialMin: Infinity,
    prev: null,
    segmentStart: null,
    foot: null,
    cur: EMPTY_SPAN,
    trough: null,
    toTrough: EMPTY_SPAN,
    sinceTrough: EMPTY_SPAN,
    peak: -Infinity,
    pulseEma: null,
    lastBeat: null,
    interruption: null,
  }
}

export function isArterialState(value: unknown): value is ArterialState {
  return typeof value === 'object' && value !== null && 'phase' in value && 'lastBeat' in value && 'interruption' in value
}

const extendSpan = (span: SpanStats, value: number, segArea: number): SpanStats => ({
  min: Math.min(span.min, value),
  max: Math.max(span.max, value),
  area: span.area + segArea,
})

const startFromPoint = (point: Point, interruption: Interruption | null): ArterialState => ({
  phase: 'falling',
  sawFall: false,
  initialMin: point.v,
  prev: point,
  segmentStart: point.t,
  foot: null,
  cur: EMPTY_SPAN,
  trough: point,
  toTrough: EMPTY_SPAN,
  sinceTrough: { min: point.v, max: point.v, area: 0 },
  peak: point.v,
  pulseEma: null,
  lastBeat: null,
  interruption,
})

export function stepArterial(state: ArterialState, observation: Observation, maxStepNs: number): ArterialState {
  if (observation.value.kind !== 'present') {
    const reason = observation.value.kind
    return { ...initialArterialState(), interruption: { reason, words: reason } }
  }

  const point: Point = { t: observation.collected, v: observation.value.value }
  if (state.prev === null) return startFromPoint(point, state.interruption)

  const dtNs = point.t - state.prev.t
  if (dtNs <= 0 || dtNs > maxStepNs) {
    return startFromPoint(point, { reason: 'not collected', words: 'signal interrupted' })
  }

  const segArea = 0.5 * (state.prev.v + point.v) * (dtNs / SECOND)
  let { phase, sawFall, foot, cur, trough, toTrough, sinceTrough, peak, pulseEma, lastBeat, interruption } = state
  if (!sawFall && point.v < state.prev.v) {
    sawFall = true
    if (pulseEma === null && peak - state.initialMin >= MIN_PULSE_MMHG) pulseEma = peak - state.initialMin
  }

  if (foot !== null) cur = extendSpan(cur, point.v, segArea)
  if (trough !== null) sinceTrough = extendSpan(sinceTrough, point.v, segArea)

  if (foot !== null && point.t - foot.t > DECAY_AFTER_NS && pulseEma !== null) {
    pulseEma = Math.max(MIN_PULSE_MMHG * 2, pulseEma * 0.992)
  }

  const thresh = pulseEma === null ? MIN_PULSE_MMHG : Math.max(MIN_PULSE_MMHG, 0.35 * pulseEma)

  if (phase === 'falling') {
    if (!sawFall) {
      trough = point
      sinceTrough = { min: point.v, max: point.v, area: 0 }
      peak = Math.max(peak, point.v)
    } else {
      if (trough === null || point.v <= trough.v) {
        trough = point
        toTrough = cur
        sinceTrough = { min: point.v, max: point.v, area: 0 }
      }
      if (point.v - trough.v >= thresh && (foot === null || trough.t - foot.t >= REFRACTORY_NS)) {
        if (foot !== null && trough.t > foot.t) {
          const durNs = trough.t - foot.t
          if (durNs <= MAX_BEAT_NS) {
            const mean = toTrough.area / (durNs / SECOND)
            lastBeat = {
              start: foot.t,
              end: trough.t,
              confirmed: observation.available,
              systolic: toTrough.max,
              diastolic: toTrough.min,
              mean,
            }
            interruption = null
            const pulse = toTrough.max - toTrough.min
            pulseEma = pulseEma === null ? pulse : 0.7 * pulseEma + 0.3 * pulse
          }
        }
        foot = trough
        cur = sinceTrough
        trough = null
        peak = point.v
        phase = 'rising'
      }
    }
  } else {
    if (point.v >= peak) {
      peak = point.v
    } else if (foot !== null && peak - point.v >= Math.max(MIN_PULSE_MMHG, 0.35 * (peak - foot.v))) {
      if (pulseEma === null) pulseEma = peak - foot.v
      trough = point
      toTrough = cur
      sinceTrough = { min: point.v, max: point.v, area: 0 }
      phase = 'falling'
    }
  }

  return {
    phase,
    sawFall,
    initialMin: state.initialMin,
    prev: point,
    segmentStart: state.segmentStart,
    foot,
    cur,
    trough,
    toTrough,
    sinceTrough,
    peak,
    pulseEma,
    lastBeat,
    interruption,
  }
}

export function arterialStatusAt(state: ArterialState, now: PatientTime, maxStepNs: number): ArterialStatus {
  if (state.prev === null) {
    if (state.interruption !== null) {
      return { kind: 'absent', reason: state.interruption.reason, words: state.interruption.words }
    }
    return { kind: 'absent', reason: 'not collected', words: 'no reading yet' }
  }
  if (now - state.prev.t > maxStepNs) {
    return { kind: 'absent', reason: 'not collected', words: 'signal interrupted' }
  }
  if (state.lastBeat !== null) {
    if (now - state.lastBeat.end > MAX_BEAT_NS) {
      return { kind: 'absent', reason: 'invalid signal', words: 'no beat detected' }
    }
    return { kind: 'beat', beat: state.lastBeat }
  }
  if (state.segmentStart !== null && now - state.segmentStart > MAX_BEAT_NS) {
    return { kind: 'absent', reason: 'invalid signal', words: 'no beat detected' }
  }
  if (state.interruption !== null) {
    return { kind: 'absent', reason: state.interruption.reason, words: 'waiting for a whole beat after interruption' }
  }
  return { kind: 'absent', reason: 'not collected', words: 'waiting for a whole beat' }
}

export function arterialBeats(observations: readonly Observation[], periodNs: number): readonly Beat[] {
  const maxStepNs = maxStepFor(periodNs)
  let state = initialArterialState()
  const beats: Beat[] = []
  for (const obs of observations) {
    const next = stepArterial(state, obs, maxStepNs)
    if (next.lastBeat !== null && next.lastBeat !== state.lastBeat) beats.push(next.lastBeat)
    state = next
  }
  return beats
}

export function arterialAt(observations: readonly Observation[], now: PatientTime, periodNs: number): ArterialStatus {
  const maxStepNs = maxStepFor(periodNs)
  let state = initialArterialState()
  for (const obs of observations) state = stepArterial(state, obs, maxStepNs)
  return arterialStatusAt(state, now, maxStepNs)
}
