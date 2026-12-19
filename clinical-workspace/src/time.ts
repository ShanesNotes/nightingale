export type PatientTime = number & { readonly __brand: 'PatientTime' }
export type Duration = number & { readonly __brand: 'Duration' }
export type WallTime = number & { readonly __brand: 'WallTime' }

export type PatientClock = {
  readonly start: PatientTime
  readonly end: PatientTime
  readonly anchor: WallTime
}

const NANOSECONDS_PER_SECOND = 1_000_000_000
const MILLISECONDS_PER_SECOND = 1_000
const CLOCK = /^([01]\d|2[0-3]):([0-5]\d):([0-5]\d)$/
const AS_OF_CLOCK = /^(\d{2,}):([0-5]\d):([0-5]\d)(?:\.(\d{1,9}))?$/

export const isPatientTime = (value: unknown): value is PatientTime =>
  typeof value === 'number' && Number.isSafeInteger(value) && value >= 0
export const isDuration = (value: unknown): value is Duration => typeof value === 'number' && Number.isSafeInteger(value)
export const isWallTime = (value: unknown): value is WallTime => typeof value === 'number' && Number.isSafeInteger(value)

function patientTime(nanoseconds: number): PatientTime {
  if (!isPatientTime(nanoseconds)) throw new RangeError(`${nanoseconds} ns is not a patient time`)
  return nanoseconds
}

function duration(nanoseconds: number): Duration {
  if (!isDuration(nanoseconds)) throw new RangeError(`${nanoseconds} ns is not a duration`)
  return nanoseconds
}

export function wallTime(milliseconds: number): WallTime {
  if (!isWallTime(milliseconds)) throw new RangeError(`${milliseconds} ms is not a wall-clock instant`)
  return milliseconds
}

export const seconds = (count: number): Duration => duration(count * NANOSECONDS_PER_SECOND)

export const ZERO = seconds(0)
export const SECOND = seconds(1)
export const MINUTE = seconds(60)

export const add = (time: PatientTime, by: Duration): PatientTime => patientTime(time + by)
export const since = (later: PatientTime, earlier: PatientTime): Duration => duration(later - earlier)
export const floorTo = (time: PatientTime, unit: Duration): PatientTime => patientTime(Math.floor(time / unit) * unit)
export const ceilTo = (time: PatientTime, unit: Duration): PatientTime => patientTime(Math.ceil(time / unit) * unit)
export const earlier = (a: PatientTime, b: PatientTime): PatientTime => (a <= b ? a : b)
export const later = (a: PatientTime, b: PatientTime): PatientTime => (a >= b ? a : b)
export const clampTime = (time: PatientTime, min: PatientTime, max: PatientTime): PatientTime =>
  earlier(max, later(min, time))

const twoDigits = (n: number) => String(n).padStart(2, '0')

export function parseClock(text: string): PatientTime | undefined {
  const match = CLOCK.exec(text)
  if (match === null) return undefined
  const [hours, minutes, seconds] = match.slice(1).map(Number)
  return patientTime(((hours! * 60 + minutes!) * 60 + seconds!) * NANOSECONDS_PER_SECOND)
}

export function parseAsOfClock(text: string): PatientTime | undefined {
  const trimmed = text.trim()
  if (/^(0|[1-9]\d*)$/.test(trimmed)) {
    const big = BigInt(trimmed)
    if (big > BigInt(Number.MAX_SAFE_INTEGER)) return undefined
    const ns = Number(big)
    return isPatientTime(ns) ? ns : undefined
  }
  const match = AS_OF_CLOCK.exec(trimmed)
  if (match === null) return undefined
  const hours = BigInt(match[1]!)
  const minutes = BigInt(match[2]!)
  const secs = BigInt(match[3]!)
  const frac = BigInt((match[4] ?? '').padEnd(9, '0'))
  const total = ((hours * 60n + minutes) * 60n + secs) * 1_000_000_000n + frac
  if (total > BigInt(Number.MAX_SAFE_INTEGER)) return undefined
  const ns = Number(total)
  return isPatientTime(ns) ? ns : undefined
}

export function formatClock(time: PatientTime): string {
  const seconds = Math.floor(time / NANOSECONDS_PER_SECOND)
  return `${twoDigits(Math.floor(seconds / 3600))}:${twoDigits(Math.floor(seconds / 60) % 60)}:${twoDigits(seconds % 60)}`
}

export function formatExactClock(time: PatientTime): string {
  const rem = time % NANOSECONDS_PER_SECOND
  return rem === 0 ? formatClock(time) : `${formatClock(time)}.${String(rem).padStart(9, '0')}`
}

export function formatDuration(span: Duration): string {
  const total = Math.round(span / NANOSECONDS_PER_SECOND)
  const hours = Math.floor(total / 3600)
  const minutes = Math.floor(total / 60) % 60
  const parts = [hours > 0 ? `${hours} h` : '', hours > 0 || minutes > 0 ? `${minutes} min` : '', `${total % 60} s`]
  return parts.filter((part) => part !== '').join(' ')
}

export function patientTimeAt(clock: PatientClock, wall: WallTime): PatientTime {
  const elapsed = Math.max(0, Math.floor((wall - clock.anchor) / MILLISECONDS_PER_SECOND))
  return earlier(clock.end, add(clock.start, duration(elapsed * NANOSECONDS_PER_SECOND)))
}

export function patientTimeExact(clock: PatientClock, wall: WallTime): PatientTime {
  const elapsedMs = Math.max(0, wall - clock.anchor)
  const maxSpan = since(clock.end, clock.start)
  const maxMs = Math.ceil(maxSpan / 1_000_000)
  if (elapsedMs >= maxMs) return clock.end
  return earlier(clock.end, add(clock.start, duration(elapsedMs * 1_000_000)))
}

export function msUntilNextSecond(clock: PatientClock, wall: WallTime): number {
  const into = (((wall - clock.anchor) % MILLISECONDS_PER_SECOND) + MILLISECONDS_PER_SECOND) % MILLISECONDS_PER_SECOND
  return MILLISECONDS_PER_SECOND - into
}
