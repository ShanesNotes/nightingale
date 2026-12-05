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
  type PatientClock,
  type PatientTime,
  patientTimeAt,
  SECOND,
  seconds,
  msUntilNextSecond,
  type WallTime,
  wallTime,
} from '../time.ts'
import { isVital, perVital, VITALS, type Vital, type VitalRow } from '../vitals.ts'
import {
  type ArterialState,
  arterialStatusAt,
  initialArterialState,
  isArterialState,
  maxStepFor,
  stepArterial,
} from './arterial.ts'
import type { Link, LinkResult } from './link.ts'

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

export type MonitorOptions = {
  readonly patient: PatientId
  readonly feed: Feed
  readonly link: Link
  readonly boot: BootId
  readonly cap?: number
  readonly vitals?: readonly VitalRow[]
}

function branded<T>(value: unknown, is: (v: unknown) => v is T, what: string): T {
  if (!is(value)) throw new Error(`${String(value)} is not ${what}`)
  return value
}

const DEVICE = branded('synthetic-bedside-monitor', isDeviceId, 'a device id')
const HR_ROW = 'algebraic/CV/rate/body'
const ABP_ROW = 'algebraic/CV/blood pressure/systemic arteries'
const ABP_VITALS: readonly ('ABP sys' | 'ABP dia' | 'ABP mean')[] = ['ABP sys', 'ABP dia', 'ABP mean']

type DirectTiles = Readonly<Record<string, DeviceValue>>

const isDirectTiles = (value: unknown): value is DirectTiles =>
  typeof value === 'object' &&
  value !== null &&
  !Array.isArray(value) &&
  Object.values(value).every((item) => parseDeviceValue(item).ok)

const PatientTimeSchema = Schema.declare(isPatientTime)
const DeviceMessageSchema = Schema.declare((value: unknown): value is DeviceMessage => parseDeviceMessage(value).ok)
const AnswersSchema = Schema.declare((value: unknown): value is readonly MessageAnswer[] => parseAnswers({ answers: value }).ok)
const ArterialStateSchema = Schema.declare(isArterialState)
const DirectTilesSchema = Schema.declare(isDirectTiles)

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
  direct: DirectTilesSchema,
})
export type Model = typeof Model.Type

export const Message = defineMessageUnion({
  SecondPassed: { now: PatientTimeSchema },
  BatchAnswered: { answers: AnswersSchema },
  BatchUnanswered: {},
})
export type Message = typeof Message.Type

type Return = Update.Return<Model, Message>

const whole = (value: number) => String(Math.round(value))

const counted = (n: number, what: string) => `${n} ${what}${n === 1 ? '' : 's'}`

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

