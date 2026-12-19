import type { Parsed } from './device.ts'
import { type Duration, isDuration, isPatientTime, type PatientTime } from './time.ts'

export type BeliefProvenance = 'untested' | 'approximate' | 'validated'
export type BeliefClaimMode = 'direction_only' | 'calibrated_synthetic' | 'clinical_magnitude'
export type BeliefSupportStatus = 'inside_support' | 'outside_support'
export type BeliefActionKind = 'passive_observation' | 'diagnostic_maneuver'
export type BeliefRefusalReasonCode =
  | 'artifact_mismatch'
  | 'corrupt_artifact'
  | 'outside_support'
  | 'schema_violation'
  | 'untrusted_checkpoint'

export type BeliefSupport = {
  readonly status: BeliefSupportStatus
  readonly distance: number
  readonly excursion_count: number
  readonly clamped: false
}

export type BeliefBinding = {
  readonly engine_commit: string
  readonly model_hash: string
  readonly packet_hashes_digest: string
  readonly artifact_digest: string
  readonly frozen_digest: string | null
  readonly snapshot_digest: string
  readonly as_of_ns: string
  readonly asOf: PatientTime
  readonly non_clinical_notice: string
}

export type BeliefBindingWire = Omit<BeliefBinding, 'asOf'>

export type BeliefCandidateAction = {
  readonly id: string
  readonly action_kind: BeliefActionKind
  readonly delay_ns: string
  readonly delay: Duration
  readonly cost: number
}

export type BeliefCandidateActionWire = Omit<BeliefCandidateAction, 'delay'>

export type BeliefGain = {
  readonly id: string
  readonly action_kind: BeliefActionKind
  readonly bits: number
  readonly se_bits: number
  readonly delay_ns: string
  readonly delay: Duration
  readonly utility: number
}

export type BeliefGainWire = Omit<BeliefGain, 'delay'>

export type BeliefHeadroomQuantile = {
  readonly target: string
  readonly q05: number
  readonly median: number
  readonly q95: number
  readonly two_step_cap_floor: number
}

export type BeliefAttributionEntry = {
  readonly channel: string
  readonly value: number
  readonly unit: string
}

export type BeliefAskMessage = {
  readonly __brand: 'BeliefMessage'
  readonly schema_version: 'ng.belief/1'
  readonly kind: 'ask'
  readonly ask_id: string
  readonly horizon_ns: string
  readonly horizon: Duration
  readonly requested_headroom: readonly string[]
  readonly candidate_actions: readonly BeliefCandidateAction[]
  readonly binding: BeliefBinding
  readonly payload_sha256: string
}

export type BeliefPosteriorMessage = {
  readonly __brand: 'BeliefMessage'
  readonly schema_version: 'ng.belief/1'
  readonly kind: 'belief'
  readonly ask_id: string
  readonly provenance: BeliefProvenance
  readonly claim_mode: BeliefClaimMode
  readonly support: BeliefSupport
  readonly headroom_quantiles: readonly BeliefHeadroomQuantile[]
  readonly gain_ranking: readonly BeliefGain[]
  readonly binding: BeliefBinding
  readonly payload_sha256: string
}

export type BeliefReadoutMessage = {
  readonly __brand: 'BeliefMessage'
  readonly schema_version: 'ng.belief/1'
  readonly kind: 'readout'
  readonly ask_id: string
  readonly provenance: BeliefProvenance
  readonly claim_mode: BeliefClaimMode
  readonly attributions: readonly BeliefAttributionEntry[]
  readonly support: BeliefSupport
  readonly binding: BeliefBinding
  readonly payload_sha256: string
}

export type BeliefRefusalMessage = {
  readonly __brand: 'BeliefMessage'
  readonly schema_version: 'ng.belief/1'
  readonly kind: 'refusal'
  readonly ask_id: string
  readonly reason_code: BeliefRefusalReasonCode
  readonly detail: string
  readonly binding: BeliefBinding
  readonly payload_sha256: string
}

export type BeliefWireMessage =
  | BeliefAskMessage
  | BeliefPosteriorMessage
  | BeliefReadoutMessage
  | BeliefRefusalMessage

export type BeliefDisplayMessage =
  | BeliefPosteriorMessage
  | BeliefReadoutMessage
  | BeliefRefusalMessage

export type UnsignedBeliefAsk = {
  readonly schema_version: 'ng.belief/1'
  readonly kind: 'ask'
  readonly ask_id: string
  readonly horizon_ns: string
  readonly requested_headroom: readonly string[]
  readonly candidate_actions: readonly BeliefCandidateActionWire[]
  readonly binding: BeliefBindingWire
}

export type UnsignedBeliefPosterior = {
  readonly schema_version: 'ng.belief/1'
  readonly kind: 'belief'
  readonly ask_id: string
  readonly provenance: BeliefProvenance
  readonly claim_mode: BeliefClaimMode
  readonly support: BeliefSupport
  readonly headroom_quantiles: readonly BeliefHeadroomQuantile[]
  readonly gain_ranking: readonly BeliefGainWire[]
  readonly binding: BeliefBindingWire
}

export type UnsignedBeliefReadout = {
  readonly schema_version: 'ng.belief/1'
  readonly kind: 'readout'
  readonly ask_id: string
  readonly provenance: BeliefProvenance
  readonly claim_mode: BeliefClaimMode
  readonly attributions: readonly BeliefAttributionEntry[]
  readonly support: BeliefSupport
  readonly binding: BeliefBindingWire
}

