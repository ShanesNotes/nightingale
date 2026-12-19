import type { Feed } from '../monitor/snapshot.ts'
import { start } from '../workspace/start.ts'

const container = document.getElementById('workspace')
if (container === null) throw new Error('index.html has no #workspace element')

let currentFeed: Feed | undefined
let loading: Promise<void> | null = null

function warmRecordedFeed(): Promise<void> {
  if (loading !== null) return loading
  loading = (async () => {
    try {
      const [{ default: catalogue }, { default: lensMetadata }, { default: lensUrl }, { default: summary }, { availableBetween, decodeRun }] =
        await Promise.all([
          import('../../capture/c273a94e/catalogue.txt?raw'),
          import('../../capture/c273a94e/lens.json?raw'),
          import('../../capture/c273a94e/lens.npy?url'),
          import('../../capture/c273a94e/summary.txt?raw'),
          import('../run.ts'),
        ])
      const response = await fetch(lensUrl)
      if (!response.ok) return
      const lens = new Uint8Array(await response.arrayBuffer())
      const decoded = decodeRun({ lens, catalogue, summary, lensMetadata })
      if (decoded.kind === 'decoded') {
        const { run } = decoded
        currentFeed = {
          start: run.start,
          end: run.end,
          channels: run.channels,
          lens: run.lens,
          periodNs: run.periodNs,
          between: (after, through) => availableBetween(run, after, through),
        }
      }
    } catch {}
  })()
  return loading
}

start(container, {
  getFeed: () => {
    if (currentFeed === undefined) void warmRecordedFeed()
    return currentFeed
  },
})

setTimeout(() => {
  void warmRecordedFeed()
}, 400)
