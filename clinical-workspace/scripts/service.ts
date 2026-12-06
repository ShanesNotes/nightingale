import { readFileSync } from 'node:fs'
import { openChart, persistedRun, pgSql } from '../src/chart.ts'
import { isPatientId, type PatientId } from '../src/device.ts'
import { normalizeStreamUrl, type StreamHeader, subscribeStream } from '../src/monitor/stream.ts'
import { decodeRun } from '../src/run.ts'
import { startService } from '../src/service.ts'
import { add, floorTo, later, type PatientTime, patientTimeAt, SECOND, seconds, wallTime } from '../src/time.ts'

const fail: (reason: string) => never = (reason) => {
  process.stderr.write(`chart service: ${reason}\n`)
  process.exit(1)
}

const url = process.env['CHART_DATABASE_URL'] ?? fail('CHART_DATABASE_URL names no database')
const port = Number(process.env['PORT'] ?? '0')
const rawStreamUrl = process.env['CW_STREAM_URL']

const sql = await pgSql(url)
const streamAbort = new AbortController()
let liveClock: PatientTime | null = null
let runSpec: { readonly specId: string; readonly patient: PatientId; readonly start: PatientTime; readonly end: PatientTime }

if (rawStreamUrl !== undefined && rawStreamUrl !== '') {
  const normalized = normalizeStreamUrl(rawStreamUrl)
  if (!normalized.ok) fail(`CW_STREAM_URL is refused: ${normalized.reason}`)
  const stream = subscribeStream(normalized.value, { batchMs: 100, signal: streamAbort.signal })
  const header = await new Promise<StreamHeader>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('live stream header timed out after 30 s')), 30_000)
    let resolved = false
    ;(async () => {
      for await (const item of stream) {
        if (item.kind === 'header') {
          liveClock = liveClock === null ? item.header.timeNs : later(liveClock, item.header.timeNs)
          if (!resolved) {
            resolved = true
            clearTimeout(timer)
            resolve(item.header)
          }
        } else if (item.kind === 'batch' || item.kind === 'heartbeat' || item.kind === 'end' || item.kind === 'fault') {
          liveClock = liveClock === null ? item.timeNs : later(liveClock, item.timeNs)
          if (!resolved && (item.kind === 'end' || item.kind === 'fault')) {
            resolved = true
            clearTimeout(timer)
            reject(new Error(`live stream ended before header (${item.kind})`))
            return
          }
        }
      }
      if (!resolved) {
        clearTimeout(timer)
        reject(new Error('live stream closed before header'))
      }
    })().catch((error: unknown) => {
      clearTimeout(timer)
      if (!resolved) reject(error)
    })
  }).catch((error: unknown) => fail(String(error)))
  const held = await persistedRun(sql)
  const sameLiveRun = held !== undefined && held.specId === header.specId && held.patient === header.runIdentity
  const start = sameLiveRun ? held.start : floorTo(header.timeNs, SECOND)
  const end = sameLiveRun ? held.end : add(start, seconds(86_400))
  liveClock = header.timeNs
  runSpec = { specId: header.specId, patient: header.runIdentity, start, end }
} else {
  const capture = new URL('../capture/c273a94e/', import.meta.url)
  const decoded = decodeRun({
    lens: readFileSync(new URL('lens.npy', capture)),
    catalogue: readFileSync(new URL('catalogue.txt', capture), 'utf8'),
    summary: readFileSync(new URL('summary.txt', capture), 'utf8'),
    lensMetadata: readFileSync(new URL('lens.json', capture), 'utf8'),
  })
  if (decoded.kind === 'refused') fail(`the recorded run does not decode: ${decoded.reason}`)
  const run = decoded.kind === 'decoded' ? decoded.run : fail('no run')
  const patient = isPatientId(run.packet) ? run.packet : fail('the run names no patient')
  runSpec = { specId: run.specId, patient, start: run.start, end: run.end }
}

const chart = await openChart(sql, runSpec, wallTime(Date.now()))
const nowFn =
  liveClock !== null
    ? () => floorTo(liveClock!, SECOND)
    : () => patientTimeAt(chart.run, wallTime(Date.now()))
const service = await startService({ chart, now: nowFn, port })
process.stdout.write(`chart service ${service.url} anchor ${chart.run.anchor}\n`)

const stop = () => {
  streamAbort.abort()
  service.close().then(() => sql.close()).then(
    () => process.exit(0),
    () => process.exit(1),
  )
}
process.once('SIGTERM', stop)
process.once('SIGINT', stop)
