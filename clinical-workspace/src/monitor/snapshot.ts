import type { DeviceValue } from '../device.ts'
import type { Observation } from '../observation.ts'
import { formatClock, isPatientTime, type PatientTime, SECOND } from '../time.ts'
import { isVital, type VitalRow } from '../vitals.ts'
import {
  type ArterialState,
  type ArterialStatus,
  arterialStatusAt,
  initialArterialState,
  maxStepFor,
  stepArterial,
} from './arterial.ts'
import {
  appendWaveform,
  initialWaveformState,
  WAVEFORM_WINDOW_NS,
  WAVEFORM_WINDOW_S,
  type WaveformGeometry,
  waveformGeometry,
  type WaveformState,
} from './waveform.ts'

export type FeedChannel = {
  readonly row: string
  readonly windowNs: number
  readonly statistic: 'sample' | 'sample_mean' | 'time_mean'
  readonly unit: string | null
}

export type Feed = {
  readonly start: PatientTime
  readonly end: PatientTime
  readonly channels: readonly string[]
  readonly lens?: readonly FeedChannel[]
  readonly periodNs?: number
  readonly between: (after: PatientTime | undefined, through: PatientTime) => readonly Observation[]
}

export type ResolvedLayout = {
  readonly hrChannel: number
  readonly hrConvert: ((value: number) => number) | null
  readonly hrSourced: boolean
  readonly abpChannel: number
  readonly abpWaveform: boolean
  readonly abpMeanDirect: boolean
  readonly assumedPressureUnit: boolean
  readonly periodNs: number
  readonly highRate: boolean
  readonly maxStepNs: number
}

export type RecordedMonitorSnapshot = {
  readonly asOf: PatientTime
  readonly layout: ResolvedLayout
  readonly arterial: ArterialState
  readonly abpStatus: ArterialStatus | null
  readonly direct: Readonly<Record<string, DeviceValue>>
  readonly waveform: WaveformState
  readonly waveformGeometry: WaveformGeometry | null
  readonly waveformUnitLabel: string
  readonly waveformStatusWords: string
  readonly tileText: (row: VitalRow) => string
}

export type AsOfBroadcastMessage =
  | { readonly kind: 'scrub'; readonly asOf: PatientTime }
  | { readonly kind: 'live' }

export const AS_OF_BROADCAST_CHANNEL = 'ng.clinical-workspace.as-of'

export function parseAsOfBroadcast(value: unknown): AsOfBroadcastMessage | null {
  if (typeof value !== 'object' || value === null) return null
  const rec = value as Readonly<Record<string, unknown>>
  if (rec['kind'] === 'live') return { kind: 'live' }
  if (rec['kind'] === 'scrub' && isPatientTime(rec['asOf'])) return { kind: 'scrub', asOf: rec['asOf'] }
  return null
}

const HR_ROW = 'algebraic/CV/rate/body'
const ABP_ROW = 'algebraic/CV/blood pressure/systemic arteries'
const whole = (value: number) => String(Math.round(value))

function hrConverter(unit: string | null): ((value: number) => number) | null {
  if (unit === null || unit === '1/s') return (perSecond) => perSecond * 60
  if (unit === '/min') return (perMinute) => perMinute
  return null
}

export function resolveLayout(
  channels: readonly string[],
  lens: readonly FeedChannel[] | undefined,
  periodHint: number | undefined,
): ResolvedLayout {
  const hrChannel = channels.indexOf(HR_ROW)
  const hrMeta = hrChannel >= 0 ? lens?.[hrChannel] : undefined
  const hrConvert = hrChannel >= 0 ? hrConverter(hrMeta?.unit ?? null) : null
  const hrSourced = hrConvert !== null

  const abpChannel = channels.indexOf(ABP_ROW)
  const abpMeta = abpChannel >= 0 ? lens?.[abpChannel] : undefined
  const abpUnit = abpMeta?.unit ?? null
  const abpUnitKnown = abpUnit === 'mmHg'
  const abpUnitAllowed = abpUnitKnown || abpUnit === null
  const abpWaveform =
    abpChannel >= 0 && abpUnitAllowed && abpMeta !== undefined && abpMeta.statistic === 'sample' && abpMeta.windowNs < SECOND
  const abpMeanDirect = abpChannel >= 0 && abpUnitAllowed && !abpWaveform
  const assumedPressureUnit = (abpWaveform || abpMeanDirect) && !abpUnitKnown

  const periodNs = periodHint ?? abpMeta?.windowNs ?? hrMeta?.windowNs ?? SECOND
  const highRate = abpWaveform || periodNs < SECOND
  const maxStepNs = maxStepFor(abpMeta?.windowNs ?? periodNs)
  return {
    hrChannel,
    hrConvert,
    hrSourced,
    abpChannel,
    abpWaveform,
    abpMeanDirect,
    assumedPressureUnit,
    periodNs,
    highRate,
    maxStepNs,
  }
}

