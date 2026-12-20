import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import {
  activeBeliefSnapshot,
  causalBeliefSnapshots,
  parseBeliefSnapshots,
  parseBeliefWireMessage,
  sha256Hex,
  signBeliefMessage,
  type UnsignedBeliefAsk,
  type UnsignedBeliefPosterior,
  type UnsignedBeliefReadout,
  type UnsignedBeliefRefusal,
} from '../src/belief.ts'
import { parseAsOfClock } from '../src/time.ts'

const GP_DIR = fileURLToPath(new URL('../../tools/generative-physiology', import.meta.url))

const hex = (label: string) => createHash('sha256').update(label).digest('hex')

const at = (clock: string) => {
  const t = parseAsOfClock(clock)
  assert.ok(t !== undefined, clock)
  return t
}

const sampleBinding = (asOfNs = String(at('06:55:10')), notice = 'Synthetic research simulation only; not clinical care.') => ({
  engine_commit: '2204ed18ab90cd12ef34567890abcdef12345678',
  model_hash: hex('synthetic-model'),
  packet_hashes_digest: hex('synthetic-packets'),
  artifact_digest: hex('synthetic-artifact'),
  frozen_digest: null as string | null,
  snapshot_digest: hex(`snapshot-${asOfNs}`),
  as_of_ns: asOfNs,
  non_clinical_notice: notice,
})

test('sha256Hex matches Node crypto SHA-256 across empty, multi-block, and UTF-8 inputs', () => {
  for (const input of ['', 'abc', 'a'.repeat(55), 'a'.repeat(56), 'a'.repeat(64), 'a'.repeat(200), 'Temp 37.1 °C 🩺']) {
    assert.equal(sha256Hex(input), createHash('sha256').update(input, 'utf8').digest('hex'))
  }
})