export type UnsignedBeliefRefusal = {
  readonly schema_version: 'ng.belief/1'
  readonly kind: 'refusal'
  readonly ask_id: string
  readonly reason_code: BeliefRefusalReasonCode
  readonly detail: string
  readonly binding: BeliefBindingWire
}

export type UnsignedBeliefWire =
  | UnsignedBeliefAsk
  | UnsignedBeliefPosterior
  | UnsignedBeliefReadout
  | UnsignedBeliefRefusal

export type BeliefSnapshot =
  | {
      readonly __brand: 'BeliefSnapshot'
      readonly kind: 'estimate'
      readonly askId: string
      readonly asOf: PatientTime
      readonly provenance: BeliefProvenance
      readonly claimMode: BeliefClaimMode
      readonly support: BeliefSupport
      readonly binding: BeliefBinding
      readonly belief: BeliefPosteriorMessage | null
      readonly readout: BeliefReadoutMessage | null
      readonly passiveObservations: readonly BeliefGain[]
      readonly diagnosticManeuvers: readonly BeliefGain[]
    }
  | {
      readonly __brand: 'BeliefSnapshot'
      readonly kind: 'refusal'
      readonly askId: string
      readonly asOf: PatientTime
      readonly binding: BeliefBinding
      readonly refusal: BeliefRefusalMessage
    }

const ID_RE = /^[A-Za-z0-9_.:/-]+$/
const NS_RE = /^(0|[1-9][0-9]*)$/
const SHA256_RE = /^[0-9a-f]{64}$/
const COMMIT_RE = /^[0-9a-f]{7,40}$/
const PROVENANCES: readonly BeliefProvenance[] = ['untested', 'approximate', 'validated']
const CLAIM_MODES: readonly BeliefClaimMode[] = ['direction_only', 'calibrated_synthetic', 'clinical_magnitude']
const SUPPORT_STATUSES: readonly BeliefSupportStatus[] = ['inside_support', 'outside_support']
const ACTION_KINDS: readonly BeliefActionKind[] = ['passive_observation', 'diagnostic_maneuver']
const REFUSAL_REASONS: readonly BeliefRefusalReasonCode[] = [
  'artifact_mismatch',
  'corrupt_artifact',
  'outside_support',
  'schema_violation',
  'untrusted_checkpoint',
]

const K = new Uint32Array([
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
])

const rotr = (x: number, n: number) => (x >>> n) | (x << (32 - n))

export function sha256Hex(text: string): string {
  const bytes = new TextEncoder().encode(text)
  const bitLen = bytes.length * 8
  const paddedLen = Math.ceil((bytes.length + 9) / 64) * 64
  const buf = new Uint8Array(paddedLen)
  buf.set(bytes)
  buf[bytes.length] = 0x80
  const view = new DataView(buf.buffer)
  view.setUint32(paddedLen - 8, Math.floor(bitLen / 0x1_0000_0000), false)
  view.setUint32(paddedLen - 4, bitLen >>> 0, false)

  let h0 = 0x6a09e667
  let h1 = 0xbb67ae85
  let h2 = 0x3c6ef372
  let h3 = 0xa54ff53a
  let h4 = 0x510e527f
  let h5 = 0x9b05688c
  let h6 = 0x1f83d9ab
  let h7 = 0x5be0cd19
  const w = new Uint32Array(64)

  for (let offset = 0; offset < paddedLen; offset += 64) {
    for (let i = 0; i < 16; i += 1) w[i] = view.getUint32(offset + i * 4, false)
    for (let i = 16; i < 64; i += 1) {
      const w15 = w[i - 15]!
      const w2 = w[i - 2]!
      const s0 = rotr(w15, 7) ^ rotr(w15, 18) ^ (w15 >>> 3)
      const s1 = rotr(w2, 17) ^ rotr(w2, 19) ^ (w2 >>> 10)
      w[i] = (w[i - 16]! + s0 + w[i - 7]! + s1) >>> 0
    }
    let a = h0
    let b = h1
    let c = h2
    let d = h3
    let e = h4
    let f = h5
    let g = h6
    let h = h7
    for (let i = 0; i < 64; i += 1) {
      const S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25)
      const ch = (e & f) ^ (~e & g)
      const temp1 = (h + S1 + ch + K[i]! + w[i]!) >>> 0
      const S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22)
      const maj = (a & b) ^ (a & c) ^ (b & c)
      const temp2 = (S0 + maj) >>> 0
      h = g
      g = f
      f = e
      e = (d + temp1) >>> 0
      d = c
      c = b
      b = a
      a = (temp1 + temp2) >>> 0
    }
    h0 = (h0 + a) >>> 0
    h1 = (h1 + b) >>> 0
    h2 = (h2 + c) >>> 0
    h3 = (h3 + d) >>> 0
    h4 = (h4 + e) >>> 0
    h5 = (h5 + f) >>> 0
    h6 = (h6 + g) >>> 0
    h7 = (h7 + h) >>> 0
  }

  return [h0, h1, h2, h3, h4, h5, h6, h7].map((word) => word.toString(16).padStart(8, '0')).join('')
}

class Malformed extends Error {}

function fail(reason: string): never {
  throw new Malformed(reason)
}