export function layoutSourced(layout: ResolvedLayout | null, vital: string): boolean {
  if (layout === null) return false
  if (vital === 'HR') return layout.hrSourced
  if (vital === 'ABP sys' || vital === 'ABP dia') return layout.abpWaveform
  if (vital === 'ABP mean') return layout.abpWaveform || layout.abpMeanDirect
  return false
}

export function convertDirect(layout: ResolvedLayout, vital: 'HR' | 'ABP mean', observation: Observation): DeviceValue {
  const { value } = observation
  if (value.kind !== 'present') return { kind: 'absent', reason: value.kind }
  const converted = vital === 'HR' && layout.hrConvert !== null ? layout.hrConvert(value.value) : value.value
  return { kind: 'present', value: converted }
}

export function formatWaveformStatus(geom: WaveformGeometry, layout: ResolvedLayout): string {
  const unitLabel = layout.assumedPressureUnit ? 'assumed mmHg' : 'mmHg'
  if (geom.span === null || geom.presentCount === 0) {
    return geom.latest !== null && geom.latest.kind === 'absent' ? geom.latest.reason : 'waiting for samples'
  }
  if (geom.latest !== null && geom.latest.kind === 'absent') {
    return `${geom.scale.min}–${geom.scale.max} ${unitLabel} · ${WAVEFORM_WINDOW_S} s window · ${geom.latest.reason}`
  }
  if (geom.latest !== null && geom.span.to - geom.latest.t > layout.maxStepNs) {
    return `${geom.scale.min}–${geom.scale.max} ${unitLabel} · ${WAVEFORM_WINDOW_S} s window · signal interrupted`
  }
  return `${geom.scale.min}–${geom.scale.max} ${unitLabel} · ${WAVEFORM_WINDOW_S} s window · ${formatClock(geom.span.from)} to ${formatClock(geom.span.to)}`
}

export function formatTileValue(
  layout: ResolvedLayout | null,
  now: PatientTime | null,
  arterial: ArterialState,
  abpStatus: ArterialStatus | null,
  direct: Readonly<Record<string, DeviceValue>>,
  row: VitalRow,
): string {
  const { vital } = row
  if (now === null || layout === null) return ''
  if (!isVital(vital) || !layoutSourced(layout, vital)) return 'no source'
  if (layout.abpWaveform && (vital === 'ABP sys' || vital === 'ABP dia' || vital === 'ABP mean')) {
    const status = abpStatus ?? arterialStatusAt(arterial, now, layout.maxStepNs)
    if (status.kind === 'absent') return status.words
    const number = vital === 'ABP sys' ? status.beat.systolic : vital === 'ABP dia' ? status.beat.diastolic : status.beat.mean
    return `${whole(number)} ${row.unit}`
  }
  const latest = direct[vital]
  if (latest === undefined) return 'no reading yet'
  return latest.kind === 'present' ? `${whole(latest.value)} ${row.unit}` : latest.reason
}

export function recordedMonitorSnapshotAt(feed: Feed, asOf: PatientTime, precomputedLayout?: ResolvedLayout): RecordedMonitorSnapshot {
  const layout = precomputedLayout ?? resolveLayout(feed.channels, feed.lens, feed.periodNs)
  const causal = feed.between(undefined, asOf)
  const keepSince = asOf - WAVEFORM_WINDOW_NS - layout.maxStepNs
  let arterial = initialArterialState()
  let latestHr: Observation | undefined
  let latestAbpDirect: Observation | undefined
  const abpWaveObs: Observation[] = []

  for (const obs of causal) {
    if (layout.hrSourced && obs.channel === layout.hrChannel) latestHr = obs
    if (layout.abpWaveform && obs.channel === layout.abpChannel) {
      arterial = stepArterial(arterial, obs, layout.maxStepNs)
      if (obs.collected >= keepSince) abpWaveObs.push(obs)
    } else if (layout.abpMeanDirect && obs.channel === layout.abpChannel) {
      latestAbpDirect = obs
    }
  }

  const direct: Record<string, DeviceValue> = {}
  if (layout.hrSourced && latestHr !== undefined) direct['HR'] = convertDirect(layout, 'HR', latestHr)
  if (layout.abpMeanDirect && latestAbpDirect !== undefined) direct['ABP mean'] = convertDirect(layout, 'ABP mean', latestAbpDirect)

  const abpStatus = layout.abpWaveform ? arterialStatusAt(arterial, asOf, layout.maxStepNs) : null
  const waveform = layout.abpWaveform
    ? appendWaveform(initialWaveformState(), abpWaveObs, asOf, layout.maxStepNs)
    : initialWaveformState()
  const geom = layout.abpWaveform ? waveformGeometry(waveform, layout.maxStepNs) : null
  const waveformUnitLabel = layout.assumedPressureUnit ? 'assumed mmHg' : 'mmHg'
  const waveformStatusWords = geom === null ? 'no waveform source' : formatWaveformStatus(geom, layout)

  return {
    asOf,
    layout,
    arterial,
    abpStatus,
    direct,
    waveform,
    waveformGeometry: geom,
    waveformUnitLabel,
    waveformStatusWords,
    tileText: (row) => formatTileValue(layout, asOf, arterial, abpStatus, direct, row),
  }
}