test('ng.belief/1 validator round-trips signed ask, belief, readout, and refusal messages bit-compatibly with tools/generative-physiology/belief.py', () => {
  const pyOut = spawnSync(
    'python3',
    [
      '-c',
      `
import hashlib, json, sys
sys.path.insert(0, ${JSON.stringify(GP_DIR)})
import belief

def h(s): return hashlib.sha256(s.encode()).hexdigest()

binding = {
    "engine_commit": "bd5f6a3bbeffcbe90430ab8e2c7ba1403b1189b2",
    "model_hash": h("m"),
    "packet_hashes_digest": h("p"),
    "artifact_digest": h("a"),
    "frozen_digest": h("f"),
    "snapshot_digest": h("s"),
    "as_of_ns": "24910000000000",
    "non_clinical_notice": "Synthetic fixture notice (°C / 🩺); not clinical care.",
}
support = {"status": "inside_support", "distance": 0.0, "excursion_count": 0, "clamped": False}
msgs = [
    belief.sign_message({
        "schema_version": "ng.belief/1",
        "kind": "ask",
        "ask_id": "gp19-case01-ask",
        "horizon_ns": "300000000000",
        "requested_headroom": ["rate_rise", "pressure_fall"],
        "candidate_actions": [
            {"id": "passive_observation", "action_kind": "passive_observation", "delay_ns": "0", "cost": 0.0},
            {"id": "stand", "action_kind": "diagnostic_maneuver", "delay_ns": "5000000000", "cost": 0.004},
        ],
        "binding": binding,
    }),
    belief.sign_message({
        "schema_version": "ng.belief/1",
        "kind": "belief",
        "ask_id": "gp19-case01-ask",
        "provenance": "approximate",
        "claim_mode": "direction_only",
        "support": support,
        "headroom_quantiles": [
            {"target": "rate_rise", "q05": -1.0, "median": 0.0, "q95": 2.5, "two_step_cap_floor": 1e-5},
            {"target": "pressure_fall", "q05": -9.5, "median": -6.2, "q95": -3.1, "two_step_cap_floor": 0.3724},
        ],
        "gain_ranking": [
            {"id": "passive_observation", "action_kind": "passive_observation", "bits": 0.15, "se_bits": 0.0, "delay_ns": "0", "utility": 0.15},
            {"id": "stand", "action_kind": "diagnostic_maneuver", "bits": 1.0, "se_bits": 0.04, "delay_ns": "5000000000", "utility": 0.85},
        ],
        "binding": binding,
    }),
    belief.sign_message({
        "schema_version": "ng.belief/1",
        "kind": "readout",
        "ask_id": "gp19-case01-ask",
        "provenance": "approximate",
        "claim_mode": "direction_only",
        "attributions": [
            {"channel": "leg_interstitium_water", "value": 3.0, "unit": "mL"},
            {"channel": "sympathetic_traffic", "value": 0.41, "unit": "au"},
        ],
        "support": support,
        "binding": binding,
    }),
    belief.sign_message({
        "schema_version": "ng.belief/1",
        "kind": "refusal",
        "ask_id": "gp19-refusal-ask",
        "reason_code": "untrusted_checkpoint",
        "detail": "Checkpoint SHA-256 did not match archive digest.",
        "binding": binding,
    }),
]
for m in msgs:
    belief.validate_message(m)
print("\\n".join(json.dumps(m) for m in msgs))
`,
    ],
    { encoding: 'utf8' },
  )
  assert.equal(pyOut.status, 0, pyOut.stderr)
  const lines = pyOut.stdout.trim().split('\n')
  assert.equal(lines.length, 4)

  for (const rawLine of lines) {
    const wireFromText = parseBeliefWireMessage(rawLine)
    assert.ok(wireFromText.ok, wireFromText.ok ? '' : wireFromText.reason)
    const wireFromParsedObj = parseBeliefWireMessage(JSON.parse(rawLine))
    assert.ok(wireFromParsedObj.ok, wireFromParsedObj.ok ? '' : wireFromParsedObj.reason)
  }

  const combined = parseBeliefSnapshots(`[${lines[1]!}, ${lines[2]!}]`)
  assert.ok(combined.ok, combined.ok ? '' : combined.reason)
  assert.equal(combined.value.length, 1)
  const snap = combined.value[0]!
  assert.equal(snap.kind, 'estimate')
  assert.equal(snap.provenance, 'approximate')
  assert.equal(snap.passiveObservations.map((g) => g.id).join(','), 'passive_observation')
  assert.equal(snap.diagnosticManeuvers.map((g) => g.id).join(','), 'stand')
  assert.equal(snap.readout?.attributions.length, 2)

  const tsBinding = sampleBinding('24920000000000', 'Synthetic TS notice (°C / 🩺); never clinical guidance.')
  const tsAsk: UnsignedBeliefAsk = {
    schema_version: 'ng.belief/1',
    kind: 'ask',
    ask_id: 'ts-ask-1',
    horizon_ns: '300000000000',
    requested_headroom: ['delta_map_stand'],
    candidate_actions: [{ id: 'obs_hr', action_kind: 'passive_observation', delay_ns: '1000000000', cost: 0 }],
    binding: tsBinding,
  }
  const tsBelief: UnsignedBeliefPosterior = {
    schema_version: 'ng.belief/1',
    kind: 'belief',
    ask_id: 'ts-ask-1',
    provenance: 'validated',
    claim_mode: 'calibrated_synthetic',
    support: { status: 'outside_support', distance: 1.25, excursion_count: 2, clamped: false },
    headroom_quantiles: [{ target: 'delta_map_stand', q05: -8.4, median: -5.1, q95: -2.0, two_step_cap_floor: 0.5 }],
    gain_ranking: [
      { id: 'obs_hr', action_kind: 'passive_observation', bits: 0.2, se_bits: 0.01, delay_ns: '1000000000', utility: 0.2 },
      { id: 'tilt', action_kind: 'diagnostic_maneuver', bits: 0.9, se_bits: 0.03, delay_ns: '5000000000', utility: 0.75 },
    ],
    binding: tsBinding,
  }
  const tsReadout: UnsignedBeliefReadout = {
    schema_version: 'ng.belief/1',
    kind: 'readout',
    ask_id: 'ts-ask-1',
    provenance: 'validated',
    claim_mode: 'calibrated_synthetic',
    attributions: [{ channel: 'central_veins_water', value: -12.5, unit: 'mL' }],
    support: { status: 'outside_support', distance: 1.25, excursion_count: 2, clamped: false },
    binding: tsBinding,
  }
  const tsRefusal: UnsignedBeliefRefusal = {
    schema_version: 'ng.belief/1',
    kind: 'refusal',
    ask_id: 'ts-ask-refused',
    reason_code: 'artifact_mismatch',
    detail: 'Artifact model_hash disagreed with active compiled body.',
    binding: tsBinding,
  }

  const tsSigned = [
    signBeliefMessage(tsAsk),
    signBeliefMessage(tsBelief),
    signBeliefMessage(tsReadout),
    signBeliefMessage(tsRefusal),
  ]
  const pyCheck = spawnSync(
    'python3',
    [
      '-c',
      `
import json, sys
sys.path.insert(0, ${JSON.stringify(GP_DIR)})
import belief
for raw in json.loads(sys.argv[1]):
    belief.validate_message(raw)
`,
      JSON.stringify(tsSigned),
    ],
    { encoding: 'utf8' },
  )
  assert.equal(pyCheck.status, 0, pyCheck.stderr)
})

