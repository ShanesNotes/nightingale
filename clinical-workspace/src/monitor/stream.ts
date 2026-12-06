import { isPatientId, type Parsed, type PatientId } from '../device.ts'
import type { Absence, Observation, ObservedValue } from '../observation.ts'
import { isPatientTime, type PatientTime } from '../time.ts'

export type StreamPace = number | 'unbounded'
export type PaceCommand = 'pause' | 'resume' | '1' | '2' | '4' | 'unbounded'
export type StreamStatistic = 'sample' | 'sample_mean' | 'time_mean'

export type StreamChannel = {
  readonly row: string
  readonly method: string
  readonly unit: string | null
  readonly windowNs: number
  readonly statistic: StreamStatistic
}

export type StreamHeader = {
  readonly specId: string
  readonly lens: string
  readonly periodNs: number
  readonly channels: readonly StreamChannel[]
  readonly runIdentity: PatientId
  readonly lensDigest: string
  readonly timeNs: PatientTime
  readonly pace: StreamPace
}

export type StreamEvent =
  | { readonly kind: 'header'; readonly header: StreamHeader }
  | { readonly kind: 'observation'; readonly timeNs: PatientTime; readonly observation: Observation }
  | { readonly kind: 'heartbeat'; readonly timeNs: PatientTime; readonly pace: StreamPace }
  | { readonly kind: 'end'; readonly timeNs: PatientTime; readonly pace: StreamPace; readonly seal: string }
  | { readonly kind: 'fault'; readonly timeNs: PatientTime; readonly pace: StreamPace; readonly reason: string }

export type StreamFeedItem =
  | { readonly kind: 'header'; readonly header: StreamHeader }
  | { readonly kind: 'batch'; readonly timeNs: PatientTime; readonly observations: readonly Observation[] }
  | { readonly kind: 'heartbeat'; readonly timeNs: PatientTime; readonly pace: StreamPace }
  | { readonly kind: 'end'; readonly timeNs: PatientTime; readonly pace: StreamPace; readonly seal: string }
  | { readonly kind: 'fault'; readonly timeNs: PatientTime; readonly pace: StreamPace; readonly reason: string }
  | { readonly kind: 'disconnected'; readonly reason: string }

export type PaceResult =
  | { readonly kind: 'ok'; readonly timeNs: PatientTime; readonly pace: StreamPace }
  | { readonly kind: 'ended' }
  | { readonly kind: 'failed'; readonly reason: string }

export type StreamControl = {
  readonly setPace: (command: PaceCommand) => Promise<PaceResult>
}

export type RawSseFrame = { readonly event: string; readonly data: string }

const EXPECTED_COLUMNS = ['channel', 'collected_ns', 'available_ns', 'tag', 'hi', 'lo'] as const
const STATISTICS: readonly StreamStatistic[] = ['sample', 'sample_mean', 'time_mean']
const ABSENCES: Readonly<Record<string, Absence>> = { '1': 'not collected', '2': 'pending', '3': 'invalid signal' }
const LOOPBACK_HOSTS = new Set(['127.0.0.1', 'localhost', '[::1]'])
const MAX_BATCH_OBSERVATIONS = 64

class Malformed extends Error {}

const refuse: (reason: string) => never = (reason) => {
  throw new Malformed(reason)
}

const isRecord = (value: unknown): value is Readonly<Record<string, unknown>> =>
  typeof value === 'object' && value !== null && !Array.isArray(value)

const parseJsonObject = (raw: string, what: string): Readonly<Record<string, unknown>> => {
  let parsed: unknown
  try {
    parsed = JSON.parse(raw)
  } catch {
    refuse(`${what} is not valid JSON`)
  }
  return isRecord(parsed) ? parsed : refuse(`${what} is not an object`)
}

const parseBigUint = (value: unknown, what: string): bigint => {
  if (typeof value !== 'string' || !/^\d+$/.test(value)) refuse(`${what} is not an unsigned integer string`)
  return BigInt(value)
}

const safeNumber = (value: bigint, what: string): number =>
  value <= BigInt(Number.MAX_SAFE_INTEGER) ? Number(value) : refuse(`${what} ${value} is past the safe integer range`)

const parsePositiveNs = (value: unknown, what: string): number => {
  const ns = safeNumber(parseBigUint(value, what), what)
  return ns > 0 ? ns : refuse(`${what} must be positive`)
}

