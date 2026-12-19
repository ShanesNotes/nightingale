# Replay time-scrubber debrief and labeled belief display

In recorded replay and debrief mode, the clinical workspace scrubs to any simulated instant `as_of(t)`, driving `GET /api/chart?as_of=<ns>`, the inline bedside monitor strip (`#debrief-monitor`), and any open bedside monitor tab (`#monitor-scrubber`) synchronously to `t`, while optionally displaying a read-only `ng.belief/1` belief artifact (`belief`, `readout`, or `refusal`) separated from bedside observations, clinician chart entries, and debrief-only engine state.

## Sub-features

- `encounter-gate` keeps `#belief-panel`, `#toggle-belief` and `#debrief-state` out of the active encounter DOM unless live belief exposure is explicitly enabled behind human gate 6.
- `causal-scrubber` switches `#workspace` into read-only debrief mode (`#enter-debrief`), disables charting forms, scrubs backward and forward across clinician amendments and device arrivals via `#as-of-clock` and `#as-of-go`, and syncs the open `monitor` tab over `BroadcastChannel`.
- `belief-display` opens `#belief-panel`, validates signed `ng.belief/1` JSON (`[belief, readout]` and `refusal`), renders `#belief-provenance`, `#belief-cones-table` with inline cone SVGs, `#belief-attributions` marked unscored, and `#belief-passive-observations` apart from `#belief-diagnostic-maneuvers`, with zero form controls inside `#belief-display` and zero writes to Postgres.
- `encounter-tree` exports `node scripts/tree.ts <dir> <service url> --as-of <ns> --encounter` and checks that future amendments, future notes, scenario headers and unapproved beliefs are absent.

## How to get to it (user POV)

- On the clinical workspace page, click `Replay / debrief` (`#enter-debrief`), drag `#as-of-range` or enter a time in `#as-of-clock` and click `Go to as_of` (`#as-of-go`), and click `Show belief panel` (`#toggle-belief`) to paste signed `ng.belief/1` JSON and click `Load belief JSON` (`#belief-load`). Click `Return to live encounter` (`#return-live`) to resume live charting.

## Driving it with npm run drive

Preconditions:

- The launch and doctor checks pass, and `chart-a-vital`, `amend` and `chart-a-note` have written an amended `RR` entry (version 1 `18 /min`, version 2 `20 /min`) and a note charted later.

- **Check encounter isolation.** Before clicking `#enter-debrief`, check `#belief-panel`, `#toggle-belief` and `#debrief-state` are `null`.
- **Enter debrief and scrub before the amendment.** Click `#enter-debrief`, wait for `#as-of-scrubber`, fill `#as-of-clock` with the nanosecond instant just before version 2 of `RR` was charted, and click `#as-of-go`. Wait for `tr[data-vital="RR"][data-source="charted"]` to show `18 /min` without `edited`, `#note-list` to read `No notes charted yet.`, and `#monitor-as-of-status` on the `monitor` tab to report `Scrubbed as_of`.
- **Scrub forward and back.** Scrub to the note's charted time and wait for `20 /min` (`edited`) and the note text, then scrub back to confirm `18 /min` returns without hindsight leakage.
- **Load read-only belief and refusal JSON.** Click `#toggle-belief`, fill `#belief-json-input` with signed `ng.belief/1` `[belief, readout]` JSON, click `#belief-load`, check `#belief-provenance`, `#belief-cones-table`, `#belief-attributions[data-scored="false"]`, `#belief-passive-observations`, `#belief-diagnostic-maneuvers`, and zero controls inside `#belief-display`, and take `<evidence>/13-debrief-belief.png`. Load a signed `ng.belief/1` `refusal` message and check `#belief-refusal`.
- **Return to live encounter.** Click `#return-live` and wait for `#as-of-scrubber` and `#belief-panel` to disappear and `#monitor-as-of-status` on the `monitor` tab to read `Replay clock: live`.

## Gotchas

- `ng.belief/1` requires canonical sorted-key SHA-256 in `payload_sha256` and string nanosecond fields (`as_of_ns`, `delay_ns`); an unsigned or tampered payload renders `#belief-invalid` by design.
- In debrief mode, `#chart`, `#chart-note` and `#edit` are disabled so a replay scrub cannot write chart entries into the live service clock.