type JsonAst =
  | { readonly kind: 'null' }
  | { readonly kind: 'bool'; readonly value: boolean }
  | { readonly kind: 'string'; readonly value: string }
  | { readonly kind: 'int'; readonly value: number; readonly raw: string }
  | { readonly kind: 'float'; readonly value: number }
  | { readonly kind: 'array'; readonly items: readonly JsonAst[] }
  | { readonly kind: 'object'; readonly entries: ReadonlyMap<string, JsonAst> }

function parseJsonAst(source: string): JsonAst {
  let pos = 0
  const skipWs = () => {
    while (pos < source.length) {
      const ch = source.charCodeAt(pos)
      if (ch === 0x20 || ch === 0x09 || ch === 0x0a || ch === 0x0d) pos += 1
      else break
    }
  }

  const readString = (): string => {
    const start = pos
    pos += 1
    while (pos < source.length) {
      const ch = source.charCodeAt(pos)
      if (ch < 0x20) fail('unescaped control character in JSON string')
      if (ch === 0x22) {
        pos += 1
        return JSON.parse(source.slice(start, pos)) as string
      }
      if (ch === 0x5c) {
        pos += 1
        if (pos >= source.length) fail('unterminated escape in JSON string')
        const esc = source.charCodeAt(pos)
        if (esc === 0x75) {
          if (!/^[0-9a-fA-F]{4}/.test(source.slice(pos + 1, pos + 5))) fail('invalid unicode escape in JSON string')
          pos += 5
        } else if ('"\\/bfnrt'.includes(String.fromCharCode(esc))) {
          pos += 1
        } else {
          fail('invalid escape in JSON string')
        }
      } else {
        pos += 1
      }
    }
    return fail('unterminated JSON string')
  }

  const readNumber = (): JsonAst => {
    const rest = source.slice(pos)
    const match = /^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?/.exec(rest)
    if (match === null) return fail('invalid JSON number')
    const lexeme = match[0]
    pos += lexeme.length
    const num = Number(lexeme)
    if (!Number.isFinite(num)) fail('non-finite JSON number')
    if (!lexeme.includes('.') && !lexeme.includes('e') && !lexeme.includes('E') && lexeme !== '-0') {
      if (!Number.isSafeInteger(num)) fail(`integer ${lexeme} exceeds safe range`)
      return { kind: 'int', value: num, raw: lexeme }
    }
    return { kind: 'float', value: num }
  }

  const readValue = (): JsonAst => {
    skipWs()
    if (pos >= source.length) return fail('unexpected end of JSON')
    const ch = source[pos]!
    if (ch === '"') return { kind: 'string', value: readString() }
    if (ch === '{') {
      pos += 1
      skipWs()
      const entries = new Map<string, JsonAst>()
      if (source[pos] === '}') {
        pos += 1
        return { kind: 'object', entries }
      }
      while (pos < source.length) {
        skipWs()
        if (source[pos] !== '"') fail('expected object key string')
        const key = readString()
        skipWs()
        if (source[pos] !== ':') fail('expected colon after object key')
        pos += 1
        entries.set(key, readValue())
        skipWs()
        if (source[pos] === ',') {
          pos += 1
          continue
        }
        if (source[pos] === '}') {
          pos += 1
          return { kind: 'object', entries }
        }
        fail('expected comma or closing brace in object')
      }
      return fail('unterminated JSON object')
    }
    if (ch === '[') {
      pos += 1
      skipWs()
      const items: JsonAst[] = []
      if (source[pos] === ']') {
        pos += 1
        return { kind: 'array', items }
      }
      while (pos < source.length) {
        items.push(readValue())
        skipWs()
        if (source[pos] === ',') {
          pos += 1
          continue
        }
        if (source[pos] === ']') {
          pos += 1
          return { kind: 'array', items }
        }
        fail('expected comma or closing bracket in array')
      }
      return fail('unterminated JSON array')
    }
    if (source.startsWith('true', pos)) {
      pos += 4
      return { kind: 'bool', value: true }
    }
    if (source.startsWith('false', pos)) {
      pos += 5
      return { kind: 'bool', value: false }
    }
    if (source.startsWith('null', pos)) {
      pos += 4
      return { kind: 'null' }
    }
    if (ch === '-' || (ch >= '0' && ch <= '9')) return readNumber()
    return fail(`unexpected token in JSON at offset ${pos}`)
  }

  const root = readValue()
  skipWs()
  if (pos !== source.length) fail('trailing characters after JSON payload')
  return root
}

function escapeAsciiJsonString(text: string): string {
  const base = JSON.stringify(text)
  let out = ''
  for (let i = 0; i < base.length; i += 1) {
    const code = base.charCodeAt(i)
    out += code > 0x7f ? `\\u${code.toString(16).padStart(4, '0')}` : base[i]!
  }
  return out
}

function formatPythonFloat(value: number): string {
  if (!Number.isFinite(value)) fail('expected finite number')
  if (Object.is(value, -0)) return '-0.0'
  if (value === 0) return '0.0'
  const abs = Math.abs(value)
  if (abs >= 1e-4 && abs < 1e16) {
    const raw = String(value)
    if (!raw.includes('e') && !raw.includes('E')) {
      return raw.includes('.') ? raw : `${raw}.0`
    }
  }
  const expText = value.toExponential()
  const [mantissa, expPart] = expText.split('e')
  const sign = expPart!.startsWith('-') ? '-' : '+'
  const digits = expPart!.replace(/^[+-]/, '').padStart(2, '0')
  return `${mantissa}e${sign}${digits}`
}

