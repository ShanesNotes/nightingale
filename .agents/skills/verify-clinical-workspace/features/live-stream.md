# Live SSE stream and arterial waveform

The bedside monitor also connects to a loopback `gp-observations/1` server-sent events host (such as `gp-driver stream`), renders its 100 Hz arterial pressure waveform strip and beat-derived tiles live, delivers 1 Hz device readings to the chart service, and sends plain-text pace commands (`pause`, `resume`, `1`, `2`, `4`, `unbounded`) to `POST /pace`.

## Sub-features

- `live-feed` connects to `GET /events`, validates the `header` frame, and names the live synthetic stream, lens, pace and patient.
- `live-waveform` renders the rolling 6-second arterial pressure SVG trace (`#waveform-svg`, `path[data-waveform="segment"]`) as 10 ms observations stream in.
- `live-pace` pauses, resumes and changes playback speed through `#pace-controls` (`POST /pace`), updating `#pace` and `#pace-toggle`.
- `live-link` delivers 1 Hz readings from the live stream to the chart service through the same outbox.

## How to get to it (user POV)

- Open `<vite url>/monitor.html?stream=<loopback stream url>` (or start `npm run dev` with `CW_STREAM_URL=<loopback stream url>`).

## Driving it with npm run drive

Preconditions:

- The launch and doctor checks pass, and a loopback `gp-observations/1` SSE host is serving `GET /events` and `POST /pace` (in `walk.sh`, a local Node fixture server replays `capture/c273a94e/` without building or running the Rust engine).

- **Open.** Run `npm run drive -- open live "<monitor url>?stream=<stream url>"`.
- **Feed and tiles.** Wait for `#feed` to report `live synthetic stream (bedside lens`, for `HR` in `/min` and `ABP sys`, `ABP dia`, `ABP mean` in `mmHg`, and for `SpO2`, `RR`, `Temp` to read `no source`.
- **Waveform.** Check `#waveform` has `data-source="sourced"`, `#waveform-svg` exists, and at least one `path[data-waveform="segment"]` is drawn.
- **Pace controls.** Click `#pace-toggle` (`Pause`) and wait for `#pace` to read `Pace: paused` and `#pace-toggle` to read `Resume`. Click `#pace-4` and wait for `#pace` to read `Pace: 4x`.
- **Link and proof.** Wait for `#link` to read `Everything delivered to the chart.` and take `<evidence>/12-live-monitor.png`.

## Gotchas

- `gp-driver stream`'s HTTP host handles `GET /events` and `POST /pace` with loopback CORS and no `OPTIONS` preflight, so `POST /pace` must send a plain-text body without `Content-Type: application/json`.
- `clinical-workspace/` never builds or runs the Rust engine; `walk.sh` uses a loopback Node fixture server in the exact `gp-observations/1` wire format.
