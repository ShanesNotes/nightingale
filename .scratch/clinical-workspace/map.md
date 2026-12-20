# Clinical workspace wayfinder map

## Destination

One chart holds every kind of entry a care team writes about one patient, in one shape. Every screen is a view of that chart, a tree of plain text files among them, and the bedside monitor shows every vital the engine can source. All of it runs on synthetic patients.

## Notes

- The package is `clinical-workspace/`: a chart service on Postgres, a standalone bedside monitor and a chart screen. It reads the engine's output and never builds or runs the engine. The `verify-clinical-workspace` skill drives it.
- The workspace's vision stays outside the repo ([governance section 2](../../docs/governance.md#2-what-belongs-in-the-repo)). This map holds build tickets only, and each ticket states its own reason.
- State, chart entries, observations and beliefs are different kinds of fact and never merge ([SRS rule 1](../../docs/srs.md#3-hard-rules), `GLOSSARY.md`). A clinician writes chart entries. A device's readings reach the chart as device messages and stay apart from entries. A belief is inferred outside the engine and shown read-only with its provenance label.
- The chart only appends. An edit is a new version that names the version it replaces, and the database refuses an update, a delete and a stale version.
- Every screen is a pure function of the chart's read model and keeps no facts of its own.
- Values are synthetic. A vital the engine does not produce shows "no source", never a number.
- Two engine tickets feed this line: [native-contract 29](../native-contract/issues/29-pressure-unit.md), the pressure unit, and [native-contract 30](../native-contract/issues/30-streaming-host.md), a host that streams observations through a bedside lens.
- A change under `clinical-workspace/` alone runs only the gate's `50-workspace` step (`tools/gate/paths.toml`).
- Which ticket is built next is the developer reviewer's call.

## Decisions so far

- [The prototype](../../clinical-workspace/src/chart.ts): one append-only chart in Postgres behind a small chart service, a monitor that replays the recorded run `307caf19` through an outbox that survives an outage, and a flowsheet that reads only the chart. The monitor's link is model-checked in `docs/statecharts/monitor.tla`.
- [One entry shape](issues/01-one-entry-shape.md): every entry shares a spine (patient, author, care time, charted time, write id, versions), and each kind keeps its content in a typed Postgres table of its own, drawn with its parser, forms and checks from one catalog in `clinical-workspace/src/entry-kinds.ts`. A third kind costs its catalog entry and three test samples, plus a draft and a section if the screen shows it, and it adds a table, so a developer's database needs `npm run reset`. Typed columns beat jsonb and text content because Postgres and the parser then refuse the same rows, with no check written twice.
- [The chart as a tree of text files](issues/02-chart-as-text-tree.md): `tree(readModel)` projects the chart to deterministic plain-text files (`index.txt`, `entries/<kind>/<id>.txt`, `monitor/statements.txt`, and active vital minute files) with lossless round-trip and no legacy `/versions` route (`nightingale#270`, `nightingale#273`, `nightingale#275`).
- [Systolic and diastolic pressure](issues/03-systolic-and-diastolic.md): `decodeRun` validates `lens.json` canonical units (`nightingale#274`), `src/monitor/arterial.ts` derives beat systolic, diastolic and mean pressure from the 10 ms bedside capture (`c273a94e`, `nightingale#276`), and the monitor shows plain-word absence before beat 1 and across interruptions.
- [Live feed and arterial waveform](issues/04-live-feed-and-waveform.md): `src/monitor/waveform.ts` renders a rolling 6-second 100 Hz arterial pressure SVG strip that breaks cleanly across interruptions, and `src/monitor/stream.ts` connects the monitor (and optionally `scripts/service.ts` via `CW_STREAM_URL`) to loopback `gp-observations/1` SSE hosts (`nightingale#276`) with plain-text `POST /pace` controls while defaulting to recorded replay.
- [The chart as known at a simulated instant](issues/05-the-chart-as-known-at-a-simulated-instant.md): `Chart.readModel(now)` bounds entry versions by `charted_ns <= now`, vitals readings by `max(available_ns, arrived_ns) <= now`, and monitor statements by `max(at_ns, arrived_ns) <= now`, while `tree(model, { projection: 'encounter' })` strips future run bounds from `index.txt` (`nightingale#297`).
- [Time-scrubber debrief and labeled belief display](issues/06-as-of-scrubber-and-labeled-belief-display.md): `GET /api/chart?as_of=<ns>`, `src/monitor/snapshot.ts`, and the replay scrubber drive the read-only debrief chart and arterial waveform strip to the same simulated instant `t`, while `src/belief.ts` validates signed `ng.belief/1` JSON (`belief`, `readout`, `refusal`) for a read-only belief panel and `tree(...)` projection behind human gate 6.

## Not yet specified

- **Which vitals have a source.** Heart rate and arterial pressure (systolic, diastolic and mean) do. SpO2 and respiratory rate wait for the body's gas loop, and temperature for its heat loop ([body map](../body/map.md)) through a whole-body bedside lens.
- **The ECG.** [SRS section 6](../../docs/srs.md#6-fidelity-aims) requires the waveform on the monitor, and no ticket plans one ([body map](../body/map.md), "Not yet specified").
- **Saved waveform strips.** [Ticket 04](issues/04-live-feed-and-waveform.md) shows the live rolling arterial pressure trace on the monitor; keeping strips in the chart needs a storage shape of its own.
- **Kinds of entry past the second.** [Ticket 01](issues/01-one-entry-shape.md) proves the shape on two kinds. Orders, medication administration and assessments each need a ticket of their own, and their clinical content needs review (SRS rule 16). Content is flat named fields, so a kind with nested or repeated parts needs more relational work.
- **A second device.** One device is only a guess at what devices share.

## Out of scope

- Who may write what. An entry names its author. What an author is permitted to do belongs to whatever runs that author, not to the chart.
- Policy, grading, scenarios and lessons.
- Clinical values, and any claim about the care of a real patient.
- Anything that builds or runs the engine from this package.
- Styling beyond what keeps a screen readable.