function formatJsNumberForPythonJson(value: number): string {
  if (!Number.isFinite(value)) fail('expected finite number')
  if (Object.is(value, -0)) return '-0.0'
  if (Number.isSafeInteger(value)) return String(value)
  return formatPythonFloat(value)
}

function canonicalFromAst(node: JsonAst, stripRootKey?: string): string {
  switch (node.kind) {
    case 'null':
      return 'null'
    case 'bool':
      return node.value ? 'true' : 'false'
    case 'string':
      return escapeAsciiJsonString(node.value)
    case 'int':
      return node.raw
    case 'float':
      return formatPythonFloat(node.value)
    case 'array':
      return `[${node.items.map((item) => canonicalFromAst(item)).join(',')}]`
    case 'object': {
      const keys = [...node.entries.keys()].filter((k) => k !== stripRootKey).sort()
      return `{${keys.map((k) => `${escapeAsciiJsonString(k)}:${canonicalFromAst(node.entries.get(k)!)}`).join(',')}}`
    }
  }
}

const INTEGER_LEAF_KEYS: ReadonlySet<string> = new Set(['excursion_count'])

function canonicalFromJs(value: unknown, floatAllNumbers: boolean, leafKey?: string, stripRootKey?: string): string {
  if (value === null) return 'null'
  if (typeof value === 'boolean') return value ? 'true' : 'false'
  if (typeof value === 'string') return escapeAsciiJsonString(value)
  if (typeof value === 'number') {
    if (!Number.isFinite(value)) fail('non-finite number in JSON')
    if (floatAllNumbers && (leafKey === undefined || !INTEGER_LEAF_KEYS.has(leafKey))) {
      return formatPythonFloat(value)
    }
    return formatJsNumberForPythonJson(value)
  }
  if (Array.isArray(value)) {
    return `[${value.map((item) => canonicalFromJs(item, floatAllNumbers, leafKey)).join(',')}]`
  }
  if (typeof value === 'object') {
    const rec = value as Readonly<Record<string, unknown>>
    const keys = Object.keys(rec)
      .filter((k) => k !== stripRootKey && rec[k] !== undefined)
      .sort()
    return `{${keys.map((k) => `${escapeAsciiJsonString(k)}:${canonicalFromJs(rec[k], floatAllNumbers, k)}`).join(',')}}`
  }
  return fail(`unsupported JSON value type ${typeof value}`)
}

export function canonicalBeliefJson(value: unknown): string {
  return canonicalFromJs(value, false)
}

function astToJs(node: JsonAst): unknown {
  switch (node.kind) {
    case 'null':
      return null
    case 'bool':
    case 'string':
    case 'int':
    case 'float':
      return node.value
    case 'array':
      return node.items.map(astToJs)
    case 'object':
      return Object.fromEntries([...node.entries.entries()].map(([k, v]) => [k, astToJs(v)]))
  }
}

function assertNoFloatInIntegerFields(node: JsonAst, path: string): void {
  if (node.kind === 'array') {
    node.items.forEach((item, idx) => assertNoFloatInIntegerFields(item, `${path}[${idx}]`))
    return
  }
  if (node.kind === 'object') {
    for (const [key, child] of node.entries) {
      if (key === 'excursion_count' && path.endsWith('.support') && child.kind === 'float') {
        fail(`${path}.${key}: expected integer, got float`)
      }
      assertNoFloatInIntegerFields(child, `${path}.${key}`)
    }
  }
}

type JsonRecord = Readonly<Record<string, unknown>>

const isRecord = (v: unknown): v is JsonRecord => typeof v === 'object' && v !== null && !Array.isArray(v)
const codePointLen = (s: string): number => [...s].length

function exactObject(value: unknown, path: string, required: readonly string[], optional: readonly string[] = []): JsonRecord {
  if (!isRecord(value)) return fail(`${path}: expected object`)
  const allowed = new Set([...required, ...optional])
  for (const req of required) {
    if (!Object.hasOwn(value, req) || value[req] === undefined) fail(`${path}: missing required field ${req}`)
  }
  const extra = Object.keys(value).filter((k) => value[k] !== undefined && !allowed.has(k)).sort()
  if (extra.length > 0) fail(`${path}: forbidden extra properties ${extra.join(', ')}`)
  return value
}

function checkString(value: unknown, path: string, opts: { min?: number; max?: number; pattern?: RegExp } = {}): string {
  if (typeof value !== 'string') return fail(`${path}: expected string`)
  const len = codePointLen(value)
  if (opts.min !== undefined && len < opts.min) fail(`${path}: shorter than minLength ${opts.min}`)
  if (opts.max !== undefined && len > opts.max) fail(`${path}: longer than maxLength ${opts.max}`)
  if (opts.pattern !== undefined && !opts.pattern.test(value)) fail(`${path}: failed pattern ${opts.pattern}`)
  return value
}

const checkId = (value: unknown, path: string): string => checkString(value, path, { min: 1, max: 128, pattern: ID_RE })
const checkSha256 = (value: unknown, path: string): string => checkString(value, path, { pattern: SHA256_RE })

