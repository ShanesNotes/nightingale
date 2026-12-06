# 03: The monitor shows systolic and diastolic pressure

Type: task
Status: resolved
Blocked by: `.scratch/native-contract/issues/30-streaming-host.md`

**What to build:** The monitor finds systolic and diastolic arterial pressure for each beat from the engine's own observations, and shows them as sourced.

Five of the monitor's seven vitals read "no source". Two of them need no new physiology. The body already computes arterial pressure through the beat, and the recorded run's lens averages it over one second (`arena_lens` in `crates/ng-validate/src/slice.rs`), which leaves only the mean. [Native-contract 30](../../native-contract/issues/30-streaming-host.md) decides a bedside lens that reads arterial pressure at the output grid without averaging. A recorded run read through that lens is enough here, so this ticket does not need the live stream.

- [x] A recorded run through the bedside lens is committed under `clinical-workspace/capture/`, and its hashes match its `summary.txt`, as the first capture's do
- [x] The monitor finds each beat's highest and lowest arterial pressure from that channel alone, as a bedside monitor does, and gives them out as systolic and diastolic beside the mean. It reads nothing but the observer's rows
- [x] A test holds the values to the channel: on a fixture with a known wave, the monitor's systolic, diastolic and mean are the wave's own
- [x] Before the first whole beat, and across a gap in the channel, the monitor shows no number and says why
- [x] The monitor's channel statement marks both vitals sourced, the flowsheet shows them, and SpO2, respiratory rate and temperature still read "no source"
- [x] The pressure unit is the one [native-contract 29](../../native-contract/issues/29-pressure-unit.md) states. Until it lands, the monitor says it assumes mmHg
- [x] The `verify-clinical-workspace` walk checks both tiles against the capture

**Non-goals:** a waveform on the screen; a cuff; any other vital; the live stream.

## Answer

**Bedside capture and canonical lens metadata (`clinical-workspace/capture/c273a94e/`, `clinical-workspace/src/run.ts`).** Committed the 10-minute synthetic run `c273a94eb528841f1d45051f8a81dbfcf5292db015a8d5f32e630f88436e9f30` generated with `gp-driver run --lens bedside` (`nightingale#276`, 10 ms period, 120,002 observation rows across heart rate in `1/s` and systemic arterial pressure in `mmHg`, all four committed file hashes checked against `summary.txt` in `test/run.test.ts`). `decodeRun` parses and strictly validates `lens.json` canonical units, statistics (`sample` vs `time_mean`) and channel alignment against `catalogue.txt` and `summary.txt`, while keeping arena-lens captures (`307caf19`) decoding cleanly without `lens.json`.

**Beat delineation and monitor wiring (`clinical-workspace/src/monitor/arterial.ts`, `clinical-workspace/src/monitor/monitor.ts`, `clinical-workspace/src/pages/monitor.ts`, `clinical-workspace/scripts/service.ts`).** `arterial.ts` implements a pure, constant-memory streaming hysteresis beat delineator that reads only arterial pressure observer rows and produces each complete beat's systolic maximum, diastolic minimum and time-weighted trapezoidal mean. Benchmarked against `beats.npy` on all 805 beats of `c273a94e` (805/805 matched; 0.000 mmHg systolic max error; 0.095 mmHg diastolic RMS; 0.091 mmHg mean RMS against the continuous engine integral; zero late-join drift across posture changes) and verified in `test/arterial.test.ts` and `test/monitor.test.ts` across analytic sine waves (35 to 180 /min), pronounced dicrotic notches, low and collapsing pulse pressures, flatlines, startup before beat 1 (`waiting for a whole beat`) and channel interruptions (`invalid signal`, `not collected`, `pending`, `signal interrupted`, `waiting for a whole beat after interruption`). `monitor.ts` reads `mmHg` directly from `lens.json` (stating `Pressure unit assumed mmHg.` only on legacy captures without `lens.json`, and treating unsupported units as `no source`), marks `HR`, `ABP sys`, `ABP dia` and `ABP mean` as `sourced` while keeping `SpO2`, `RR` and `Temp` as `no source`, and emits 1 Hz device readings cleanly through the chart, flowsheet and text tree (`test/tree.test.ts`).

**Verification (`.agents/skills/verify-clinical-workspace/`).** Updated `walk.sh`, `SKILL.md`, `features/monitor.md` and `features/flowsheet.md` to drive `capture/c273a94e/`, check `HR`, `ABP sys`, `ABP dia` and `ABP mean` tiles in one frame against `arterialAt` and the observer's rows, confirm `SpO2`, `RR` and `Temp` say `no source`, verify all four monitor rows on the flowsheet, and round-trip all four vital folders through `tree/`. Live walk passed (`73 PASS`, `0 FAIL`, `~/lanes/logs/cw-03/walk/walk.txt`, sha256 `6ea1e10f61e5b88a7b4f406fb9311a13972a7e3816489d4c3bd281bce74c7bab`; `chart-tree.json`, sha256 `8e21ac8f7cdd1fbc278ef943668e7caf2870fbb6b3cecaddc0d46568ccb1a3b9`; `npm test`: `103/103` passed).