export function monitor(options: MonitorOptions) {
  const { feed, link, boot, patient, cap = OUTBOX_CAP, vitals = VITALS } = options
  const hrChannel = feed.channels.indexOf(HR_ROW)
  const hrMeta = hrChannel >= 0 ? feed.lens?.[hrChannel] : undefined
  const hrConvert = hrChannel >= 0 ? hrConverter(hrMeta?.unit ?? null) : null
  const hrSourced = hrConvert !== null

  const abpChannel = feed.channels.indexOf(ABP_ROW)
  const abpMeta = abpChannel >= 0 ? feed.lens?.[abpChannel] : undefined
  const abpUnit = abpMeta?.unit ?? null
  const abpUnitKnown = abpUnit === 'mmHg'
  const abpUnitAllowed = abpUnitKnown || abpUnit === null
  const abpWaveform =
    abpChannel >= 0 && abpUnitAllowed && abpMeta !== undefined && abpMeta.statistic === 'sample' && abpMeta.windowNs < SECOND
  const abpMeanDirect = abpChannel >= 0 && abpUnitAllowed && !abpWaveform
  const assumedPressureUnit = (abpWaveform || abpMeanDirect) && !abpUnitKnown

  const periodNs = feed.periodNs ?? abpMeta?.windowNs ?? hrMeta?.windowNs ?? SECOND
  const highRate = abpWaveform || periodNs < SECOND
  const maxStepNs = maxStepFor(abpMeta?.windowNs ?? periodNs)

  const sourced = (vital: string): boolean => {
    if (vital === 'HR') return hrSourced
    if (vital === 'ABP sys' || vital === 'ABP dia') return abpWaveform
    if (vital === 'ABP mean') return abpWaveform || abpMeanDirect
    return false
  }

  const messageFor = (result: LinkResult) =>
    result.kind === 'answered' ? Message.BatchAnswered({ answers: result.answers }) : Message.BatchUnanswered()

  const SendBatch = Command.define('SendBatch', {
    args: { batch: Schema.Array(DeviceMessageSchema) },
    messages: [Message.BatchAnswered, Message.BatchUnanswered],
    execute: ({ batch }) => Effect.promise(() => link.send(batch)).pipe(Effect.map(messageFor)),
  })

  const statementAt = (sequence: number, now: PatientTime): ChannelStatement => ({
    kind: 'statement',
    device: DEVICE,
    boot,
    patient,
    sequence: branded(sequence, isSequence, 'a sequence number'),
    at: now,
    channels: perVital((vital) => (sourced(vital) ? 'sourced' : 'no source')),
  })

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
      direct: {},
    },
  })

  const convertDirect = (vital: 'HR' | 'ABP mean', observation: Observation): DeviceValue => {
    const { value } = observation
    if (value.kind !== 'present') return { kind: 'absent', reason: value.kind }
    const converted = vital === 'HR' && hrConvert !== null ? hrConvert(value.value) : value.value
    return { kind: 'present', value: converted }
  }

  const update = (model: Model, message: Message): Return =>
    Message.match<Return>(message, {
      SecondPassed: ({ now }) => {
        let sequence = model.sequence
        let arterial = model.arterial
        const direct: Record<string, DeviceValue> = { ...model.direct }
        const readings: DeviceMessage[] = model.taken === null ? [statementAt(sequence++, now)] : []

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

        if (highRate) {
          let cursor = model.taken ?? (now >= seconds(1) ? add(now, seconds(-1)) : undefined)
          for (const tick of stepTimes(model.taken, now)) {
            const slice = feed.between(cursor, tick)
            cursor = tick
            let latestHr: Observation | undefined
            for (const obs of slice) {
              if (hrSourced && obs.channel === hrChannel) latestHr = obs
              if (abpWaveform && obs.channel === abpChannel) arterial = stepArterial(arterial, obs, maxStepNs)
            }
            if (latestHr !== undefined) {
              const hrValue = convertDirect('HR', latestHr)
              direct['HR'] = hrValue
              emit('HR', latestHr.collected, latestHr.available, hrValue)
            }
            if (abpWaveform) {
              const status = arterialStatusAt(arterial, tick, maxStepNs)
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
            } else if (abpMeanDirect) {
              const latestAbp = slice.filter((o) => o.channel === abpChannel).at(-1)
              if (latestAbp !== undefined) {
                const val = convertDirect('ABP mean', latestAbp)
                direct['ABP mean'] = val
                emit('ABP mean', latestAbp.collected, latestAbp.available, val)
              }
            }
          }
        } else {
          const after = model.taken ?? (now >= seconds(1) ? add(now, seconds(-1)) : undefined)
          const fresh = model.taken === null || now > model.taken ? feed.between(after, now) : []
          for (const observation of fresh) {
            const vital: 'HR' | 'ABP mean' | undefined =
              hrSourced && observation.channel === hrChannel
                ? 'HR'
                : abpMeanDirect && observation.channel === abpChannel
                  ? 'ABP mean'
                  : undefined
            if (vital === undefined) continue
            const val = convertDirect(vital, observation)
            direct[vital] = val
            emit(vital, observation.collected, observation.available, val)
          }
        }

        const held = [...model.outbox, ...readings]
        const drop = Math.max(0, held.length - cap)
        const outbox = held.slice(drop)
        const send = !model.inFlight && outbox.length > 0
        return {
          model: {
            ...model,
            now,
            startedAt: model.startedAt ?? now,
            taken: model.taken === null || now > model.taken ? now : model.taken,
            sequence,
            outbox,
            inFlight: model.inFlight || send,
            dropped: model.dropped + drop,
            arterial,
            direct,
          },
          commands: send ? [SendBatch({ batch: outbox })] : [],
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
    })

  const tileText = (model: Model, row: VitalRow): string => {
    const { vital } = row
    if (model.now === null) return ''
    if (!isVital(vital) || !sourced(vital)) return 'no source'
    if (abpWaveform && (vital === 'ABP sys' || vital === 'ABP dia' || vital === 'ABP mean')) {
      const status = arterialStatusAt(model.arterial, model.now, maxStepNs)
      if (status.kind === 'absent') return status.words
      const number = vital === 'ABP sys' ? status.beat.systolic : vital === 'ABP dia' ? status.beat.diastolic : status.beat.mean
      return `${whole(number)} ${row.unit}`
    }
    const latest = model.direct[vital]
    if (latest === undefined) return 'no reading yet'
    return latest.kind === 'present' ? `${whole(latest.value)} ${row.unit}` : latest.reason
  }

  const view = (model: Model, h: HtmlBuilder<Message>): Html =>
    h.div([h.Id('monitor')], [
      h.h1([], ['Bedside monitor']),
      h.p([h.Id('clock')], [model.now === null ? 'Starting.' : `Patient time ${formatClock(model.now)}`]),
      h.p([h.Id('feed')], [
        `Fed a recorded synthetic run, patient ${patient}.`,
        assumedPressureUnit ? ' Pressure unit assumed mmHg.' : '',
        model.now !== null && model.now >= feed.end ? ` The recorded feed ended at ${formatClock(feed.end)}.` : '',
      ]),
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
    ])

  return { init, update, view, SendBatch, messageFor }
}

const TICK_MARGIN_MS = 30

export function start(container: HTMLElement, options: MonitorOptions & { readonly anchor?: WallTime }): void {
  const program = monitor(options)
  const clock: PatientClock = { start: options.feed.start, end: options.feed.end, anchor: options.anchor ?? wallTime(Date.now()) }
  const tick = Effect.sync(() => Message.SecondPassed({ now: patientTimeAt(clock, wallTime(Date.now())) }))
  const next = Effect.suspend(() => Effect.sleep(msUntilNextSecond(clock, wallTime(Date.now())) + TICK_MARGIN_MS)).pipe(Effect.andThen(tick))
  const subscriptions = Subscription.make<Model, Message>()(() => ({
    clock: Subscription.persistentEntry(Stream.concat(Stream.fromEffect(tick), Stream.fromEffectRepeat(next))),
  }))
  Runtime.run(Runtime.makeElement({ Model, init: program.init, update: program.update, view: program.view, subscriptions, container }))
}