function checkPatientTimeNs(value: unknown, path: string): { readonly raw: string; readonly time: PatientTime } {
  const raw = checkString(value, path, { pattern: NS_RE })
  const big = BigInt(raw)
  if (big > BigInt(Number.MAX_SAFE_INTEGER)) return fail(`${path}: ${raw} exceeds safe PatientTime range`)
  const num = Number(big)
  if (!isPatientTime(num)) return fail(`${path}: ${raw} is not a valid PatientTime`)
  return { raw, time: num }
}

function checkDurationNs(value: unknown, path: string): { readonly raw: string; readonly duration: Duration } {
  const raw = checkString(value, path, { pattern: NS_RE })
  const big = BigInt(raw)
  if (big > BigInt(Number.MAX_SAFE_INTEGER)) return fail(`${path}: ${raw} exceeds safe Duration range`)
  const num = Number(big)
  if (!isDuration(num) || num < 0) return fail(`${path}: ${raw} is not a valid Duration`)
  return { raw, duration: num }
}

function checkEnum<T extends string>(value: unknown, allowed: readonly T[], path: string): T {
  if (typeof value !== 'string' || !allowed.includes(value as T)) {
    return fail(`${path}: expected one of ${allowed.join(', ')}`)
  }
  return value as T
}

function checkNumber(value: unknown, path: string, minimum?: number): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) return fail(`${path}: expected finite number`)
  if (minimum !== undefined && value < minimum) fail(`${path}: ${value} is below minimum ${minimum}`)
  return value
}

function checkInteger(value: unknown, path: string, minimum?: number): number {
  if (typeof value !== 'number' || !Number.isSafeInteger(value)) return fail(`${path}: expected integer`)
  if (minimum !== undefined && value < minimum) fail(`${path}: ${value} is below minimum ${minimum}`)
  return value
}

function checkArray<T>(value: unknown, path: string, mapItem: (item: unknown, idx: number) => T, minItems = 0): readonly T[] {
  if (!Array.isArray(value)) return fail(`${path}: expected array`)
  if (value.length < minItems) fail(`${path}: fewer than ${minItems} items`)
  return value.map((item, idx) => mapItem(item, idx))
}

function parseSupport(value: unknown, path: string): BeliefSupport {
  const obj = exactObject(value, path, ['status', 'distance', 'excursion_count', 'clamped'])
  if (obj['clamped'] !== false) fail(`${path}.clamped: support.clamped must be false (L11)`)
  return {
    status: checkEnum(obj['status'], SUPPORT_STATUSES, `${path}.status`),
    distance: checkNumber(obj['distance'], `${path}.distance`, 0),
    excursion_count: checkInteger(obj['excursion_count'], `${path}.excursion_count`, 0),
    clamped: false,
  }
}

function parseBinding(value: unknown, path: string): BeliefBinding {
  const obj = exactObject(value, path, [
    'engine_commit',
    'model_hash',
    'packet_hashes_digest',
    'artifact_digest',
    'frozen_digest',
    'snapshot_digest',
    'as_of_ns',
    'non_clinical_notice',
  ])
  const frozenRaw = obj['frozen_digest']
  const frozen = frozenRaw === null ? null : checkSha256(frozenRaw, `${path}.frozen_digest`)
  const asOf = checkPatientTimeNs(obj['as_of_ns'], `${path}.as_of_ns`)
  return {
    engine_commit: checkString(obj['engine_commit'], `${path}.engine_commit`, { pattern: COMMIT_RE }),
    model_hash: checkSha256(obj['model_hash'], `${path}.model_hash`),
    packet_hashes_digest: checkSha256(obj['packet_hashes_digest'], `${path}.packet_hashes_digest`),
    artifact_digest: checkSha256(obj['artifact_digest'], `${path}.artifact_digest`),
    frozen_digest: frozen,
    snapshot_digest: checkSha256(obj['snapshot_digest'], `${path}.snapshot_digest`),
    as_of_ns: asOf.raw,
    asOf: asOf.time,
    non_clinical_notice: checkString(obj['non_clinical_notice'], `${path}.non_clinical_notice`, { min: 8, max: 240 }),
  }
}

function parseCandidateAction(value: unknown, path: string): BeliefCandidateAction {
  const obj = exactObject(value, path, ['id', 'action_kind', 'delay_ns', 'cost'])
  const delay = checkDurationNs(obj['delay_ns'], `${path}.delay_ns`)
  return {
    id: checkId(obj['id'], `${path}.id`),
    action_kind: checkEnum(obj['action_kind'], ACTION_KINDS, `${path}.action_kind`),
    delay_ns: delay.raw,
    delay: delay.duration,
    cost: checkNumber(obj['cost'], `${path}.cost`, 0),
  }
}

function parseGain(value: unknown, path: string): BeliefGain {
  const obj = exactObject(value, path, ['id', 'action_kind', 'bits', 'se_bits', 'delay_ns', 'utility'])
  const delay = checkDurationNs(obj['delay_ns'], `${path}.delay_ns`)
  return {
    id: checkId(obj['id'], `${path}.id`),
    action_kind: checkEnum(obj['action_kind'], ACTION_KINDS, `${path}.action_kind`),
    bits: checkNumber(obj['bits'], `${path}.bits`, 0),
    se_bits: checkNumber(obj['se_bits'], `${path}.se_bits`, 0),
    delay_ns: delay.raw,
    delay: delay.duration,
    utility: checkNumber(obj['utility'], `${path}.utility`),
  }
}

