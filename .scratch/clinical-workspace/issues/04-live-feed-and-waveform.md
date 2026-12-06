# 04: The monitor shows the arterial waveform and reads a live stream

Type: task
Status: open
Blocked by: 03, `.scratch/native-contract/issues/30-streaming-host.md`

**What to build:** A rolling 6-second arterial pressure waveform strip on the bedside monitor, and a live `gp-observations/1` server-sent events client with pace controls for [native-contract 30](../../native-contract/issues/30-streaming-host.md)'s streaming host.

[Ticket 03](03-systolic-and-diastolic.md) derives beat systolic, diastolic and mean arterial pressure from the 10 ms bedside lens, and [native-contract 30](../../native-contract/issues/30-streaming-host.md) (`nightingale#276`) serves live observations at `GET /events` and pace changes at `POST /pace` on loopback. The monitor still shows numbers alone and reads only a recorded capture.

- [x] A pure rolling 6-second arterial pressure waveform module renders the 100 Hz trace as declarative SVG on both recorded replay and live streams, without drawing a line across an interruption or absent sample, and reports `no waveform source` when no high-rate arterial channel is present
- [x] Sub-second waveform updates in recorded replay leave whole-second tiles, `#clock`, sequence numbers and chart outbox messages untouched
- [x] A `gp-observations/1` SSE decoder and `fetch` stream subscriber validates `header`, `observation`, `heartbeat`, `end` and `fault` frames, refuses non-synthetic or malformed frames at the boundary, restricts URLs to loopback hosts, and sends plain-text `POST /pace` commands (`pause`, `resume`, `1`, `2`, `4`, `unbounded`) without CORS preflight
- [x] Streaming `capture/c273a94e/` over SSE produces the exact whole-second `HR`, `ABP sys`, `ABP dia` and `ABP mean` device messages as recorded replay, and preserves outbox delivery across outages, reconnects, clean run end and engine faults
- [x] The monitor page supports `?stream=<loopback url>` (or `CW_STREAM_URL` via `scripts/dev.ts` and `scripts/service.ts`) while defaulting to `capture/c273a94e/` recorded replay and never building or running the engine from `clinical-workspace/`
- [ ] The `verify-clinical-workspace` walk checks both the recorded waveform strip and a live loopback SSE stream with pace controls

**Non-goals:** saving waveform strips in Postgres; an ECG waveform; building or running the Rust engine from `clinical-workspace/`.

## Answer

**Arterial waveform strip (`clinical-workspace/src/monitor/waveform.ts`).** `appendWaveform` maintains a bounded 6-second rolling buffer of arterial pressure samples (`601` points at 100 Hz) with monotonic cursor tracking and delayed `pending`-to-`present` replacement. `waveformGeometry` projects visible samples into declarative SVG path segments with a steady `0–160 mmHg` grid (expanding cleanly in 40 mmHg brackets beyond `[0, 160]`) and 1-second time markers. Absent samples and timing breaks past `maxStepFor(periodNs)` split into disjoint `<path data-waveform="segment">` elements so no line bridges missing data; legacy 1 Hz captures and unsupported pressure units show `no waveform source`.

**Live `gp-observations/1` SSE client and monitor integration (`clinical-workspace/src/monitor/stream.ts`, `src/monitor/monitor.ts`, `src/pages/monitor.ts`, `scripts/service.ts`, `scripts/dev.ts`).** `stream.ts` enforces loopback-only URLs, strictly decodes `gp-observations/1` `header`, 6-word IEEE-754 `observation`, `heartbeat`, `end` and `fault` frames (refusing non-synthetic or malformed input), batches high-rate SSE frames (~40 ms), stops cleanly on `end`/`fault` without reconnecting, and sends plain-text `POST /pace` requests (`pause`, `resume`, `1`, `2`, `4`, `unbounded`) matching `gp-driver stream`'s CORS simple-request contract. `monitor.ts` keeps whole-second clinical tiles and 1 Hz `DeviceMessage` emission decoupled from sub-second waveform sweeps, retries held outbox messages across chart outages, and reports engine faults plainly without calling them death. `pages/monitor.ts` connects live on `?stream=<url>` or `VITE_STREAM_URL` while keeping recorded `c273a94e` replay as the default; `scripts/service.ts` and `scripts/dev.ts` optionally follow `CW_STREAM_URL` so the chart service tracks the live stream's patient and clock.

**Verification.** Verified in unit tests (`118/118` passed across `test/waveform.test.ts`, `test/stream.test.ts`, `test/monitor.test.ts`, `test/time.test.ts` and the existing suite), including second-for-second equivalence between SSE streaming and recorded replay of `c273a94e`, against the live compiled `gp-driver stream --lens bedside` binary (`POST /pace` `pause` to `unbounded`, `1,202` observations, clean seal end), and in Chromium against Docker Postgres (`88 PASS`, `0 FAIL`, `~/lanes/logs/cw-04/walk/walk.txt`, sha256 `788ee734cae64888394cc0dbc5fdbd4b2db8f8ef9f73396d076a7e5cda9fd6ac`; `chart-tree.json`, sha256 `f760040d635fda12f8e2bab447bfe78b979da4d36eb30adbd350c179aca82050`). The follow-up PR lands the `.agents/skills/verify-clinical-workspace/` walk additions and closes the final box.
