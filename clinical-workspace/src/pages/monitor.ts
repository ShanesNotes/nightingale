import catalogue from '../../capture/c273a94e/catalogue.txt?raw'
import lensMetadata from '../../capture/c273a94e/lens.json?raw'
import lensUrl from '../../capture/c273a94e/lens.npy?url'
import summary from '../../capture/c273a94e/summary.txt?raw'
import { isBootId, isPatientId } from '../device.ts'
import { httpLink } from '../monitor/link.ts'
import { start } from '../monitor/monitor.ts'
import { availableBetween, decodeRun } from '../run.ts'
import { isWallTime } from '../time.ts'

const container = document.getElementById('monitor')
if (container === null) throw new Error('monitor.html has no #monitor element')
const lens = new Uint8Array(await (await fetch(lensUrl)).arrayBuffer())
const decoded = decodeRun({ lens, catalogue, summary, lensMetadata })
if (decoded.kind === 'refused') {
  container.textContent = `The recorded run does not decode: ${decoded.reason}`
  throw new Error(decoded.reason)
}
const { run } = decoded
const boot = crypto.randomUUID()
const anchorText: unknown = import.meta.env['VITE_RUN_ANCHOR']
const anchor = Number(anchorText)
if (!isPatientId(run.packet) || !isBootId(boot)) throw new Error('the run names no patient, or the boot id is empty')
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
