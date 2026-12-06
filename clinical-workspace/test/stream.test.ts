import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { test } from 'node:test'
import { openChart, persistedRun, pgliteSql } from '../src/chart.ts'
import { isBootId, isPatientId } from '../src/device.ts'
import { messageForStreamItem, Message, monitor } from '../src/monitor/monitor.ts'
import {
  createSseParser,
  httpStreamControl,
  normalizeStreamUrl,
  parseSseEvent,
  parseStreamHeader,
  parseStreamObservation,
  type StreamFeedItem,
  subscribeStream,
} from '../src/monitor/stream.ts'
import type { Observation } from '../src/observation.ts'
import { availableBetween, decodeRun } from '../src/run.ts'
import { add, floorTo, type PatientTime, SECOND, seconds, wallTime } from '../src/time.ts'
import { chartDouble } from './link-double.ts'

function bitsOfFloat(value: number): string {
  const view = new DataView(new ArrayBuffer(8))
  view.setFloat64(0, value, true)
  return view.getBigUint64(0, true).toString()
}

function encodeObservationRow(obs: Observation): readonly string[] {
  if (obs.value.kind === 'present') {
    return [String(obs.channel), String(obs.collected), String(obs.available), '0', bitsOfFloat(obs.value.value), '0']
  }
  const tag = obs.value.kind === 'not collected' ? '1' : obs.value.kind === 'pending' ? '2' : '3'
  return [String(obs.channel), String(obs.collected), String(obs.available), tag, '0', '0']
}

const VALID_HEADER = JSON.stringify({
  version: 1,
  spec_id: 'spec-abc',
  lens: 'bedside',
  period_ns: '10000000',
  channels: [
    { channel: 0, row: 'algebraic/CV/rate/body', method: 'synthetic heart rate', unit: '1/s', window_ns: '10000000', statistic: 'sample' },
    { channel: 1, row: 'algebraic/CV/blood pressure/systemic arteries', method: 'synthetic arterial line', unit: 'mmHg', window_ns: '10000000', statistic: 'sample' },
  ],
  schema: 'gp-observations/1',
  synthetic: true,
  run_identity: 'run-id-1234',
  lens_digest: 'lens-digest-5678',
  columns: ['channel', 'collected_ns', 'available_ns', 'tag', 'hi', 'lo'],
  time_ns: '24900000000000',
  pace: 1,
})

test('normalizeStreamUrl accepts loopback roots and /events and refuses remote or malformed URLs', () => {
  assert.deepEqual(normalizeStreamUrl('http://127.0.0.1:8080'), { ok: true, value: 'http://127.0.0.1:8080' })
  assert.deepEqual(normalizeStreamUrl('http://localhost:8080/events'), { ok: true, value: 'http://localhost:8080' })
  assert.deepEqual(normalizeStreamUrl('http://[::1]:9000/'), { ok: true, value: 'http://[::1]:9000' })
  for (const bad of [
    'not a url',
    'file:///tmp/events',
    'ws://127.0.0.1:8080',
    'http://example.com:8080',
    'http://127.0.0.1:8080/events?x=1',
    'http://127.0.0.1:8080/other',
  ]) {
    assert.equal(normalizeStreamUrl(bad).ok, false, bad)
  }
})

test('stream header and observation parsers decode gp-observations/1 frames and refuse malformed input', () => {
  const header = parseStreamHeader(VALID_HEADER)
  assert.ok(header.ok)
  assert.equal(header.value.specId, 'spec-abc')
  assert.equal(header.value.runIdentity, 'run-id-1234')
  assert.equal(header.value.channels.length, 2)
  assert.equal(header.value.pace, 1)

  const obs = parseStreamObservation(
    JSON.stringify({ time_ns: '24900010000000', row: ['1', '24900010000000', '24900010000000', '0', bitsOfFloat(118.5), '0'] }),
    2,
  )
  assert.ok(obs.ok)
  assert.deepEqual(obs.value.observation.value, { kind: 'present', value: 118.5 })

  for (const [tag, expected] of [
    ['1', 'not collected'],
    ['2', 'pending'],
    ['3', 'invalid signal'],
  ] as const) {
    const parsed = parseStreamObservation(
      JSON.stringify({ time_ns: '24900010000000', row: ['0', '24900010000000', '24900010000000', tag, '0', '0'] }),
      2,
    )
    assert.ok(parsed.ok)
    assert.deepEqual(parsed.value.observation.value, { kind: expected })
  }

  const base = JSON.parse(VALID_HEADER) as Record<string, unknown>
  for (const broken of [
    { ...base, synthetic: false },
    { ...base, version: 2 },
    { ...base, schema: 'other/1' },
    { ...base, columns: ['channel'] },
    { ...base, channels: [] },
    { ...base, pace: -1 },
    { ...base, period_ns: '0' },
  ]) {
    assert.equal(parseStreamHeader(JSON.stringify(broken)).ok, false)
  }

  assert.equal(parseSseEvent('observation', '{"time_ns":"0","row":["0","0","0","1","0","0"]}', null).ok, false)
  assert.equal(parseSseEvent('unknown', '{}', 2).ok, false)
  assert.equal(
    parseStreamObservation(JSON.stringify({ time_ns: '10', row: ['2', '10', '10', '1', '0', '0'] }), 2).ok,
    false,
    'out of range channel',
  )
  assert.equal(
    parseStreamObservation(JSON.stringify({ time_ns: '10', row: ['0', '20', '10', '1', '0', '0'] }), 2).ok,
    false,
    'available before collected',
  )
  assert.equal(
    parseStreamObservation(JSON.stringify({ time_ns: '10', row: ['0', '10', '10', '1', '9', '0'] }), 2).ok,
    false,
    'absence carrying value bits',
  )
  assert.equal(
    parseStreamObservation(JSON.stringify({ time_ns: '10', row: ['0', '10', '10', '0', bitsOfFloat(Number.NaN), '0'] }), 2).ok,
    false,
    'non-finite float',
  )
})