function parseHeadroomQuantile(value: unknown, path: string): BeliefHeadroomQuantile {
  const obj = exactObject(value, path, ['target', 'q05', 'median', 'q95', 'two_step_cap_floor'])
  return {
    target: checkId(obj['target'], `${path}.target`),
    q05: checkNumber(obj['q05'], `${path}.q05`),
    median: checkNumber(obj['median'], `${path}.median`),
    q95: checkNumber(obj['q95'], `${path}.q95`),
    two_step_cap_floor: checkNumber(obj['two_step_cap_floor'], `${path}.two_step_cap_floor`, 0),
  }
}

function parseAttributionEntry(value: unknown, path: string): BeliefAttributionEntry {
  const obj = exactObject(value, path, ['channel', 'value', 'unit'])
  return {
    channel: checkId(obj['channel'], `${path}.channel`),
    value: checkNumber(obj['value'], `${path}.value`),
    unit: checkString(obj['unit'], `${path}.unit`, { min: 1, max: 32 }),
  }
}

function validateWireRecord(rawValue: unknown, expectedDigests: readonly string[]): BeliefWireMessage {
  if (!isRecord(rawValue)) return fail('$: expected JSON object')
  if (rawValue['schema_version'] !== 'ng.belief/1') fail('$.schema_version: expected const "ng.belief/1"')
  const kind = rawValue['kind']
  let parsed: BeliefWireMessage

  if (kind === 'ask') {
    const obj = exactObject(rawValue, '$', [
      'schema_version',
      'kind',
      'ask_id',
      'horizon_ns',
      'requested_headroom',
      'candidate_actions',
      'binding',
      'payload_sha256',
    ])
    const horizon = checkDurationNs(obj['horizon_ns'], '$.horizon_ns')
    parsed = {
      __brand: 'BeliefMessage',
      schema_version: 'ng.belief/1',
      kind: 'ask',
      ask_id: checkId(obj['ask_id'], '$.ask_id'),
      horizon_ns: horizon.raw,
      horizon: horizon.duration,
      requested_headroom: checkArray(obj['requested_headroom'], '$.requested_headroom', (item, i) => checkId(item, `$.requested_headroom[${i}]`), 1),
      candidate_actions: checkArray(obj['candidate_actions'], '$.candidate_actions', (item, i) => parseCandidateAction(item, `$.candidate_actions[${i}]`)),
      binding: parseBinding(obj['binding'], '$.binding'),
      payload_sha256: checkSha256(obj['payload_sha256'], '$.payload_sha256'),
    }
  } else if (kind === 'belief') {
    const obj = exactObject(rawValue, '$', [
      'schema_version',
      'kind',
      'ask_id',
      'provenance',
      'claim_mode',
      'support',
      'headroom_quantiles',
      'gain_ranking',
      'binding',
      'payload_sha256',
    ])
    parsed = {
      __brand: 'BeliefMessage',
      schema_version: 'ng.belief/1',
      kind: 'belief',
      ask_id: checkId(obj['ask_id'], '$.ask_id'),
      provenance: checkEnum(obj['provenance'], PROVENANCES, '$.provenance'),
      claim_mode: checkEnum(obj['claim_mode'], CLAIM_MODES, '$.claim_mode'),
      support: parseSupport(obj['support'], '$.support'),
      headroom_quantiles: checkArray(obj['headroom_quantiles'], '$.headroom_quantiles', (item, i) => parseHeadroomQuantile(item, `$.headroom_quantiles[${i}]`), 1),
      gain_ranking: checkArray(obj['gain_ranking'], '$.gain_ranking', (item, i) => parseGain(item, `$.gain_ranking[${i}]`)),
      binding: parseBinding(obj['binding'], '$.binding'),
      payload_sha256: checkSha256(obj['payload_sha256'], '$.payload_sha256'),
    }
  } else if (kind === 'readout') {
    const obj = exactObject(rawValue, '$', [
      'schema_version',
      'kind',
      'ask_id',
      'provenance',
      'claim_mode',
      'attributions',
      'support',
      'binding',
      'payload_sha256',
    ])
    parsed = {
      __brand: 'BeliefMessage',
      schema_version: 'ng.belief/1',
      kind: 'readout',
      ask_id: checkId(obj['ask_id'], '$.ask_id'),
      provenance: checkEnum(obj['provenance'], PROVENANCES, '$.provenance'),
      claim_mode: checkEnum(obj['claim_mode'], CLAIM_MODES, '$.claim_mode'),
      attributions: checkArray(obj['attributions'], '$.attributions', (item, i) => parseAttributionEntry(item, `$.attributions[${i}]`)),
      support: parseSupport(obj['support'], '$.support'),
      binding: parseBinding(obj['binding'], '$.binding'),
      payload_sha256: checkSha256(obj['payload_sha256'], '$.payload_sha256'),
    }
  } else if (kind === 'refusal') {
    const obj = exactObject(rawValue, '$', [
      'schema_version',
      'kind',
      'ask_id',
      'reason_code',
      'detail',
      'binding',
      'payload_sha256',
    ])
    parsed = {
      __brand: 'BeliefMessage',
      schema_version: 'ng.belief/1',
      kind: 'refusal',
      ask_id: checkId(obj['ask_id'], '$.ask_id'),
      reason_code: checkEnum(obj['reason_code'], REFUSAL_REASONS, '$.reason_code'),
      detail: checkString(obj['detail'], '$.detail', { min: 1, max: 512 }),
      binding: parseBinding(obj['binding'], '$.binding'),
      payload_sha256: checkSha256(obj['payload_sha256'], '$.payload_sha256'),
    }
  } else {
    return fail(`$.kind: expected ask, belief, readout, or refusal, got ${String(kind)}`)
  }

  if (!expectedDigests.includes(parsed.payload_sha256)) {
    fail('payload_sha256 disagrees with canonical JSON payload')
  }
  return parsed
}