test('ng.belief/1 validator refuses tampered digests, clamping, numeric ns, extra command fields, ask-in-panel, and mismatched belief/readout bindings', () => {
  const binding = sampleBinding()
  const validBelief = signBeliefMessage({
    schema_version: 'ng.belief/1',
    kind: 'belief',
    ask_id: 'ask-check',
    provenance: 'untested',
    claim_mode: 'direction_only',
    support: { status: 'inside_support', distance: 0.12, excursion_count: 0, clamped: false },
    headroom_quantiles: [{ target: 'rate_rise', q05: 0.05, median: 0.12, q95: 0.22, two_step_cap_floor: 0.01 }],
    gain_ranking: [
      { id: 'sit', action_kind: 'diagnostic_maneuver', bits: 0.4, se_bits: 0.02, delay_ns: '5000000000', utility: 0.35 },
    ],
    binding,
  })

  assert.equal(parseBeliefWireMessage({ ...validBelief, ask_id: 'ask-tampered' }).ok, false, 'tampered ask_id invalidates payload_sha256')
  assert.equal(
    parseBeliefWireMessage({ ...validBelief, provenance: 'validated' as const }).ok,
    false,
    'tampered provenance badge invalidates payload_sha256',
  )

  const resignRaw = (mutated: Record<string, unknown>) => {
    const copy = { ...mutated }
    delete copy['payload_sha256']
    const keys = Object.keys(copy).sort()
    const canonical = JSON.stringify(Object.fromEntries(keys.map((k) => [k, copy[k]])))
    return { ...copy, payload_sha256: sha256Hex(canonical) }
  }

  const badPayloads: readonly [string, unknown][] = [
    ['clamped support (L11)', resignRaw({ ...validBelief, support: { ...validBelief.support, clamped: true } })],
    ['float excursion_count in JSON text', JSON.stringify(validBelief).replace('"excursion_count":0', '"excursion_count":0.0')],
    ['numeric as_of_ns', resignRaw({ ...validBelief, binding: { ...binding, as_of_ns: 24_910_000_000_000 } })],
    ['numeric delay_ns', resignRaw({ ...validBelief, gain_ranking: [{ ...validBelief.gain_ranking[0], delay_ns: 5_000_000_000 }] })],
    ['extra command property set_state', resignRaw({ ...validBelief, set_state: { pool_0: 100 } })],
    ['proposal_only in message provenance', resignRaw({ ...validBelief, provenance: 'proposal_only' })],
    ['empty headroom_quantiles', resignRaw({ ...validBelief, headroom_quantiles: [] })],
    ['missing action_kind', resignRaw({ ...validBelief, gain_ranking: [{ id: 'sit', bits: 0.4, se_bits: 0.02, delay_ns: '5000000000', utility: 0.35 }] })],
    ['unknown refusal reason_code', resignRaw({ schema_version: 'ng.belief/1', kind: 'refusal', ask_id: 'r1', reason_code: 'crash', detail: 'bad', binding })],
  ]

  for (const [label, bad] of badPayloads) {
    const res = parseBeliefWireMessage(bad)
    assert.equal(res.ok, false, `expected refusal for ${label}`)
  }

  const signedAsk = signBeliefMessage({
    schema_version: 'ng.belief/1',
    kind: 'ask',
    ask_id: 'ask-only',
    horizon_ns: '300000000000',
    requested_headroom: ['rate_rise'],
    candidate_actions: [],
    binding,
  })
  assert.ok(parseBeliefWireMessage(signedAsk).ok)
  assert.equal(parseBeliefSnapshots(signedAsk).ok, false, 'panel refuses ask request messages')

  const mismatchedReadout = signBeliefMessage({
    schema_version: 'ng.belief/1',
    kind: 'readout',
    ask_id: 'ask-check',
    provenance: 'validated',
    claim_mode: 'direction_only',
    attributions: [{ channel: 'leg_veins_water', value: 4.2, unit: 'mL' }],
    support: validBelief.support,
    binding,
  })
  assert.equal(
    parseBeliefSnapshots([validBelief, mismatchedReadout]).ok,
    false,
    'mismatched provenance between belief and readout sharing ask_id is refused',
  )
})