test('createSseParser handles split chunks, CRLF, comments and multiple data lines', () => {
  const raw = ': keepalive\r\nevent: header\r\ndata: {"a":1}\r\n\r\nevent: heartbeat\ndata: line1\ndata: line2\n\n'
  const parser = createSseParser()
  const frames = []
  for (let i = 0; i < raw.length; i += 3) {
    frames.push(...parser.push(raw.slice(i, i + 3)))
  }
  frames.push(...parser.finish())
  assert.deepEqual(frames, [
    { event: 'header', data: '{"a":1}' },
    { event: 'heartbeat', data: 'line1\nline2' },
  ])
})

test('live SSE streaming of c273a94e matches recorded replay second for second and supports plain-text POST /pace', async () => {
  const dir = new URL('../capture/c273a94e/', import.meta.url)
  const decoded = decodeRun({
    lens: readFileSync(new URL('lens.npy', dir)),
    catalogue: readFileSync(new URL('catalogue.txt', dir), 'utf8'),
    summary: readFileSync(new URL('summary.txt', dir), 'utf8'),
    lensMetadata: readFileSync(new URL('lens.json', dir), 'utf8'),
  })
  assert.ok(decoded.kind === 'decoded')
  const { run } = decoded
  const limit = add(run.start, seconds(5))
  const slice = run.observations.filter((o) => o.available <= limit)
  const patient = run.packet
  assert.ok(isPatientId(patient))

  let currentPace: number | 'unbounded' = 1
  const receivedPaceRequests: { readonly body: string; readonly contentType: string | undefined }[] = []
  let eventConnections = 0
  let streamFinished = false

  const server = createServer((req, res) => {
    if (req.method === 'POST' && req.url === '/pace') {
      const chunks: Buffer[] = []
      req.on('data', (c: Buffer) => chunks.push(c))
      req.on('end', () => {
        const body = Buffer.concat(chunks).toString('utf8').trim()
        receivedPaceRequests.push({ body, contentType: req.headers['content-type'] })
        if (streamFinished) {
          res.writeHead(410, { 'content-type': 'application/json' }).end('')
          return
        }
        if (body === 'pause') currentPace = 0
        else if (body === 'resume') currentPace = 1
        else if (body === 'unbounded') currentPace = 'unbounded'
        else if (/^\d+(\.\d+)?$/.test(body) && Number(body) > 0) currentPace = Number(body)
        else {
          res.writeHead(400, { 'content-type': 'application/json' }).end('{"error":"invalid pace"}')
          return
        }
        res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify({ time_ns: String(run.start), pace: currentPace }))
      })
      return
    }
    if (req.method === 'GET' && req.url === '/events') {
      eventConnections += 1
      res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' })
      const header = {
        version: 1,
        spec_id: run.specId,
        lens: 'bedside',
        period_ns: String(run.periodNs),
        channels: run.lens.map((ch, idx) => ({
          channel: idx,
          row: ch.row,
          method: ch.method ?? 'synthetic',
          unit: ch.unit,
          window_ns: String(ch.windowNs),
          statistic: ch.statistic,
        })),
        schema: 'gp-observations/1',
        synthetic: true,
        run_identity: patient,
        lens_digest: 'test-lens-digest',
        columns: ['channel', 'collected_ns', 'available_ns', 'tag', 'hi', 'lo'],
        time_ns: String(run.start),
        pace: currentPace,
      }
      res.write(`event: header\ndata: ${JSON.stringify(header)}\n\n`)
      for (const obs of slice) {
        const t = obs.value.kind === 'pending' ? obs.collected : obs.available
        res.write(`event: observation\ndata: ${JSON.stringify({ time_ns: String(t), row: encodeObservationRow(obs) })}\n\n`)
      }
      res.write(`event: heartbeat\ndata: ${JSON.stringify({ time_ns: String(limit), pace: currentPace })}\n\n`)
      streamFinished = true
      res.write(`event: end\ndata: ${JSON.stringify({ time_ns: String(limit), pace: currentPace, seal: 'abcdef0123456789' })}\n\n`)
      res.end()
      return
    }
    res.writeHead(404).end()
  })

  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve))
  const address = server.address()
  assert.ok(address !== null && typeof address !== 'string')
  const baseUrl = `http://127.0.0.1:${address.port}`

  try {
    const control = httpStreamControl(baseUrl)
    const paused = await control.setPace('pause')
    assert.deepEqual(paused, { kind: 'ok', timeNs: run.start, pace: 0 })
    const fast = await control.setPace('4')
    assert.deepEqual(fast, { kind: 'ok', timeNs: run.start, pace: 4 })
    assert.equal(receivedPaceRequests[0]?.body, 'pause')
    assert.ok(!(receivedPaceRequests[0]?.contentType ?? '').includes('application/json'), 'POST /pace avoids JSON preflight')

    const items: StreamFeedItem[] = []
    for await (const item of subscribeStream(baseUrl, { batchMs: 10, retryMs: 50 })) {
      items.push(item)
    }
    assert.equal(eventConnections, 1, 'subscribeStream never reconnects after event: end')
    assert.equal(items[0]?.kind, 'header')
    assert.equal(items.at(-1)?.kind, 'end')
    assert.deepEqual(await control.setPace('1'), { kind: 'ended' })

    const bootLive = 'live-eq-boot'
    const bootRec = 'rec-eq-boot'
    assert.ok(isBootId(bootLive) && isBootId(bootRec))
    const liveDouble = chartDouble(patient)
    const recDouble = chartDouble(patient)

    const liveProgram = monitor({ stream: { url: baseUrl, control }, link: liveDouble.link, boot: bootLive })
    let liveModel = liveProgram.init().model
    for (const item of items) {
      const res = liveProgram.update(liveModel, messageForStreamItem(item))
      liveModel = res.model
      if (res.commands?.length) {
        const answer = liveDouble.answer(liveModel.outbox)
        liveModel = liveProgram.update(liveModel, liveProgram.messageFor(answer)).model
      }
    }

    const recProgram = monitor({
      patient,
      feed: {
        start: run.start,
        end: run.end,
        channels: run.channels,
        lens: run.lens,
        periodNs: run.periodNs,
        between: (after: PatientTime | undefined, through: PatientTime) => availableBetween(run, after, through),
      },
      link: recDouble.link,
      boot: bootRec,
    })
    let recModel = recProgram.init().model
    for (let s = 0; s <= 5; s += 1) {
      const res = recProgram.update(recModel, Message.SecondPassed({ now: add(run.start, seconds(s)) }))
      recModel = res.model
      if (res.commands?.length) {
        const answer = recDouble.answer(recModel.outbox)
        recModel = recProgram.update(recModel, recProgram.messageFor(answer)).model
      }
    }

    const stripBoot = (list: ReturnType<typeof liveDouble.held>) =>
      list.map((msg) => ({ ...msg, boot: 'same' }))
    assert.deepEqual(stripBoot(liveDouble.held()), stripBoot(recDouble.held()))
  } finally {
    await new Promise<void>((resolve, reject) => server.close((err) => (err ? reject(err) : resolve())))
  }
})

