mod archive;
mod capture;
mod lens;
mod link_file;
mod npy;
mod sidecar;
mod smoke;
mod spec;
mod stoich_rk4;
mod stream;
mod teacher;

pub use archive::{
    BranchSummary, Course, FaultKind, FaultSummary, IdentityDigests, RunState, RunSummary, SUMMARY,
    summary_value,
};
pub use capture::{
    Arrival, BeatReading, Catalogue, CatalogueError, EventIndex, Firing, SAMPLE_COLUMNS, digest_of_words,
    step_row, words,
};
pub use lens::LensChoice;
pub use link_file::LinkFile;
pub use npy::{Element, NpyWriter, Table};
pub use sidecar::{BeatEdgeState, ContinuationSidecar, SidecarError, SnapshotMeta};
pub use smoke::{SMOKE_HEAD_NS, SMOKE_PACKET, SMOKE_SEAL, SMOKE_SPEC, check_smoke};
pub use spec::{
    CAPTURE_VERSION, CoreChoice, PostureEvent, RunSpec, Setting, SpecError, SpecId, Stamp, Trunk, Variant,
    digest_of_hex, hex,
};
pub use stoich_rk4::{
    MemoryLaw, ParsedSpec, ParticleState, RateMlp, Reaction, StepperError, StoichSystem, SupportBounds,
    parse_spec_file, particle_state_bits_equal, slice_benchmark_fixture, write_rollout_tables,
};
pub use stream::{Pace, stream};
pub use teacher::{LineLink, LinkError, MemoryCap, Options, Outcome, PolicyLink, TeachError, Teacher};