const parseTime = (value: unknown, what: string): PatientTime => {
  const ns = safeNumber(parseBigUint(value, what), what)
  return isPatientTime(ns) ? ns : refuse(`${what} is not a patient time`)
}

const parseNonEmpty = (value: unknown, what: string): string =>
  typeof value === 'string' && value.length > 0 ? value : refuse(`${what} must be a non-empty string`)

export const isStreamPace = (value: unknown): value is StreamPace =>
  value === 'unbounded' || (typeof value === 'number' && Number.isFinite(value) && value >= 0)

export const isPaceCommand = (value: unknown): value is PaceCommand =>
  value === 'pause' || value === 'resume' || value === '1' || value === '2' || value === '4' || value === 'unbounded'

const parsePace = (value: unknown): StreamPace =>
  isStreamPace(value) ? value : refuse('pace must be a non-negative finite number or unbounded')

function floatFromBits(bits: bigint): number {
  const view = new DataView(new ArrayBuffer(8))
  view.setBigUint64(0, bits, true)
  return view.getFloat64(0, true)
}

function decodeObservedValue(tag: bigint, hi: bigint, lo: bigint): ObservedValue {
  if (tag === 0n) {
    const num = floatFromBits(hi)
    return Number.isFinite(num) ? { kind: 'present', value: num } : refuse('a present observation is not finite')
  }
  const absence = ABSENCES[String(tag)] ?? refuse(`tag ${tag} names no observed value`)
  return hi === 0n && lo === 0n ? { kind: absence } : refuse(`an absence (${absence}) carries value bits`)
}

function parsing<T>(fn: () => T): Parsed<T> {
  try {
    return { ok: true, value: fn() }
  } catch (error) {
    if (error instanceof Malformed) return { ok: false, reason: error.message }
    throw error
  }
}

export function normalizeStreamUrl(raw: string): Parsed<string> {
  return parsing(() => {
    let url: URL
    try {
      url = new URL(raw.trim())
    } catch {
      refuse('stream URL is not a valid URL')
    }
    if (url.protocol !== 'http:' && url.protocol !== 'https:') refuse('stream URL must use http or https')
    if (!LOOPBACK_HOSTS.has(url.hostname.toLowerCase())) refuse('stream URL must point to a loopback host')
    if (url.search !== '' || url.hash !== '') refuse('stream URL must not carry a query or fragment')
    const path = url.pathname === '/' || url.pathname === '/events' ? '' : url.pathname.replace(/\/+$/, '')
    if (path !== '') refuse('stream URL must be the host root or /events')
    return url.origin
  })
}

export function parseStreamHeader(raw: string): Parsed<StreamHeader> {
  return parsing(() => {
    const json = parseJsonObject(raw, 'stream header')
    if (json['version'] !== 1) refuse('stream header version must be 1')
    if (json['schema'] !== 'gp-observations/1') refuse('stream header schema must be gp-observations/1')
    if (json['synthetic'] !== true) refuse('stream header must declare synthetic true')
    const specId = parseNonEmpty(json['spec_id'], 'spec_id')
    const lens = parseNonEmpty(json['lens'], 'lens')
    const lensDigest = parseNonEmpty(json['lens_digest'], 'lens_digest')
    const runIdentityRaw = parseNonEmpty(json['run_identity'], 'run_identity')
    if (!isPatientId(runIdentityRaw)) refuse('run_identity is not a valid patient id')
    const periodNs = parsePositiveNs(json['period_ns'], 'period_ns')
    const cols = json['columns']
    if (!Array.isArray(cols) || cols.length !== EXPECTED_COLUMNS.length || EXPECTED_COLUMNS.some((c, i) => cols[i] !== c)) {
      refuse('stream header columns do not match gp-observations/1')
    }
    const list = json['channels']
    if (!Array.isArray(list) || list.length === 0) refuse('stream header names no channel')
    const channels = list.map((item, index): StreamChannel => {
      if (!isRecord(item)) refuse(`channel ${index} is not an object`)
      if (item['channel'] !== index) refuse(`channel ${index} has wrong index`)
      const row = parseNonEmpty(item['row'], `channel ${index} row`)
      const method = parseNonEmpty(item['method'], `channel ${index} method`)
      const unit = item['unit']
      if (unit !== null && (typeof unit !== 'string' || unit.length === 0)) refuse(`channel ${index} has invalid unit`)
      const windowNs = parsePositiveNs(item['window_ns'], `channel ${index} window_ns`)
      const stat = item['statistic']
      if (typeof stat !== 'string' || !STATISTICS.includes(stat as StreamStatistic)) {
        refuse(`channel ${index} has unknown statistic`)
      }
      return { row, method, unit, windowNs, statistic: stat as StreamStatistic }
    })
    const timeNs = parseTime(json['time_ns'], 'time_ns')
    const pace = parsePace(json['pace'])
    return { specId, lens, periodNs, channels, runIdentity: runIdentityRaw, lensDigest, timeNs, pace }
  })
}

