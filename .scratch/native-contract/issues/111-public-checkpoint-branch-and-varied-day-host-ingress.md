# 111: Public cross-process checkpoint branching and varied-day host ingress

From: [foundation 07](../../foundation/issues/07-contract.md) (Comments on `Checkpoint` and `Session::resume`), [generative-physiology 14](../../generative-physiology/issues/14-first-experiment-on-the-whole-body.md) (needs 1 and 2), and [generative-physiology 18](../../generative-physiology/issues/18-teacher-library-and-start-proposals.md)

Spec: [solver contract](../../../docs/architecture/solver-contract.md) (sections 3 and 4, `Checkpoint`, `Branch`, waiting inputs on rewind), `crates/ng-contract/src/packet.rs`, `crates/ng-record/src/session.rs`, and `crates/ng-validate/src/body/`

Type: task

Status: open

Blocked by: `.scratch/body/issues/24-the-synthetic-day.md`

Blocks: [generative-physiology 18](../../generative-physiology/issues/18-teacher-library-and-start-proposals.md), [generative-physiology 20](../../generative-physiology/issues/20-whole-body-belief-headroom-and-metamer-study.md)

**Why.** [Foundation 07](../../foundation/issues/07-contract.md) holds fifteen contract follow-ups that remain parked outside the `body 28` milestone graph, while parallel whole-body teacher runs and paired challenge branches (`gp-driver` across worker processes) need two narrow public host doors that today are private or same-process only:

1. **Cross-process branch and resume identity.** `Session::rewind` and `Session::recover` take a `BranchId` (`crates/ng-record/src/session.rs`, lines 174 and 219) and require a live parent `Session` in the same process (`!Send`). `Session::resume` works across processes (line 132), yet requires a `RunIdentity` whose `PacketHash::of_digest` constructor is `pub(crate)` (`crates/ng-contract/src/packet.rs`, line 52), forcing an external worker that did not run admission to slice private `ImageParts` bytes out of the checkpoint.
2. **Public whole-body varied packets and post-checkpoint day events.** `gp-driver` sits outside the workspace crates and uses public APIs only. Whole-body sensitivity waves and paired challenge branches need public ingress in `ng-validate` to build synthetic whole-body packets with varied parameter values and host-scheduled day events (meals, drinks, posture, sleep, room conditions), including runs that enqueue day deliveries through the host port after a checkpoint so a paired counterfactual branch can omit or shift a meal or drink (`docs/architecture/solver-contract.md`, line 322).

- [ ] Expose public, type-checked cross-process branch/resume ingress from an engine-written checkpoint (opening a `BranchId` continuation or reading the checkpoint's admitted identity for `Session::resume` without private byte slicing), while documenting the host obligation to resume only checkpoints produced by an archived engine run
- [ ] Expose public whole-body fixture builders in `crates/ng-validate` for varied synthetic parameter draws and host-driven day schedules (supporting post-checkpoint port delivery so paired branches can withhold or alter future meals, drinks, or posture events)
- [ ] Prove bit-for-bit seal and end-digest equality between a cross-process resumed branch and an in-process `rewind` / fresh prefix run on synthetic fixtures, with refusal tests and `tools/gate/mutants.d/` rows
- [ ] Move no default slice or whole-body model hash, seal, or step pin
