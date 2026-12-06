import { Effect, Schema, Stream } from 'effect'
import { Command, Runtime, Subscription, type Update } from 'foldkit'
import type { Html, HtmlBuilder } from 'foldkit/html'
import { defineMessageUnion } from 'foldkit/message'
import {
  type BootId,
  type ChannelStatement,
  type DeviceMessage,
  type DeviceValue,
  isDeviceId,
  isPatientId,
  isSequence,
  type MessageAnswer,
  OUTBOX_CAP,
  type PatientId,
  parseAnswers,
  parseDeviceMessage,
  parseDeviceValue,
} from '../device.ts'
import type { Observation } from '../observation.ts'
import {
  add,
  floorTo,
  formatClock,
  isPatientTime,
  later,
  msUntilNextSecond,
  type PatientClock,
  type PatientTime,
  patientTimeAt,
  patientTimeExact,
  SECOND,
  seconds,
  type WallTime,
  wallTime,
} from '../time.ts'
import { isVital, perVital, VITALS, type Vital, type VitalRow } from '../vitals.ts'
import {
  type ArterialState,
  type ArterialStatus,
  arterialStatusAt,
  initialArterialState,
  isArterialState,
  maxStepFor,
  stepArterial,
} from './arterial.ts'
import type { Link, LinkResult } from './link.ts'
import {
  formatPace,
  httpStreamControl,
  isPaceCommand,
  isStreamHeader,
  isStreamPace,
  type PaceCommand,
  type PaceResult,
  type StreamControl,
  type StreamFeedItem,
  type StreamHeader,
  type StreamPace,
  subscribeStream,
} from './stream.ts'
import {
  appendWaveform,
  initialWaveformState,
  isWaveformState,
  WAVEFORM_WINDOW_NS,
  WAVEFORM_WINDOW_S,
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

export type LiveStreamOptions = {
  readonly url: string
  readonly control?: StreamControl
}

type CommonMonitorOptions = {
  readonly link: Link
  readonly boot: BootId
  readonly cap?: number
  readonly vitals?: readonly VitalRow[]
}

export type MonitorOptions =
  | (CommonMonitorOptions & { readonly patient: PatientId; readonly feed: Feed; readonly stream?: undefined })
  | (CommonMonitorOptions & { readonly stream: LiveStreamOptions; readonly patient?: PatientId; readonly feed?: undefined })

function branded<T>(value: unknown, is: (v: unknown) => v is T, what: string): T {
  if (!is(value)) throw new Error(`${String(value)} is not ${what}`)
  return value
}

const DEVICE = branded('synthetic-bedside-monitor', isDeviceId, 'a device id')
const HR_ROW = 'algebraic/CV/rate/body'
const ABP_ROW = 'algebraic/CV/blood pressure/systemic arteries'
const ABP_VITALS: readonly ('ABP sys' | 'ABP dia' | 'ABP mean')[] = ['ABP sys', 'ABP dia', 'ABP mean']

type DirectTiles = Readonly<Record<string, DeviceValue>>

type ResolvedLayout = {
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

export type LiveState =
  | { readonly kind: 'recorded' }
  | { readonly kind: 'connecting'; readonly url: string }
  | {
      readonly kind: 'live'
      readonly url: string
      readonly header: StreamHeader
      readonly pace: StreamPace
      readonly streamTime: PatientTime
      readonly nextCommitSecond: PatientTime
      readonly statementSent: boolean
      readonly pendingHr: Observation | null
      readonly pendingAbp: Observation | null
      readonly paceInFlight: boolean
      readonly paceNotice: string
    }
  | {
      readonly kind: 'ended'
      readonly url: string
      readonly header: StreamHeader | null
      readonly pace: StreamPace
      readonly streamTime: PatientTime
      readonly seal: string
    }
  | {
      readonly kind: 'faulted'
      readonly url: string
      readonly header: StreamHeader | null
      readonly pace: StreamPace
      readonly streamTime: PatientTime
      readonly reason: string
    }
  | {
      readonly kind: 'disconnected'
      readonly url: string
      readonly header: StreamHeader | null
      readonly pace: StreamPace | null
      readonly streamTime: PatientTime | null
      readonly nextCommitSecond: PatientTime | null
      readonly statementSent: boolean
      readonly pendingHr: Observation | null
      readonly pendingAbp: Observation | null
      readonly reason: string
    }

const isDirectTiles = (value: unknown): value is DirectTiles =>
  typeof value === 'object' &&
  value !== null &&
  !Array.isArray(value) &&
  Object.values(value).every((item) => parseDeviceValue(item).ok)

const isArterialStatus = (value: unknown): value is ArterialStatus =>
  typeof value === 'object' && value !== null && 'kind' in value && (value.kind === 'beat' || value.kind === 'absent')

const isLiveState = (value: unknown): value is LiveState =>
  typeof value === 'object' &&
  value !== null &&
  'kind' in value &&
  (value.kind === 'recorded' ||
    value.kind === 'connecting' ||
    value.kind === 'live' ||
    value.kind === 'ended' ||
    value.kind === 'faulted' ||
    value.kind === 'disconnected')

const isObservation = (value: unknown): value is Observation =>
  typeof value === 'object' &&
  value !== null &&
  'channel' in value &&
  'collected' in value &&
  'available' in value &&
  'value' in value

const PatientTimeSchema = Schema.declare(isPatientTime)
const DeviceMessageSchema = Schema.declare((value: unknown): value is DeviceMessage => parseDeviceMessage(value).ok)
const AnswersSchema = Schema.declare((value: unknown): value is readonly MessageAnswer[] => parseAnswers({ answers: value }).ok)
const ArterialStateSchema = Schema.declare(isArterialState)
const ArterialStatusSchema = Schema.declare(isArterialStatus)
const DirectTilesSchema = Schema.declare(isDirectTiles)
const WaveformStateSchema = Schema.declare(isWaveformState)
const LiveStateSchema = Schema.declare(isLiveState)
const StreamHeaderSchema = Schema.declare(isStreamHeader)
const StreamPaceSchema = Schema.declare(isStreamPace)
const PaceCommandSchema = Schema.declare(isPaceCommand)
const ObservationListSchema = Schema.declare((value: unknown): value is readonly Observation[] => Array.isArray(value) && value.every(isObservation))

export const Model = Schema.Struct({
  now: Schema.NullOr(PatientTimeSchema),
  startedAt: Schema.NullOr(PatientTimeSchema),
  taken: Schema.NullOr(PatientTimeSchema),
  sequence: Schema.Number,
  outbox: Schema.Array(DeviceMessageSchema),
  inFlight: Schema.Boolean,
  answeredAt: Schema.NullOr(PatientTimeSchema),
  refused: Schema.Number,
  dropped: Schema.Number,
  arterial: ArterialStateSchema,
  abpStatus: Schema.NullOr(ArterialStatusSchema),
  direct: DirectTilesSchema,
  waveform: WaveformStateSchema,
  live: LiveStateSchema,
})
export type Model = typeof Model.Type

export const Message = defineMessageUnion({
  SecondPassed: { now: PatientTimeSchema },
  WaveformAdvanced: { at: PatientTimeSchema },
  BatchAnswered: { answers: AnswersSchema },
  BatchUnanswered: {},
  RetryLink: {},
  StreamHeader: { header: StreamHeaderSchema },
  StreamBatch: { timeNs: PatientTimeSchema, observations: ObservationListSchema },
  StreamHeartbeat: { timeNs: PatientTimeSchema, pace: StreamPaceSchema },
  StreamEnded: { timeNs: PatientTimeSchema, pace: StreamPaceSchema, seal: Schema.String },
  StreamFaulted: { timeNs: PatientTimeSchema, pace: StreamPaceSchema, reason: Schema.String },
  StreamDisconnected: { reason: Schema.String },
  PaceRequested: { command: PaceCommandSchema },
  PaceAnswered: { timeNs: PatientTimeSchema, pace: StreamPaceSchema },
  PaceEnded: {},
  PaceFailed: { reason: Schema.String },
})
export type Message = typeof Message.Type

type Return = Update.Return<Model, Message>

const whole = (value: number) => String(Math.round(value))
const counted = (n: number, what: string) => `${n} ${what}${n === 1 ? '' : 's'}`
const releaseTime = (obs: Observation): PatientTime => (obs.value.kind === 'pending' ? obs.collected : obs.available)

function linkWords(model: Model): string {
  const since = model.answeredAt ?? model.startedAt
  const held =
    model.outbox.length > 0
      ? `Holding ${counted(model.outbox.length, 'message')}. The chart service has not answered since ${since === null ? 'the monitor started' : formatClock(since)}.`
      : model.refused > 0
        ? 'Every message has its answer from the chart.'
        : 'Everything delivered to the chart.'
  const refused = model.refused > 0 ? ` The chart refused ${counted(model.refused, 'message')}.` : ''
  const dropped = model.dropped > 0 ? ` The outbox dropped ${counted(model.dropped, 'message')} when it was full.` : ''
  return `${held}${refused}${dropped}`
}

function hrConverter(unit: string | null): ((value: number) => number) | null {
  if (unit === null || unit === '1/s') return (perSecond) => perSecond * 60
  if (unit === '/min') return (perMinute) => perMinute
  return null
}

function resolveLayout(channels: readonly string[], lens: readonly FeedChannel[] | undefined, periodHint: number | undefined): ResolvedLayout {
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

function layoutSourced(layout: ResolvedLayout | null, vital: string): boolean {
  if (layout === null) return false
  if (vital === 'HR') return layout.hrSourced
  if (vital === 'ABP sys' || vital === 'ABP dia') return layout.abpWaveform
  if (vital === 'ABP mean') return layout.abpWaveform || layout.abpMeanDirect
  return false
}

function stepTimes(taken: PatientTime | null, now: PatientTime): readonly PatientTime[] {
  if (taken === null) return [now]
  if (now <= taken) return []
  const ticks: PatientTime[] = []
  let s = add(floorTo(taken, SECOND), SECOND)
  while (s <= now) {
    ticks.push(s)
    s = add(s, SECOND)
  }
  if (ticks.at(-1) !== now) ticks.push(now)
  return ticks
}

function firstCommitSecond(timeNs: PatientTime): PatientTime {
  const floored = floorTo(timeNs, SECOND)
  return timeNs === floored ? floored : add(floored, SECOND)
}

function liveHeaderOf(live: LiveState): StreamHeader | null {
  return live.kind === 'recorded' || live.kind === 'connecting' ? null : live.header
}

export function monitor(options: MonitorOptions) {
  const { link, boot, cap = OUTBOX_CAP, vitals = VITALS } = options
  const recordedFeed = options.feed
  const liveStream = options.stream
  const recordedLayout = recordedFeed !== undefined ? resolveLayout(recordedFeed.channels, recordedFeed.lens, recordedFeed.periodNs) : null
  const streamControl = liveStream !== undefined ? (liveStream.control ?? httpStreamControl(liveStream.url)) : null

  const activeLayout = (model: Model): ResolvedLayout | null => {
    if (recordedLayout !== null) return recordedLayout
    const header = liveHeaderOf(model.live)
    return header === null ? null : resolveLayout(header.channels.map((c) => c.row), header.channels, header.periodNs)
  }

  const activePatient = (model: Model): PatientId | null => {
    if (options.patient !== undefined) return options.patient
    return liveHeaderOf(model.live)?.runIdentity ?? null
  }

  const messageFor = (result: LinkResult) =>
    result.kind === 'answered' ? Message.BatchAnswered({ answers: result.answers }) : Message.BatchUnanswered()

  const paceMessageFor = (result: PaceResult) =>
    result.kind === 'ok'
      ? Message.PaceAnswered({ timeNs: result.timeNs, pace: result.pace })
      : result.kind === 'ended'
        ? Message.PaceEnded()
        : Message.PaceFailed({ reason: result.reason })

  const SendBatch = Command.define('SendBatch', {
    args: { batch: Schema.Array(DeviceMessageSchema) },
    messages: [Message.BatchAnswered, Message.BatchUnanswered],
    execute: ({ batch }) => Effect.promise(() => link.send(batch)).pipe(Effect.map(messageFor)),
  })

  const SetPace = Command.define('SetPace', {
    args: { command: PaceCommandSchema },
    messages: [Message.PaceAnswered, Message.PaceEnded, Message.PaceFailed],
    execute: ({ command }) =>
      streamControl === null
        ? Effect.succeed(Message.PaceFailed({ reason: 'no live stream control is attached' }))
        : Effect.promise(() => streamControl.setPace(command)).pipe(Effect.map(paceMessageFor)),
  })

  const statementAt = (patient: PatientId, layout: ResolvedLayout, sequence: number, now: PatientTime): ChannelStatement => ({
    kind: 'statement',
    device: DEVICE,
    boot,
    patient,
    sequence: branded(sequence, isSequence, 'a sequence number'),
    at: now,
    channels: perVital((vital) => (layoutSourced(layout, vital) ? 'sourced' : 'no source')),
  })

  const convertDirect = (layout: ResolvedLayout, vital: 'HR' | 'ABP mean', observation: Observation): DeviceValue => {
    const { value } = observation
    if (value.kind !== 'present') return { kind: 'absent', reason: value.kind }
    const converted = vital === 'HR' && layout.hrConvert !== null ? layout.hrConvert(value.value) : value.value
    return { kind: 'present', value: converted }
  }

  const enqueueAndSend = (model: Model, nextModel: Omit<Model, 'outbox' | 'inFlight' | 'dropped'>, messages: readonly DeviceMessage[]): Return => {
    const held = [...model.outbox, ...messages]
    const drop = Math.max(0, held.length - cap)
    const outbox = held.slice(drop)
    const send = !model.inFlight && outbox.length > 0
    return {
      model: {
        ...nextModel,
        outbox,
        inFlight: model.inFlight || send,
        dropped: model.dropped + drop,
      },
      commands: send ? [SendBatch({ batch: outbox })] : [],
    }
  }

  const init = (): Return => ({
    model: {
      now: null,
      startedAt: null,
      taken: null,
      sequence: 1,
      outbox: [],
      inFlight: false,
      answeredAt: null,
      refused: 0,
      dropped: 0,
      arterial: initialArterialState(),
      abpStatus: null,
      direct: {},
      waveform: initialWaveformState(),
      live: liveStream !== undefined ? { kind: 'connecting', url: liveStream.url } : { kind: 'recorded' },
    },
  })

  const advanceLive = (
    model: Model,
    live: Extract<LiveState, { readonly kind: 'live' }>,
    targetTime: PatientTime,
    observations: readonly Observation[],
    flushBoundary: boolean,
  ): {
    readonly now: PatientTime
    readonly startedAt: PatientTime
    readonly taken: PatientTime | null
    readonly sequence: number
    readonly arterial: ArterialState
    readonly abpStatus: ArterialStatus | null
    readonly direct: DirectTiles
    readonly waveform: WaveformState
    readonly live: Extract<LiveState, { readonly kind: 'live' }>
    readonly emitted: readonly DeviceMessage[]
  } => {
    const layout = resolveLayout(live.header.channels.map((c) => c.row), live.header.channels, live.header.periodNs)
    const patient = options.patient ?? live.header.runIdentity
    const streamTime = later(live.streamTime, targetTime)
    let sequence = model.sequence
    let arterial = model.arterial
    let abpStatus = model.abpStatus
    let now = model.now ?? floorTo(streamTime, SECOND)
    let taken = model.taken
    let nextCommitSecond = live.nextCommitSecond
    let statementSent = live.statementSent
    let pendingHr = live.pendingHr
    let pendingAbp = live.pendingAbp
    const direct: Record<string, DeviceValue> = { ...model.direct }
    const emitted: DeviceMessage[] = []
    const abpWaveObs: Observation[] = []

    const emitReading = (vital: Vital, collected: PatientTime, available: PatientTime, value: DeviceValue) => {
      emitted.push({
        kind: 'reading',
        device: DEVICE,
        boot,
        patient,
        sequence: branded(sequence++, isSequence, 'a sequence number'),
        vital,
        collected,
        available,
        value,
      })
    }

    const commitSecond = (tick: PatientTime) => {
      if (!statementSent) {
        emitted.push(statementAt(patient, layout, sequence++, tick))
        statementSent = true
      }
      if (layout.hrSourced && pendingHr !== null) {
        const hrValue = convertDirect(layout, 'HR', pendingHr)
        direct['HR'] = hrValue
        emitReading('HR', pendingHr.collected, pendingHr.available, hrValue)
        pendingHr = null
      }
      if (layout.abpWaveform) {
        const status = arterialStatusAt(arterial, tick, layout.maxStepNs)
        abpStatus = status
        for (const vital of ABP_VITALS) {
          const value: DeviceValue =
            status.kind === 'beat'
              ? {
                  kind: 'present',
                  value: vital === 'ABP sys' ? status.beat.systolic : vital === 'ABP dia' ? status.beat.diastolic : status.beat.mean,
                }
              : { kind: 'absent', reason: status.reason }
          emitReading(vital, tick, tick, value)
        }
      } else if (layout.abpMeanDirect && pendingAbp !== null) {
        const val = convertDirect(layout, 'ABP mean', pendingAbp)
        direct['ABP mean'] = val
        emitReading('ABP mean', pendingAbp.collected, pendingAbp.available, val)
        pendingAbp = null
      }
      now = tick
      taken = tick
    }

    for (const obs of observations) {
      const released = releaseTime(obs)
      while (released > nextCommitSecond) {
        commitSecond(nextCommitSecond)
        nextCommitSecond = add(nextCommitSecond, SECOND)
      }
      if (layout.hrSourced && obs.channel === layout.hrChannel) {
        pendingHr = obs
      }
      if (layout.abpWaveform && obs.channel === layout.abpChannel) {
        arterial = stepArterial(arterial, obs, layout.maxStepNs)
        abpWaveObs.push(obs)
      } else if (layout.abpMeanDirect && obs.channel === layout.abpChannel) {
        pendingAbp = obs
      }
    }

    while (flushBoundary ? streamTime >= nextCommitSecond : streamTime > nextCommitSecond) {
      commitSecond(nextCommitSecond)
      nextCommitSecond = add(nextCommitSecond, SECOND)
    }

    const waveform = layout.abpWaveform
      ? appendWaveform(model.waveform, abpWaveObs, streamTime, layout.maxStepNs)
      : model.waveform

    return {
      now,
      startedAt: model.startedAt ?? now,
      taken,
      sequence,
      arterial,
      abpStatus,
      direct,
      waveform,
      live: {
        ...live,
        streamTime,
        nextCommitSecond,
        statementSent,
        pendingHr,
        pendingAbp,
      },
      emitted,
    }
  }

  const update = (model: Model, message: Message): Return =>
    Message.match<Return>(message, {
      SecondPassed: ({ now }) => {
        if (recordedFeed === undefined || recordedLayout === null || options.patient === undefined) return { model }
        const feed = recordedFeed
        const layout = recordedLayout
        const patient = options.patient
        let sequence = model.sequence
        let arterial = model.arterial
        let abpStatus = model.abpStatus
        let waveform = model.waveform
        const direct: Record<string, DeviceValue> = { ...model.direct }
        const readings: DeviceMessage[] = model.taken === null ? [statementAt(patient, layout, sequence++, now)] : []

        const emit = (vital: Vital, collected: PatientTime, available: PatientTime, value: DeviceValue) => {
          readings.push({
            kind: 'reading',
            device: DEVICE,
            boot,
            patient,
            sequence: branded(sequence++, isSequence, 'a sequence number'),
            vital,
            collected,
            available,
            value,
          })
        }

        if (layout.abpWaveform && model.waveform.cursor === null) {
          const waveAfter = now > WAVEFORM_WINDOW_NS ? add(now, seconds(-WAVEFORM_WINDOW_S)) : undefined
          const bootAbp = feed.between(waveAfter, now).filter((obs) => obs.channel === layout.abpChannel)
          waveform = appendWaveform(waveform, bootAbp, now, layout.maxStepNs)
        }

        if (layout.highRate) {
          let cursor = model.taken ?? (now >= seconds(1) ? add(now, seconds(-1)) : undefined)
          const abpWaveObs: Observation[] = []
          for (const tick of stepTimes(model.taken, now)) {
            const slice = feed.between(cursor, tick)
            cursor = tick
            let latestHr: Observation | undefined
            for (const obs of slice) {
              if (layout.hrSourced && obs.channel === layout.hrChannel) latestHr = obs
              if (layout.abpWaveform && obs.channel === layout.abpChannel) {
                arterial = stepArterial(arterial, obs, layout.maxStepNs)
                abpWaveObs.push(obs)
              }
            }
            if (latestHr !== undefined) {
              const hrValue = convertDirect(layout, 'HR', latestHr)
              direct['HR'] = hrValue
              emit('HR', latestHr.collected, latestHr.available, hrValue)
            }
            if (layout.abpWaveform) {
              const status = arterialStatusAt(arterial, tick, layout.maxStepNs)
              abpStatus = status
              for (const vital of ABP_VITALS) {
                const value: DeviceValue =
                  status.kind === 'beat'
                    ? {
                        kind: 'present',
                        value: vital === 'ABP sys' ? status.beat.systolic : vital === 'ABP dia' ? status.beat.diastolic : status.beat.mean,
                      }
                    : { kind: 'absent', reason: status.reason }
                emit(vital, tick, tick, value)
              }
            } else if (layout.abpMeanDirect) {
              const latestAbp = slice.filter((o) => o.channel === layout.abpChannel).at(-1)
              if (latestAbp !== undefined) {
                const val = convertDirect(layout, 'ABP mean', latestAbp)
                direct['ABP mean'] = val
                emit('ABP mean', latestAbp.collected, latestAbp.available, val)
              }
            }
          }
          if (layout.abpWaveform) {
            waveform = appendWaveform(waveform, abpWaveObs, now, layout.maxStepNs)
          }
        } else {
          const after = model.taken ?? (now >= seconds(1) ? add(now, seconds(-1)) : undefined)
          const fresh = model.taken === null || now > model.taken ? feed.between(after, now) : []
          for (const observation of fresh) {
            const vital: 'HR' | 'ABP mean' | undefined =
              layout.hrSourced && observation.channel === layout.hrChannel
                ? 'HR'
                : layout.abpMeanDirect && observation.channel === layout.abpChannel
                  ? 'ABP mean'
                  : undefined
            if (vital === undefined) continue
            const val = convertDirect(layout, vital, observation)
            direct[vital] = val
            emit(vital, observation.collected, observation.available, val)
          }
        }

        return enqueueAndSend(
          model,
          {
            ...model,
            now,
            startedAt: model.startedAt ?? now,
            taken: model.taken === null || now > model.taken ? now : model.taken,
            sequence,
            arterial,
            abpStatus,
            direct,
            waveform,
          },
          readings,
        )
      },
      WaveformAdvanced: ({ at }) => {
        if (recordedFeed === undefined || recordedLayout === null || !recordedLayout.abpWaveform || model.now === null) {
          return { model }
        }
        const after = model.waveform.cursor ?? (at > WAVEFORM_WINDOW_NS ? add(at, seconds(-WAVEFORM_WINDOW_S)) : undefined)
        const fresh = recordedFeed.between(after, at).filter((obs) => obs.channel === recordedLayout.abpChannel)
        const waveform = appendWaveform(model.waveform, fresh, at, recordedLayout.maxStepNs)
        return waveform === model.waveform ? { model } : { model: { ...model, waveform } }
      },
      StreamHeader: ({ header }) => {
        if (liveStream === undefined) return { model }
        const layout = resolveLayout(header.channels.map((c) => c.row), header.channels, header.periodNs)
        const prev = model.live
        const prevHeader = liveHeaderOf(prev)
        const sameRun =
          prevHeader !== null &&
          prevHeader.runIdentity === header.runIdentity &&
          prevHeader.lensDigest === header.lensDigest
        const candidateSecond = firstCommitSecond(header.timeNs)
        const prevCommit =
          sameRun && (prev.kind === 'live' || prev.kind === 'disconnected') ? prev.nextCommitSecond : null
        const nextCommitSecond = prevCommit !== null && prevCommit > candidateSecond ? prevCommit : candidateSecond
        const statementSent =
          sameRun && (prev.kind === 'live' || prev.kind === 'disconnected') ? prev.statementSent : false
        const baseNow = floorTo(header.timeNs, SECOND)
        const waveformBase = sameRun ? model.waveform : initialWaveformState()
        const waveform = layout.abpWaveform
          ? appendWaveform(waveformBase, [], header.timeNs, layout.maxStepNs)
          : initialWaveformState()

        return {
          model: {
            ...model,
            now: sameRun && model.now !== null ? model.now : baseNow,
            startedAt: model.startedAt ?? baseNow,
            arterial: sameRun ? model.arterial : initialArterialState(),
            abpStatus: sameRun ? model.abpStatus : null,
            direct: sameRun ? model.direct : {},
            waveform,
            live: {
              kind: 'live',
              url: liveStream.url,
              header,
              pace: header.pace,
              streamTime: header.timeNs,
              nextCommitSecond,
              statementSent,
              pendingHr: sameRun && (prev.kind === 'live' || prev.kind === 'disconnected') ? prev.pendingHr : null,
              pendingAbp: sameRun && (prev.kind === 'live' || prev.kind === 'disconnected') ? prev.pendingAbp : null,
              paceInFlight: false,
              paceNotice: '',
            },
          },
        }
      },
      StreamBatch: ({ timeNs, observations }) => {
        if (model.live.kind !== 'live') return { model }
        const step = advanceLive(model, model.live, timeNs, observations, false)
        return enqueueAndSend(
          model,
          {
            ...model,
            now: step.now,
            startedAt: step.startedAt,
            taken: step.taken,
            sequence: step.sequence,
            arterial: step.arterial,
            abpStatus: step.abpStatus,
            direct: step.direct,
            waveform: step.waveform,
            live: step.live,
          },
          step.emitted,
        )
      },
      StreamHeartbeat: ({ timeNs, pace }) => {
        if (model.live.kind !== 'live') return { model }
        const step = advanceLive(model, { ...model.live, pace }, timeNs, [], false)
        return enqueueAndSend(
          model,
          {
            ...model,
            now: step.now,
            startedAt: step.startedAt,
            taken: step.taken,
            sequence: step.sequence,
            arterial: step.arterial,
            abpStatus: step.abpStatus,
            direct: step.direct,
            waveform: step.waveform,
            live: step.live,
          },
          step.emitted,
        )
      },
      StreamEnded: ({ timeNs, pace, seal }) => {
        if (model.live.kind === 'recorded') return { model }
        if (model.live.kind === 'live') {
          const step = advanceLive(model, { ...model.live, pace }, timeNs, [], true)
          return enqueueAndSend(
            model,
            {
              ...model,
              now: step.now,
              startedAt: step.startedAt,
              taken: step.taken,
              sequence: step.sequence,
              arterial: step.arterial,
              abpStatus: step.abpStatus,
              direct: step.direct,
              waveform: step.waveform,
              live: { kind: 'ended', url: model.live.url, header: model.live.header, pace, streamTime: step.live.streamTime, seal },
            },
            step.emitted,
          )
        }
        return {
          model: {
            ...model,
            live: {
              kind: 'ended',
              url: model.live.url,
              header: liveHeaderOf(model.live),
              pace,
              streamTime: timeNs,
              seal,
            },
          },
        }
      },
      StreamFaulted: ({ timeNs, pace, reason }) => {
        if (model.live.kind === 'recorded') return { model }
        if (model.live.kind === 'live') {
          const step = advanceLive(model, { ...model.live, pace }, timeNs, [], true)
          return enqueueAndSend(
            model,
            {
              ...model,
              now: step.now,
              startedAt: step.startedAt,
              taken: step.taken,
              sequence: step.sequence,
              arterial: step.arterial,
              abpStatus: step.abpStatus,
              direct: step.direct,
              waveform: step.waveform,
              live: { kind: 'faulted', url: model.live.url, header: model.live.header, pace, streamTime: step.live.streamTime, reason },
            },
            step.emitted,
          )
        }
        return {
          model: {
            ...model,
            live: {
              kind: 'faulted',
              url: model.live.url,
              header: liveHeaderOf(model.live),
              pace,
              streamTime: timeNs,
              reason,
            },
          },
        }
      },
      StreamDisconnected: ({ reason }) => {
        if (model.live.kind === 'recorded' || model.live.kind === 'ended' || model.live.kind === 'faulted') {
          return { model }
        }
        if (model.live.kind === 'live') {
          return {
            model: {
              ...model,
              live: {
                kind: 'disconnected',
                url: model.live.url,
                header: model.live.header,
                pace: model.live.pace,
                streamTime: model.live.streamTime,
                nextCommitSecond: model.live.nextCommitSecond,
                statementSent: model.live.statementSent,
                pendingHr: model.live.pendingHr,
                pendingAbp: model.live.pendingAbp,
                reason,
              },
            },
          }
        }
        if (model.live.kind === 'disconnected') {
          return { model: { ...model, live: { ...model.live, reason } } }
        }
        return {
          model: {
            ...model,
            live: {
              kind: 'disconnected',
              url: model.live.url,
              header: null,
              pace: null,
              streamTime: null,
              nextCommitSecond: null,
              statementSent: false,
              pendingHr: null,
              pendingAbp: null,
              reason,
            },
          },
        }
      },
      PaceRequested: ({ command }) => {
        if (model.live.kind !== 'live' || model.live.paceInFlight || streamControl === null) return { model }
        return {
          model: { ...model, live: { ...model.live, paceInFlight: true, paceNotice: '' } },
          commands: [SetPace({ command })],
        }
      },
      PaceAnswered: ({ timeNs, pace }) => {
        if (model.live.kind !== 'live') return { model }
        return {
          model: {
            ...model,
            live: {
              ...model.live,
              pace,
              streamTime: later(model.live.streamTime, timeNs),
              paceInFlight: false,
              paceNotice: '',
            },
          },
        }
      },
      PaceEnded: () => {
        if (model.live.kind !== 'live') return { model }
        return {
          model: {
            ...model,
            live: { ...model.live, paceInFlight: false, paceNotice: 'The live stream has already ended.' },
          },
        }
      },
      PaceFailed: ({ reason }) => {
        if (model.live.kind !== 'live') return { model }
        return {
          model: {
            ...model,
            live: { ...model.live, paceInFlight: false, paceNotice: `Pace change failed: ${reason}.` },
          },
        }
      },
      BatchAnswered: ({ answers }) => {
        const answered = new Set(answers.map((a) => `${a.boot} ${a.sequence}`))
        return {
          model: {
            ...model,
            inFlight: false,
            outbox: model.outbox.filter((m) => !answered.has(`${m.boot} ${m.sequence}`)),
            answeredAt: model.now,
            refused: model.refused + answers.filter((a) => a.answer === 'refused').length,
          },
        }
      },
      BatchUnanswered: () => ({ model: { ...model, inFlight: false } }),
      RetryLink: () => {
        if (model.inFlight || model.outbox.length === 0) return { model }
        return {
          model: { ...model, inFlight: true },
          commands: [SendBatch({ batch: model.outbox })],
        }
      },
    })

  const tileText = (model: Model, row: VitalRow): string => {
    const { vital } = row
    const layout = activeLayout(model)
    if (model.now === null || layout === null) return ''
    if (!isVital(vital) || !layoutSourced(layout, vital)) return 'no source'
    if (layout.abpWaveform && (vital === 'ABP sys' || vital === 'ABP dia' || vital === 'ABP mean')) {
      const status = model.abpStatus ?? arterialStatusAt(model.arterial, model.now, layout.maxStepNs)
      if (status.kind === 'absent') return status.words
      const number = vital === 'ABP sys' ? status.beat.systolic : vital === 'ABP dia' ? status.beat.diastolic : status.beat.mean
      return `${whole(number)} ${row.unit}`
    }
    const latest = model.direct[vital]
    if (latest === undefined) return 'no reading yet'
    return latest.kind === 'present' ? `${whole(latest.value)} ${row.unit}` : latest.reason
  }

  const feedText = (model: Model): string => {
    const layout = activeLayout(model)
    const assumed = layout?.assumedPressureUnit ? ' Pressure unit assumed mmHg.' : ''
    if (recordedFeed !== undefined && options.patient !== undefined) {
      const ended = model.now !== null && model.now >= recordedFeed.end ? ` The recorded feed ended at ${formatClock(recordedFeed.end)}.` : ''
      return `Fed a recorded synthetic run, patient ${options.patient}.${assumed}${ended}`
    }
    const patient = activePatient(model)
    const live = model.live
    if (live.kind === 'connecting') return `Connecting to live synthetic stream at ${live.url}.`
    if (live.kind === 'live') {
      return `Fed a live synthetic stream (${live.header.lens} lens, pace ${formatPace(live.pace)}), patient ${patient}.${assumed}`
    }
    if (live.kind === 'ended') {
      return `Fed a live synthetic stream${patient !== null ? `, patient ${patient}` : ''}.${assumed} The live stream ended at ${formatClock(live.streamTime)} (seal ${live.seal.slice(0, 12)}).`
    }
    if (live.kind === 'faulted') {
      return `Fed a live synthetic stream${patient !== null ? `, patient ${patient}` : ''}.${assumed} Stopped by an engine fault at ${formatClock(live.streamTime)}: ${live.reason}`
    }
    if (live.kind === 'disconnected') {
      return `Live synthetic stream${patient !== null ? `, patient ${patient}` : ''} at ${live.url}: ${live.reason}.`
    }
    return ''
  }

  const paceView = (model: Model, h: HtmlBuilder<Message>): Html[] => {
    const live = model.live
    if (live.kind === 'recorded') return []
    const pace = live.kind === 'connecting' ? null : live.pace
    const controlsEnabled = live.kind === 'live' && !live.paceInFlight
    const paused = pace === 0
    const toggleCommand: PaceCommand = paused ? 'resume' : 'pause'
    const rates: readonly { readonly id: string; readonly label: string; readonly command: PaceCommand }[] = [
      { id: 'pace-1', label: '1x', command: '1' },
      { id: 'pace-2', label: '2x', command: '2' },
      { id: 'pace-4', label: '4x', command: '4' },
      { id: 'pace-unbounded', label: 'Unbounded', command: 'unbounded' },
    ]
    return [
      h.div([h.Id('pace-controls')], [
        h.span([h.Id('pace')], [pace === null ? 'Pace: connecting' : `Pace: ${formatPace(pace)}`]),
        h.button(
          [h.Id('pace-toggle'), h.Type('button'), h.Disabled(!controlsEnabled), h.OnClick(Message.PaceRequested({ command: toggleCommand }))],
          [paused ? 'Resume' : 'Pause'],
        ),
        ...rates.map((rate) =>
          h.button(
            [h.Id(rate.id), h.Type('button'), h.Disabled(!controlsEnabled), h.OnClick(Message.PaceRequested({ command: rate.command }))],
            [rate.label],
          ),
        ),
        ...(live.kind === 'live' && live.paceNotice !== '' ? [h.span([h.Id('pace-notice')], [live.paceNotice])] : []),
      ]),
    ]
  }

  const waveformView = (model: Model, h: HtmlBuilder<Message>): Html => {
    const layout = activeLayout(model)
    if (layout === null) {
      return h.section([h.Id('waveform'), h.DataAttribute('source', 'connecting'), h.DataAttribute('samples', '0'), h.DataAttribute('segments', '0')], [
        h.h2([h.Id('waveform-title')], ['Arterial pressure waveform']),
        h.p([h.Id('waveform-status')], ['Waiting for stream header.']),
      ])
    }
    if (!layout.abpWaveform) {
      return h.section([h.Id('waveform'), h.DataAttribute('source', 'no source'), h.DataAttribute('samples', '0'), h.DataAttribute('segments', '0')], [
        h.h2([h.Id('waveform-title')], ['Arterial pressure waveform']),
        h.p([h.Id('waveform-status')], ['no waveform source']),
      ])
    }

    const geom = waveformGeometry(model.waveform, layout.maxStepNs)
    const unitLabel = layout.assumedPressureUnit ? 'assumed mmHg' : 'mmHg'
    let statusWords: string
    if (geom.span === null || geom.presentCount === 0) {
      statusWords = geom.latest !== null && geom.latest.kind === 'absent' ? geom.latest.reason : 'waiting for samples'
    } else if (geom.latest !== null && geom.latest.kind === 'absent') {
      statusWords = `${geom.scale.min}–${geom.scale.max} ${unitLabel} · ${WAVEFORM_WINDOW_S} s window · ${geom.latest.reason}`
    } else if (geom.latest !== null && geom.span.to - geom.latest.t > layout.maxStepNs) {
      statusWords = `${geom.scale.min}–${geom.scale.max} ${unitLabel} · ${WAVEFORM_WINDOW_S} s window · signal interrupted`
    } else {
      statusWords = `${geom.scale.min}–${geom.scale.max} ${unitLabel} · ${WAVEFORM_WINDOW_S} s window · ${formatClock(geom.span.from)} to ${formatClock(geom.span.to)}`
    }

    const svgChildren: Html[] = [
      h.rect([h.X('0'), h.Y('0'), h.Width(String(geom.width)), h.Height(String(geom.height)), h.Fill('#0f172a')], []),
      ...geom.gridLines.flatMap((line) => [
        h.line([
          h.X1(String(geom.plot.left)),
          h.Y1(line.y.toFixed(1)),
          h.X2(String(geom.plot.left + geom.plot.width)),
          h.Y2(line.y.toFixed(1)),
          h.Stroke('#1e293b'),
          h.StrokeWidth('1'),
        ], []),
        h.text([
          h.X(String(geom.plot.left - 6)),
          h.Y((line.y + 4).toFixed(1)),
          h.Fill('#94a3b8'),
          h.FontSize('11'),
          h.TextAnchor('end'),
        ], [String(line.value)]),
      ]),
      ...geom.secondMarks.flatMap((mark) => {
        const wholeSeconds = Math.floor(mark.t / SECOND)
        const showLabel = wholeSeconds % 2 === 0
        return [
          h.line([
            h.X1(mark.x.toFixed(1)),
            h.Y1(String(geom.plot.top)),
            h.X2(mark.x.toFixed(1)),
            h.Y2(String(geom.plot.top + geom.plot.height)),
            h.Stroke('#1e293b'),
            h.StrokeWidth('1'),
            h.StrokeDasharray('3 3'),
          ], []),
          ...(showLabel
            ? [
                h.text([
                  h.X(mark.x.toFixed(1)),
                  h.Y(String(geom.height - 6)),
                  h.Fill('#94a3b8'),
                  h.FontSize('10'),
                  h.TextAnchor('middle'),
                ], [formatClock(mark.t)]),
              ]
            : []),
        ]
      }),
      ...geom.segments.map((d) =>
        h.path([
          h.DataAttribute('waveform', 'segment'),
          h.D(d),
          h.Fill('none'),
          h.Stroke('#f43f5e'),
          h.StrokeWidth('1.75'),
          h.StrokeLinecap('round'),
          h.StrokeLinejoin('round'),
        ], []),
      ),
    ]

    return h.section(
      [
        h.Id('waveform'),
        h.DataAttribute('source', 'sourced'),
        h.DataAttribute('samples', String(geom.presentCount)),
        h.DataAttribute('segments', String(geom.segments.length)),
      ],
      [
        h.h2([h.Id('waveform-title')], [`Arterial pressure waveform (${unitLabel})`]),
        h.p([h.Id('waveform-status')], [statusWords]),
        h.svg(
          [
            h.Id('waveform-svg'),
            h.ViewBox(`0 0 ${geom.width} ${geom.height}`),
            h.Width(String(geom.width)),
            h.Height(String(geom.height)),
            h.Role('img'),
            h.AriaLabel('Arterial pressure waveform'),
          ],
          svgChildren,
        ),
      ],
    )
  }

  const view = (model: Model, h: HtmlBuilder<Message>): Html =>
    h.div([h.Id('monitor')], [
      h.h1([], ['Bedside monitor']),
      h.p([h.Id('clock')], [model.now === null ? 'Starting.' : `Patient time ${formatClock(model.now)}`]),
      h.p([h.Id('feed')], [feedText(model)]),
      ...paceView(model, h),
      h.p([h.Id('link')], [linkWords(model)]),
      h.table([h.Id('tiles')], [
        h.tbody(
          [],
          vitals.map((row) =>
            h.tr([h.DataAttribute('vital', row.vital)], [
              h.th([], [`${row.label} (${row.unit})`]),
              h.td([h.DataAttribute('tile', row.vital)], [tileText(model, row)]),
            ]),
          ),
        ),
      ]),
      waveformView(model, h),
    ])

  return { init, update, view, SendBatch, SetPace, messageFor, paceMessageFor }
}

export function messageForStreamItem(item: StreamFeedItem): Message {
  switch (item.kind) {
    case 'header':
      return Message.StreamHeader({ header: item.header })
    case 'batch':
      return Message.StreamBatch({ timeNs: item.timeNs, observations: item.observations })
    case 'heartbeat':
      return Message.StreamHeartbeat({ timeNs: item.timeNs, pace: item.pace })
    case 'end':
      return Message.StreamEnded({ timeNs: item.timeNs, pace: item.pace, seal: item.seal })
    case 'fault':
      return Message.StreamFaulted({ timeNs: item.timeNs, pace: item.pace, reason: item.reason })
    case 'disconnected':
      return Message.StreamDisconnected({ reason: item.reason })
  }
}

const TICK_MARGIN_MS = 30
const WAVEFORM_FRAME_MS = 50

export function start(container: HTMLElement, options: MonitorOptions & { readonly anchor?: WallTime }): void {
  const program = monitor(options)
  if (options.feed !== undefined) {
    const clock: PatientClock = { start: options.feed.start, end: options.feed.end, anchor: options.anchor ?? wallTime(Date.now()) }
    const tick = Effect.sync(() => Message.SecondPassed({ now: patientTimeAt(clock, wallTime(Date.now())) }))
    const next = Effect.suspend(() => Effect.sleep(msUntilNextSecond(clock, wallTime(Date.now())) + TICK_MARGIN_MS)).pipe(Effect.andThen(tick))
    const waveformTick = Stream.tick(`${WAVEFORM_FRAME_MS} millis`).pipe(
      Stream.map(() => Message.WaveformAdvanced({ at: patientTimeExact(clock, wallTime(Date.now())) })),
    )
    const subscriptions = Subscription.make<Model, Message>()(() => ({
      clock: Subscription.persistentEntry(Stream.concat(Stream.fromEffect(tick), Stream.fromEffectRepeat(next))),
      waveform: Subscription.persistentEntry(waveformTick),
    }))
    Runtime.run(Runtime.makeElement({ Model, init: program.init, update: program.update, view: program.view, subscriptions, container }))
    return
  }

  const streamUrl = options.stream.url
  const liveMessages = Stream.unwrap(
    Effect.sync(() => {
      const controller = new AbortController()
      return Stream.fromAsyncIterable(subscribeStream(streamUrl, { signal: controller.signal }), (error) =>
        error instanceof Error ? error.message : String(error),
      ).pipe(
        Stream.map(messageForStreamItem),
        Stream.catch((reason) => Stream.make(Message.StreamDisconnected({ reason }))),
        Stream.ensuring(Effect.sync(() => controller.abort())),
      )
    }),
  )
  const subscriptions = Subscription.make<Model, Message>()((entry) => ({
    stream: Subscription.persistentEntry(liveMessages),
    retry: entry(
      { needsRetry: Schema.Boolean },
      {
        modelToDependencies: (model) => ({ needsRetry: model.outbox.length > 0 && !model.inFlight }),
        dependenciesToStream: ({ needsRetry }) =>
          needsRetry ? Stream.tick('1 second').pipe(Stream.map(() => Message.RetryLink())) : Stream.empty,
      },
    ),
  }))
  Runtime.run(Runtime.makeElement({ Model, init: program.init, update: program.update, view: program.view, subscriptions, container }))
}