function parseFromAstNode(node: JsonAst): BeliefWireMessage {
  if (node.kind !== 'object') return fail('$: expected JSON object')
  assertNoFloatInIntegerFields(node, '$')
  const digest = sha256Hex(canonicalFromAst(node, 'payload_sha256'))
  return validateWireRecord(astToJs(node), [digest])
}

function parseFromObject(value: unknown): BeliefWireMessage {
  if (!isRecord(value)) return fail('$: expected JSON object')
  const clean: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(value)) {
    if (k !== '__brand') clean[k] = v
  }
  const jsDigest = sha256Hex(canonicalFromJs(clean, false, undefined, 'payload_sha256'))
  const pyFloatDigest = sha256Hex(canonicalFromJs(clean, true, undefined, 'payload_sha256'))
  return validateWireRecord(clean, jsDigest === pyFloatDigest ? [jsDigest] : [jsDigest, pyFloatDigest])
}

function parsing<T>(fn: () => T): Parsed<T> {
  try {
    return { ok: true, value: fn() }
  } catch (error) {
    if (error instanceof Malformed) return { ok: false, reason: error.message }
    throw error
  }
}

export function signBeliefMessage<T extends UnsignedBeliefWire>(unsigned: T): T & { readonly payload_sha256: string } {
  const copy: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(unsigned as Record<string, unknown>)) {
    if (k !== 'payload_sha256' && k !== '__brand') copy[k] = v
  }
  const payload_sha256 = sha256Hex(canonicalFromJs(copy, false, undefined, 'payload_sha256'))
  const signed = { ...unsigned, payload_sha256 }
  const verified = parseBeliefWireMessage(signed)
  if (!verified.ok) throw new Error(`cannot sign invalid ng.belief/1 message: ${verified.reason}`)
  return signed
}

export function parseBeliefWireMessage(input: unknown): Parsed<BeliefWireMessage> {
  return parsing(() => (typeof input === 'string' ? parseFromAstNode(parseJsonAst(input.trim())) : parseFromObject(input)))
}

function sameBinding(a: BeliefBinding, b: BeliefBinding): boolean {
  return (
    a.engine_commit === b.engine_commit &&
    a.model_hash === b.model_hash &&
    a.packet_hashes_digest === b.packet_hashes_digest &&
    a.artifact_digest === b.artifact_digest &&
    a.frozen_digest === b.frozen_digest &&
    a.snapshot_digest === b.snapshot_digest &&
    a.as_of_ns === b.as_of_ns &&
    a.non_clinical_notice === b.non_clinical_notice
  )
}

function sameSupport(a: BeliefSupport, b: BeliefSupport): boolean {
  return a.status === b.status && a.distance === b.distance && a.excursion_count === b.excursion_count && a.clamped === b.clamped
}

function rankGains(gains: readonly BeliefGain[], kind: BeliefActionKind): readonly BeliefGain[] {
  return gains
    .map((gain, idx) => ({ gain, idx }))
    .filter(({ gain }) => gain.action_kind === kind)
    .sort((a, b) => b.gain.utility - a.gain.utility || b.gain.bits - a.gain.bits || a.idx - b.idx)
    .map(({ gain }) => gain)
}

