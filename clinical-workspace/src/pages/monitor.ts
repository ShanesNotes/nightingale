import catalogue from '../../capture/c273a94e/catalogue.txt?raw'
import lensMetadata from '../../capture/c273a94e/lens.json?raw'
import lensUrl from '../../capture/c273a94e/lens.npy?url'
import summary from '../../capture/c273a94e/summary.txt?raw'
import { isBootId, isPatientId } from '../device.ts'
import { httpLink } from '../monitor/link.ts'
import { start } from '../monitor/monitor.ts'
import { normalizeStreamUrl } from '../monitor/stream.ts'
import { availableBetween, decodeRun } from '../run.ts'
import { isWallTime } from '../time.ts'

const container = document.getElementById('monitor')
if (container === null) throw new Error('monitor.html has no #monitor element')
const boot = crypto.randomUUID()
if (!isBootId(boot)) throw new Error('the boot id is empty')

const params = new URLSearchParams(window.location.search)
const envStream: unknown = import.meta.env['VITE_STREAM_URL']
const rawStream = params.get('stream') ?? (typeof envStream === 'string' && envStream !== '' ? envStream : null)

if (rawStream !== null) {
  const normalized = normalizeStreamUrl(rawStream)
  if (!normalized.ok) {
    container.textContent = `The live stream URL is refused: ${normalized.reason}`
    throw new Error(normalized.reason)
  }
  const rawPatient = params.get('patient')
  const patient = rawPatient !== null && isPatientId(rawPatient) ? rawPatient : undefined
  start(container, {
    stream: { url: normalized.value },
    link: httpLink('/api/device/messages'),
    boot,
    ...(patient !== undefined ? { patient } : {}),
  })
} else {
  const lens = new Uint8Array(await (await fetch(lensUrl)).arrayBuffer())
  const decoded = decodeRun({ lens, catalogue, summary, lensMetadata })
  if (decoded.kind === 'refused') {
    container.textContent = `The recorded run does not decode: ${decoded.reason}`
    throw new Error(decoded.reason)
  }
  const { run } = decoded
  const anchorText: unknown = import.meta.env['VITE_RUN_ANCHOR']
  const anchor = Number(anchorText)
  if (!isPatientId(run.packet)) throw new Error('the run names no patient')
  start(container, {
    patient: run.packet,
    feed: {
      start: run.start,
      end: run.end,
      channels: run.channels,
      lens: run.lens,
      periodNs: run.periodNs,
      between: (after, through) => availableBetween(run, after, through),
    },
    link: httpLink('/api/device/messages'),
    boot,
    ...(typeof anchorText === 'string' && anchorText !== '' && isWallTime(anchor) ? { anchor } : {}),
  })
}