export function parseStreamObservation(
  raw: string,
  channelCount: number,
): Parsed<{ readonly timeNs: PatientTime; readonly observation: Observation }> {
  return parsing(() => {
    const json = parseJsonObject(raw, 'stream observation')
    const timeNs = parseTime(json['time_ns'], 'time_ns')
    const row = json['row']
    if (!Array.isArray(row) || row.length !== 6) refuse('observation row must hold six words')
    const channel = safeNumber(parseBigUint(row[0], 'channel'), 'channel')
    if (channel >= channelCount) refuse(`observation channel ${channel} out of range (${channelCount})`)
    const collected = parseTime(row[1], 'collected_ns')
    const available = parseTime(row[2], 'available_ns')
    if (available < collected) refuse('observation is available before it is collected')
    const value = decodeObservedValue(
      parseBigUint(row[3], 'tag'),
      parseBigUint(row[4], 'hi'),
      parseBigUint(row[5], 'lo'),
    )
    return { timeNs, observation: { channel, collected, available, value } }
  })
}

export function parseStreamClock(raw: string): Parsed<{ readonly timeNs: PatientTime; readonly pace: StreamPace }> {
  return parsing(() => {
    const json = parseJsonObject(raw, 'stream clock')
    return { timeNs: parseTime(json['time_ns'], 'time_ns'), pace: parsePace(json['pace']) }
  })
}

export function parseStreamEnd(raw: string): Parsed<{ readonly timeNs: PatientTime; readonly pace: StreamPace; readonly seal: string }> {
  return parsing(() => {
    const json = parseJsonObject(raw, 'stream end')
    return {
      timeNs: parseTime(json['time_ns'], 'time_ns'),
      pace: parsePace(json['pace']),
      seal: parseNonEmpty(json['seal'], 'seal'),
    }
  })
}

export function parseStreamFault(raw: string): Parsed<{ readonly timeNs: PatientTime; readonly pace: StreamPace; readonly reason: string }> {
  return parsing(() => {
    const json = parseJsonObject(raw, 'stream fault')
    const reason = typeof json['reason'] === 'string' ? json['reason'] : refuse('fault reason must be a string')
    return { timeNs: parseTime(json['time_ns'], 'time_ns'), pace: parsePace(json['pace']), reason }
  })
}

export function parseSseEvent(eventName: string, data: string, channelCount: number | null): Parsed<StreamEvent> {
  switch (eventName) {
    case 'header': {
      const parsed = parseStreamHeader(data)
      return parsed.ok ? { ok: true, value: { kind: 'header', header: parsed.value } } : parsed
    }
    case 'observation': {
      if (channelCount === null) return { ok: false, reason: 'observation arrived before stream header' }
      const parsed = parseStreamObservation(data, channelCount)
      return parsed.ok ? { ok: true, value: { kind: 'observation', ...parsed.value } } : parsed
    }
    case 'heartbeat': {
      const parsed = parseStreamClock(data)
      return parsed.ok ? { ok: true, value: { kind: 'heartbeat', ...parsed.value } } : parsed
    }
    case 'end': {
      const parsed = parseStreamEnd(data)
      return parsed.ok ? { ok: true, value: { kind: 'end', ...parsed.value } } : parsed
    }
    case 'fault': {
      const parsed = parseStreamFault(data)
      return parsed.ok ? { ok: true, value: { kind: 'fault', ...parsed.value } } : parsed
    }
    default:
      return { ok: false, reason: `unknown stream event ${eventName}` }
  }
}