test('persistedRun preserves live run start and end across chart service restarts while rejecting a different run', async () => {
  const sql = await pgliteSql()
  try {
    assert.equal(await persistedRun(sql), undefined)
    const p1 = 'live-patient-1'
    const p2 = 'live-patient-2'
    assert.ok(isPatientId(p1) && isPatientId(p2))
    const t0 = 24_900 * SECOND
    const header0 = parseStreamHeader(VALID_HEADER)
    assert.ok(header0.ok)
    const start0 = floorTo(header0.value.timeNs, SECOND)
    assert.equal(start0, t0)
    const tLater = add(start0, seconds(45))
    const end0 = add(start0, seconds(86_400))
    await openChart(sql, { specId: 'live-spec', patient: p1, start: start0, end: end0 }, wallTime(1_000))

    const held = await persistedRun(sql)
    assert.ok(held !== undefined)
    assert.equal(held.start, start0)
    assert.equal(held.end, end0)

    const same = held.specId === 'live-spec' && held.patient === p1
    assert.equal(same, true)
    const reopened = await openChart(
      sql,
      { specId: 'live-spec', patient: p1, start: same ? held.start : floorTo(tLater, SECOND), end: same ? held.end : add(tLater, seconds(86_400)) },
      wallTime(46_000),
    )
    assert.equal(reopened.run.start, start0)
    assert.equal(reopened.run.end, end0)

    await assert.rejects(
      openChart(sql, { specId: 'live-spec', patient: p2, start: start0, end: end0 }, wallTime(46_000)),
      /holds run/,
    )
  } finally {
    await sql.close()
  }
})