function assembleSnapshots(messages: readonly BeliefWireMessage[]): readonly BeliefSnapshot[] {
  if (messages.length === 0) fail('no ng.belief/1 message provided')
  type Draft =
    | { kind: 'refusal'; refusal: BeliefRefusalMessage }
    | { kind: 'estimate'; belief: BeliefPosteriorMessage | null; readout: BeliefReadoutMessage | null }

  const byAsk = new Map<string, Draft>()
  for (const msg of messages) {
    if (msg.kind === 'ask') {
      return fail(`ask (${msg.ask_id}) is a request message; the belief panel only consumes belief, readout, or refusal messages`)
    }
    const existing = byAsk.get(msg.ask_id)
    if (msg.kind === 'refusal') {
      if (existing !== undefined) return fail(`conflicting ng.belief/1 messages share ask_id ${msg.ask_id}`)
      byAsk.set(msg.ask_id, { kind: 'refusal', refusal: msg })
      continue
    }
    if (existing === undefined) {
      byAsk.set(msg.ask_id, {
        kind: 'estimate',
        belief: msg.kind === 'belief' ? msg : null,
        readout: msg.kind === 'readout' ? msg : null,
      })
      continue
    }
    if (existing.kind === 'refusal') return fail(`refusal and ${msg.kind} cannot share ask_id ${msg.ask_id}`)
    if (msg.kind === 'belief') {
      if (existing.belief !== null) return fail(`duplicate belief message for ask_id ${msg.ask_id}`)
      const peer = existing.readout!
      if (!sameBinding(peer.binding, msg.binding)) return fail(`belief and readout for ${msg.ask_id} disagree on binding`)
      if (peer.provenance !== msg.provenance || peer.claim_mode !== msg.claim_mode || !sameSupport(peer.support, msg.support)) {
        return fail(`belief and readout for ${msg.ask_id} disagree on provenance, claim_mode, or support`)
      }
      byAsk.set(msg.ask_id, { kind: 'estimate', belief: msg, readout: peer })
    } else {
      if (existing.readout !== null) return fail(`duplicate readout message for ask_id ${msg.ask_id}`)
      const peer = existing.belief!
      if (!sameBinding(peer.binding, msg.binding)) return fail(`belief and readout for ${msg.ask_id} disagree on binding`)
      if (peer.provenance !== msg.provenance || peer.claim_mode !== msg.claim_mode || !sameSupport(peer.support, msg.support)) {
        return fail(`belief and readout for ${msg.ask_id} disagree on provenance, claim_mode, or support`)
      }
      byAsk.set(msg.ask_id, { kind: 'estimate', belief: peer, readout: msg })
    }
  }

  const snapshots: BeliefSnapshot[] = []
  for (const [askId, draft] of byAsk) {
    if (draft.kind === 'refusal') {
      snapshots.push({
        __brand: 'BeliefSnapshot',
        kind: 'refusal',
        askId,
        asOf: draft.refusal.binding.asOf,
        binding: draft.refusal.binding,
        refusal: draft.refusal,
      })
    } else {
      const primary = draft.belief ?? draft.readout!
      const ranking = draft.belief?.gain_ranking ?? []
      snapshots.push({
        __brand: 'BeliefSnapshot',
        kind: 'estimate',
        askId,
        asOf: primary.binding.asOf,
        provenance: primary.provenance,
        claimMode: primary.claim_mode,
        support: primary.support,
        binding: primary.binding,
        belief: draft.belief,
        readout: draft.readout,
        passiveObservations: rankGains(ranking, 'passive_observation'),
        diagnosticManeuvers: rankGains(ranking, 'diagnostic_maneuver'),
      })
    }
  }

  return snapshots.sort((a, b) => a.asOf - b.asOf || (a.askId < b.askId ? -1 : a.askId > b.askId ? 1 : 0))
}

function extractMessagesFromAst(root: JsonAst): readonly BeliefWireMessage[] {
  if (root.kind === 'array') return root.items.map(parseFromAstNode)
  if (root.kind === 'object' && !root.entries.has('schema_version')) {
    const keys = [...root.entries.keys()]
    if (keys.length > 0 && keys.every((k) => k === 'belief' || k === 'readout' || k === 'refusal')) {
      const out: BeliefWireMessage[] = []
      for (const k of ['belief', 'readout', 'refusal'] as const) {
        const child = root.entries.get(k)
        if (child !== undefined && child.kind !== 'null') out.push(parseFromAstNode(child))
      }
      return out
    }
  }
  return [parseFromAstNode(root)]
}

function extractMessagesFromValue(input: unknown): readonly BeliefWireMessage[] {
  if (typeof input === 'string') {
    const trimmed = input.trim()
    if (trimmed === '') return fail('ng.belief/1 input is blank')
    try {
      return extractMessagesFromAst(parseJsonAst(trimmed))
    } catch (firstError) {
      const lines = trimmed.split(/\r?\n/).map((line) => line.trim()).filter((line) => line !== '')
      if (lines.length > 1 && lines.every((line) => line.startsWith('{'))) {
        return lines.map((line) => parseFromAstNode(parseJsonAst(line)))
      }
      throw firstError
    }
  }
  if (Array.isArray(input)) return input.map(parseFromObject)
  if (isRecord(input) && !Object.hasOwn(input, 'schema_version')) {
    const keys = Object.keys(input).filter((k) => input[k] !== undefined)
    if (keys.length > 0 && keys.every((k) => k === 'belief' || k === 'readout' || k === 'refusal')) {
      const out: BeliefWireMessage[] = []
      for (const k of ['belief', 'readout', 'refusal'] as const) {
        if (input[k] !== undefined && input[k] !== null) out.push(parseFromObject(input[k]))
      }
      return out
    }
  }
  return [parseFromObject(input)]
}

export function parseBeliefSnapshots(input: unknown): Parsed<readonly BeliefSnapshot[]> {
  return parsing(() => assembleSnapshots(extractMessagesFromValue(input)))
}

export function isBeliefSnapshot(value: unknown): value is BeliefSnapshot {
  return (
    isRecord(value) &&
    value['__brand'] === 'BeliefSnapshot' &&
    (value['kind'] === 'estimate' || value['kind'] === 'refusal') &&
    typeof value['askId'] === 'string' &&
    isPatientTime(value['asOf'])
  )
}

export function causalBeliefSnapshots(snapshots: readonly BeliefSnapshot[], asOf: PatientTime): readonly BeliefSnapshot[] {
  return snapshots.filter((snapshot) => snapshot.asOf <= asOf)
}

export function activeBeliefSnapshot(snapshots: readonly BeliefSnapshot[], asOf: PatientTime): BeliefSnapshot | null {
  let active: BeliefSnapshot | null = null
  for (const snapshot of snapshots) {
    if (snapshot.asOf <= asOf && (active === null || snapshot.asOf >= active.asOf)) {
      active = snapshot
    }
  }
  return active
}