export function createSseParser() {
  let buffer = ''
  let eventName = 'message'
  let dataLines: string[] = []

  const dispatch = (frames: RawSseFrame[]) => {
    if (dataLines.length > 0) {
      frames.push({ event: eventName, data: dataLines.join('\n') })
    }
    eventName = 'message'
    dataLines = []
  }

  const consumeLine = (rawLine: string, frames: RawSseFrame[]) => {
    const line = rawLine.endsWith('\r') ? rawLine.slice(0, -1) : rawLine
    if (line === '') {
      dispatch(frames)
      return
    }
    if (line.startsWith(':')) return
    const colon = line.indexOf(':')
    const field = colon === -1 ? line : line.slice(0, colon)
    const rawValue = colon === -1 ? '' : line.slice(colon + 1)
    const value = rawValue.startsWith(' ') ? rawValue.slice(1) : rawValue
    if (field === 'event') eventName = value || 'message'
    else if (field === 'data') dataLines.push(value)
  }

  return {
    push(chunk: string): readonly RawSseFrame[] {
      const frames: RawSseFrame[] = []
      buffer += chunk
      let newline = buffer.indexOf('\n')
      while (newline !== -1) {
        consumeLine(buffer.slice(0, newline), frames)
        buffer = buffer.slice(newline + 1)
        newline = buffer.indexOf('\n')
      }
      return frames
    },
    finish(): readonly RawSseFrame[] {
      const frames: RawSseFrame[] = []
      if (buffer.length > 0) {
        consumeLine(buffer, frames)
        buffer = ''
      }
      dispatch(frames)
      return frames
    },
  }
}

export function formatPace(pace: StreamPace): string {
  if (pace === 'unbounded') return 'unbounded'
  if (pace === 0) return 'paused'
  return `${pace}x`
}

export function isStreamHeader(value: unknown): value is StreamHeader {
  return (
    isRecord(value) &&
    typeof value['specId'] === 'string' &&
    typeof value['lens'] === 'string' &&
    typeof value['periodNs'] === 'number' &&
    Array.isArray(value['channels']) &&
    isPatientId(value['runIdentity']) &&
    isPatientTime(value['timeNs']) &&
    isStreamPace(value['pace'])
  )
}

export function httpStreamControl(baseUrl: string, timeoutMs = 3_000): StreamControl {
  const normalized = normalizeStreamUrl(baseUrl)
  if (!normalized.ok) throw new Error(normalized.reason)
  const paceUrl = `${normalized.value}/pace`
  return {
    async setPace(command) {
      try {
        const response = await fetch(paceUrl, {
          method: 'POST',
          body: command,
          signal: AbortSignal.timeout(timeoutMs),
        })
        if (response.status === 410) return { kind: 'ended' }
        const text = await response.text()
        if (response.status !== 200) return { kind: 'failed', reason: `pace request returned HTTP ${response.status}` }
        const parsed = parseStreamClock(text)
        return parsed.ok
          ? { kind: 'ok', timeNs: parsed.value.timeNs, pace: parsed.value.pace }
          : { kind: 'failed', reason: parsed.reason }
      } catch (error) {
        return { kind: 'failed', reason: error instanceof Error ? error.message : 'pace request failed' }
      }
    },
  }
}

const delay = (ms: number, signal?: AbortSignal) =>
  new Promise<void>((resolve) => {
    if (signal?.aborted) {
      resolve()
      return
    }
    const onAbort = () => {
      clearTimeout(timer)
      resolve()
    }
    const timer = setTimeout(() => {
      signal?.removeEventListener('abort', onAbort)
      resolve()
    }, ms)
    signal?.addEventListener('abort', onAbort, { once: true })
  })