test('ranked next checks split cleanly between passive_observation and diagnostic_maneuver, and causal as_of selection withholds future beliefs', () => {
  const b10 = signBeliefMessage({
    schema_version: 'ng.belief/1',
    kind: 'belief',
    ask_id: 'ask-10s',
    provenance: 'untested',
    claim_mode: 'direction_only',
    support: { status: 'inside_support', distance: 0.05, excursion_count: 0, clamped: false },
    headroom_quantiles: [{ target: 'pressure_fall', q05: -7.0, median: -4.5, q95: -2.0, two_step_cap_floor: 0.37 }],
    gain_ranking: [
      { id: 'obs_abp', action_kind: 'passive_observation', bits: 0.12, se_bits: 0.01, delay_ns: '1000000000', utility: 0.12 },
      { id: 'sit', action_kind: 'diagnostic_maneuver', bits: 0.45, se_bits: 0.03, delay_ns: '5000000000', utility: 0.31 },
      { id: 'obs_hr', action_kind: 'passive_observation', bits: 0.28, se_bits: 0.02, delay_ns: '1000000000', utility: 0.28 },
      { id: 'stand', action_kind: 'diagnostic_maneuver', bits: 0.88, se_bits: 0.04, delay_ns: '5000000000', utility: 0.72 },
      { id: 'tilt', action_kind: 'diagnostic_maneuver', bits: 0.61, se_bits: 0.03, delay_ns: '5000000000', utility: 0.54 },
    ],
    binding: sampleBinding(String(at('06:55:10'))),
  })
  const r20 = signBeliefMessage({
    schema_version: 'ng.belief/1',
    kind: 'readout',
    ask_id: 'ask-20s',
    provenance: 'approximate',
    claim_mode: 'calibrated_synthetic',
    attributions: [{ channel: 'sympathetic_traffic', value: 0.52, unit: 'au' }],
    support: { status: 'inside_support', distance: 0.08, excursion_count: 0, clamped: false },
    binding: sampleBinding(String(at('06:55:20'))),
  })
  const ref30 = signBeliefMessage({
    schema_version: 'ng.belief/1',
    kind: 'refusal',
    ask_id: 'ask-30s',
    reason_code: 'outside_support',
    detail: 'Particle support distance exceeded declared envelope.',
    binding: sampleBinding(String(at('06:55:30'))),
  })

  const parsed = parseBeliefSnapshots([ref30, b10, r20].map((m) => JSON.stringify(m)).join('\n'))
  assert.ok(parsed.ok, parsed.ok ? '' : parsed.reason)
  const timeline = parsed.value
  assert.deepEqual(timeline.map((s) => s.askId), ['ask-10s', 'ask-20s', 'ask-30s'])

  const first = timeline[0]!
  assert.equal(first.kind, 'estimate')
  assert.deepEqual(first.passiveObservations.map((g) => g.id), ['obs_hr', 'obs_abp'])
  assert.deepEqual(first.diagnosticManeuvers.map((g) => g.id), ['stand', 'tilt', 'sit'])

  assert.equal(activeBeliefSnapshot(timeline, at('06:55:09.999999999')), null)
  assert.deepEqual(causalBeliefSnapshots(timeline, at('06:55:09.999999999')), [])
  assert.equal(activeBeliefSnapshot(timeline, at('06:55:10'))?.askId, 'ask-10s')
  assert.equal(activeBeliefSnapshot(timeline, at('06:55:19.999999999'))?.askId, 'ask-10s')
  assert.equal(activeBeliefSnapshot(timeline, at('06:55:20'))?.askId, 'ask-20s')
  assert.equal(activeBeliefSnapshot(timeline, at('06:55:30'))?.askId, 'ask-30s')
  assert.equal(activeBeliefSnapshot(timeline, at('06:55:15'))?.askId, 'ask-10s')
})
