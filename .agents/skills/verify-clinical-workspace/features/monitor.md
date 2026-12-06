# The bedside monitor

The monitor replays the recorded bedside run as hardware would: one tile per vital of the table, heart rate in `/min` and beat-derived systolic, diastolic and mean arterial pressure in `mmHg` as whole numbers each second (reading canonical units from `lens.json`), a rolling 6-second arterial pressure waveform strip (`#waveform-svg`), and "no source" for the three vitals the engine does not produce (`SpO2`, `RR`, `Temp`). Before the first whole beat, and across any interruption in the arterial pressure channel, the arterial pressure tiles show no number and say why, and the waveform breaks without bridging the interruption. It names the patient, says the feed is a recorded synthetic run and when it ended, and says in words how its link to the chart service is.

## Sub-features

- `monitor-tiles` shows each vital's latest reading, or why there is none.
- `monitor-waveform` renders the rolling 6-second 100 Hz arterial pressure SVG trace (`#waveform`, `#waveform-svg`, `path[data-waveform="segment"]`).
- `monitor-no-source` shows "no source" for SpO2, respiratory rate and temperature, and never shows filtration.
- `monitor-values` shows the observer's own heart rate and beat-derived systolic, diastolic and mean arterial pressure for the second on its clock.
- `monitor-link` says everything is delivered, or how many messages it holds and since when the chart service has not answered.

## How to get to it (user POV)

- Open the monitor URL the launcher printed, `<vite url>/monitor.html`.

## Driving it with npm run drive

Preconditions:

- The launch and doctor checks pass, and the `monitor` tab is open.

- **Tiles.** Wait for heart rate and the three arterial pressure tiles (`HR` in `/min`; `ABP sys`, `ABP dia` and `ABP mean` in `mmHg`).
- **No source.** Run `npm run drive -- text monitor 'td[data-tile="SpO2"]'`, and the same for `RR` and `Temp`. Each prints `no source`. `npm run drive -- eval monitor "/filtration/i.test(document.body.innerText)"` prints `false`.
- **Observer's values.** Read `#clock` and the `HR`, `ABP sys`, `ABP dia` and `ABP mean` tiles in one frame. Decode `capture/c273a94e/` with `src/run.ts` (including `lens.json`) and evaluate `arterialAt` at that clock: all four tiles equal the capture's rounded values.
- **Link.** Run `npm run drive -- text monitor '#link'`. It prints `Everything delivered to the chart.` on a healthy link.
- **Proof.** Run `npm run drive -- shot monitor <evidence>/01-monitor.png`.

## Gotchas

- The tiles and the clock change every second, so read them in one `eval`.
- `06:55:00` and `06:55:01`, before the first whole beat completes, pass before the page opens. The monitor and arterial unit tests prove those moments and channel interruptions.
