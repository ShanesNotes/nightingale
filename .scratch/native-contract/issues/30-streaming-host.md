# 30: A host that streams a run's observations as they are made

Spec: [SRS](../../../docs/srs.md) sections 2 and 6, rules 4 and 13, and the [solver contract](../../../docs/architecture/solver-contract.md).

Type: task

Status: resolved

Blocked by: none

A bedside monitor reads the patient as each step is accepted. Before the streaming host, the driver offered two ways to read a run.

- `gp-driver run` makes `lens.npy` available when the archive closes. `Capture::observed` writes its observation rows in [capture.rs](../../../tools/generative-physiology/driver/src/capture.rs).
- `gp-driver interact` writes a line per beat and waits for a posture answer in `LineLink::after_beat`. Each line holds readings that `BeatReading::between` derives from accepted state. See [teacher.rs](../../../tools/generative-physiology/driver/src/teacher.rs) and [capture.rs](../../../tools/generative-physiology/driver/src/capture.rs).

Both commands step at unbounded pace. In a synthetic run, 20 s of patient time took 2.7 s, and 10 minutes took 84 s. The arena lens reads three one-second means in `arena_lens`. A monitor needs finer pressure samples to find systolic and diastolic values. The arena lens also omits temperature, though `Temperature` is a sensed dimension. See [slice.rs](../../../crates/ng-validate/src/slice.rs) and [quantity.rs](../../../crates/ng-contract/src/quantity.rs).

The clinical workspace prototype's monitor replays a recorded `lens.npy`.

**What to build.** A host outside the physiology closure admits a run, steps it at a pace, passes each accepted step through an `Observer`, and publishes each observation in the archive's lens row format. The host needs

- a transport such as stdout, a local socket or server-sent events
- a default pace of 1 with pause and faster playback
- a bedside lens that samples arterial pressure at the output grid so a monitor can find systolic, diastolic and mean pressure for each beat, and samples temperature if the body produces it
- the patient's clock with each observation and a heartbeat when no observation is due.

- [x] The host streams a synthetic run's observations at pace 1, and the rows it streamed equal the `lens.npy` that `gp-driver run` writes for the same spec and lens.
- [x] A client that connects late gets observations from then on, with the patient's clock.
- [x] The host reads the body only through an observer, and reaches a session only through the boundary port (SRS rule 13).

Interventions, clinical values and changes to the workspace decoder fall outside this ticket.

## Answer

`tools/generative-physiology/driver/` owns the host, bedside lens and archive encoder.
`gp-driver stream SPEC` serves loopback SSE at `GET /events`. A subscriber receives the accepted
clock and lens on joining, then each new observation with its issuing clock. A subscriber joining
between collection and availability receives the result at the first accepted head that reaches it.
Heartbeats carry the clock every 250 ms. Use `--wait-for-client` to receive the admission rows.
`POST /pace` accepts a positive finite rate, an unsigned decimal zero, `pause`, `resume` or
`unbounded`. Signed zero and nonzero rates that round to zero return 400 and preserve the pace.
The final event carries the seal or the solver fault.

The host admits the spec's events through the boundary port. The observer reads every accepted head
from admission onward. `lens::observation_words` gives the stream and `lens.npy` the same channel,
collection time, availability time, value tag and two value words. The bedside lens samples
arterial pressure and heart rate every 10 ms and includes
core temperature when the compiled body produces it. `gp-driver run SPEC --lens bedside --out DIR`
saves the lens in the canonical spec. Its archive opens by spec ID, and its hashed `lens.json`
gives each channel's method, statistic, window and canonical unit.