export async function* subscribeStream(
  baseUrl: string,
  options: { readonly batchMs?: number; readonly retryMs?: number; readonly signal?: AbortSignal } = {},
): AsyncGenerator<StreamFeedItem> {
  const normalized = normalizeStreamUrl(baseUrl)
  if (!normalized.ok) {
    yield { kind: 'disconnected', reason: normalized.reason }
    return
  }
  const eventsUrl = `${normalized.value}/events`
  const batchMs = options.batchMs ?? 40
  const retryMs = options.retryMs ?? 1_000
  const externalSignal = options.signal

  while (!externalSignal?.aborted) {
    const controller = new AbortController()
    const onExternalAbort = () => controller.abort()
    externalSignal?.addEventListener('abort', onExternalAbort, { once: true })

    let reader: ReadableStreamDefaultReader<Uint8Array> | null = null
    let finishedCleanly = false
    let protocolError = false
    let flushTimer: ReturnType<typeof setTimeout> | null = null

    try {
      const response = await fetch(eventsUrl, {
        headers: { accept: 'text/event-stream' },
        signal: controller.signal,
      })
      if (response.status === 503) {
        yield { kind: 'disconnected', reason: 'the stream host is busy or has ended' }
      } else if (response.status !== 200 || response.body === null) {
        yield { kind: 'disconnected', reason: `the stream host answered HTTP ${response.status}` }
      } else {
        reader = response.body.getReader()
        const decoder = new TextDecoder('utf-8')
        const parser = createSseParser()
        let channelCount: number | null = null
        let batch: Observation[] = []
        let batchTime: PatientTime | null = null
        let batchStart = 0
        let pendingRead: Promise<ReadableStreamReadResult<Uint8Array>> | null = null

        const flushBatch = (): StreamFeedItem | null => {
          if (batch.length === 0 || batchTime === null) return null
          const item: StreamFeedItem = { kind: 'batch', timeNs: batchTime, observations: batch }
          batch = []
          batchTime = null
          batchStart = 0
          return item
        }

        const handleFrames = (frames: readonly RawSseFrame[]): readonly StreamFeedItem[] => {
          const out: StreamFeedItem[] = []
          for (const frame of frames) {
            const parsed = parseSseEvent(frame.event, frame.data, channelCount)
            if (!parsed.ok) {
              const flushed = flushBatch()
              if (flushed !== null) out.push(flushed)
              protocolError = true
              out.push({ kind: 'disconnected', reason: `malformed stream frame: ${parsed.reason}` })
              return out
            }
            const event = parsed.value
            if (event.kind === 'observation') {
              if (batch.length === 0) batchStart = Date.now()
              batch.push(event.observation)
              batchTime = event.timeNs
              if (batch.length >= MAX_BATCH_OBSERVATIONS) {
                const flushed = flushBatch()
                if (flushed !== null) out.push(flushed)
              }
              continue
            }
            const flushed = flushBatch()
            if (flushed !== null) out.push(flushed)
            if (event.kind === 'header') {
              channelCount = event.header.channels.length
              out.push(event)
            } else if (event.kind === 'heartbeat') {
              out.push(event)
            } else {
              finishedCleanly = true
              out.push(event)
              return out
            }
          }
          return out
        }

        while (!controller.signal.aborted && !finishedCleanly && !protocolError) {
          if (batch.length > 0 && Date.now() - batchStart >= batchMs) {
            const flushed = flushBatch()
            if (flushed !== null) yield flushed
            continue
          }

          if (pendingRead === null) pendingRead = reader.read()

          let readResult: ReadableStreamReadResult<Uint8Array> | 'flush'
          if (batch.length > 0) {
            const remaining = Math.max(0, batchMs - (Date.now() - batchStart))
            readResult = await Promise.race([
              pendingRead,
              new Promise<'flush'>((resolve) => {
                flushTimer = setTimeout(() => resolve('flush'), remaining)
              }),
            ])
            if (flushTimer !== null) {
              clearTimeout(flushTimer)
              flushTimer = null
            }
          } else {
            readResult = await pendingRead
          }

          if (readResult === 'flush') {
            const flushed = flushBatch()
            if (flushed !== null) yield flushed
            continue
          }

          pendingRead = null
          if (readResult.done) {
            const tail = decoder.decode()
            const frames = [...(tail.length > 0 ? parser.push(tail) : []), ...parser.finish()]
            for (const item of handleFrames(frames)) yield item
            const flushed = flushBatch()
            if (flushed !== null) yield flushed
            break
          }

          const text = decoder.decode(readResult.value, { stream: true })
          const frames = parser.push(text)
          for (const item of handleFrames(frames)) yield item
        }

        if (!finishedCleanly && !protocolError && !externalSignal?.aborted) {
          yield { kind: 'disconnected', reason: 'the live stream connection closed unexpectedly' }
        }
      }
    } catch (error) {
      if (!externalSignal?.aborted) {
        const detail = error instanceof Error ? error.message : 'connection error'
        yield { kind: 'disconnected', reason: `live stream interrupted: ${detail}` }
      }
    } finally {
      if (flushTimer !== null) clearTimeout(flushTimer)
      externalSignal?.removeEventListener('abort', onExternalAbort)
      controller.abort()
      if (reader !== null) await reader.cancel().catch(() => {})
    }

    if (finishedCleanly || protocolError || externalSignal?.aborted) return
    await delay(retryMs, externalSignal)
  }
}
