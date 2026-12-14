use crate::lens::{arterial_pressure, heart_rate, observation_words, site};
use crate::npy::{NpyWriter, Table};
use crate::sidecar::{BeatEdgeState, ContinuationSidecar, SnapshotMeta};
use crate::spec::{PostureEvent, RunSpec, Stamp, hex};
use core::fmt::{self, Write};
use ng_contract::{
    AcceptedStateView, Book, CapillaryBed, Column, ColumnId, Compensated, CompiledBody, Context, Digest,
    InputId, LawName, ObservationLens, QuantityId, Row, RowId, RowKind, SimTime, Slot, Species, Target,
    ValueName, ValueRecord, VesselSegment,
};
use ng_observe::{Observation, Observer};
use ng_record::{Checkpoint, Curve, Running, Session, StepReceipt};
use ng_validate::anchor_moment;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

pub const STEP_COLUMNS: usize = 7;
pub const SAMPLE_COLUMNS: usize = 4;
const BEAT_COLUMNS: usize = 7;
const LENS_COLUMNS: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogueError {
    /// No instance targets this column, so no public item gives its id (`ColumnId::at` is crate-private).
    UnreadColumn {
        index: usize,
    },
    DuplicateName(String),
    Missing(&'static str),
}
impl fmt::Display for CatalogueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnreadColumn { index } => write!(f, "column {index} has no instance target"),
            Self::DuplicateName(name) => write!(f, "two entries named {name}"),
            Self::Missing(what) => write!(f, "the body has no {what}"),
        }
    }
}

fn place(context: Context) -> String {
    match context {
        Context::Body => "body".to_string(),
        Context::Site(site) => site.key().to_string(),
        Context::Edge { from, to } => format!("{}>{}", from.key(), to.key()),
    }
}

fn row_name(kind: RowKind) -> String {
    match kind {
        RowKind::Amount { site, space, species } => format!("amount/{}/{space:?}/{species:?}", site.key()),
        RowKind::Memory(slot) => slot_name("memory", slot),
        RowKind::Algebraic(slot) => slot_name("algebraic", slot),
    }
}

pub(crate) fn quoted(value: &str) -> String {
    let mut text = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' | '\\' => {
                text.push('\\');
                text.push(ch);
            }
            '\0'..='\u{1f}' => write!(text, "\\u{:04x}", u32::from(ch)).unwrap(),
            _ => text.push(ch),
        }
    }
    text.push('"');
    text
}

pub(crate) fn lens_metadata_fields(body: &CompiledBody, spec: &RunSpec, lens: &ObservationLens) -> String {
    let channels: Vec<_> = lens
        .channels()
        .iter()
        .enumerate()
        .map(|(index, channel)| {
            let row = quoted(&row_name(body.rows()[channel.row().index()].kind()));
            let method = quoted(channel.method());
            let unit = channel
                .unit()
                .map_or_else(|| "null".to_owned(), |unit| quoted(unit.symbol()));
            let window = channel.window_ns();
            let statistic = match (channel.integrated(), channel.window()) {
                (true, _) => "time_mean",
                (false, 1) => "sample",
                (false, _) => "sample_mean",
            };
            format!(
                r#"{{"channel":{index},"row":{row},"method":{method},"unit":{unit},"window_ns":"{window}","statistic":"{statistic}"}}"#
            )
        })
        .collect();
    format!(
        r#""version":1,"spec_id":"{}","lens":"{}","period_ns":"{}","channels":[{}]"#,
        spec.id(),
        spec.lens().name(),
        lens.period_ns(),
        channels.join(",")
    )
}

fn slot_name(kind: &str, Slot { law, at }: Slot) -> String {
    format!("{kind}/{}/{}/{}", law.owner, law.local, place(at))
}

fn book_name(book: Book) -> String {
    match book {
        Book::Of(species) => format!("{species:?}"),
        Book::Charge => "Charge".to_string(),
        Book::Element(element) => format!("{element:?}Atoms"),
        Book::Energy => "EnergyWithFuel".to_string(),
    }
}

fn column_name(body: &CompiledBody, column: &Column) -> String {
    let species = (column.terms().first()).and_then(|&(row, _)| match body.rows()[row.index()].kind() {
        RowKind::Amount { species, .. } => Some(format!("{species:?}")),
        RowKind::Memory(_) | RowKind::Algebraic(_) => None,
    });
    let LawName { owner, local } = column.origin();
    let exterior = column.receipt().map_or("inside", |receipt| receipt.boundary());
    format!(
        "{owner}/{local}/{}/{}/{exterior}",
        place(column.context()),
        species.as_deref().unwrap_or("none")
    )
}

fn distinct(names: &[String]) -> Result<(), CatalogueError> {
    let mut seen = BTreeSet::new();
    match names.iter().find(|name| !seen.insert(name.as_str())) {
        Some(name) => Err(CatalogueError::DuplicateName(name.clone())),
        None => Ok(()),
    }
}

pub struct Catalogue {
    rows: Vec<String>,
    columns: Vec<String>,
    row_ids: Vec<RowId>,
    column_ids: Vec<ColumnId>,
    quantities: Vec<QuantityId>,
    phase: RowId,
    heart_rate: RowId,
    pressure: RowId,
    filtration: RowId,
    traffic: RowId,
    aortic_water: ColumnId,
}
impl Catalogue {
    pub fn of(body: &CompiledBody) -> Result<Self, CatalogueError> {
        let mut column_ids: Vec<ColumnId> = (body.instances().iter())
            .filter_map(|instance| match instance.target() {
                Target::Column(column) => Some(column),
                Target::Row(_) => None,
            })
            .collect();
        column_ids.sort();
        column_ids.dedup();
        let unread =
            (0..body.columns().len()).find(|&at| column_ids.get(at).map(|id| id.index()) != Some(at));
        if let Some(index) = unread {
            return Err(CatalogueError::UnreadColumn { index });
        }
        let rows: Vec<String> = body.rows().iter().map(|row| row_name(row.kind())).collect();
        let columns: Vec<String> = (column_ids.iter())
            .map(|id| column_name(body, &body.columns()[id.index()]))
            .collect();
        distinct(&rows)?;
        distinct(&columns)?;
        let find = |kind: RowKind, what: &'static str| {
            (body.rows().iter())
                .find(|row| row.kind() == kind)
                .map(Row::id)
                .ok_or(CatalogueError::Missing(what))
        };
        let slot = |owner, local, at| Slot {
            law: LawName { owner, local },
            at,
        };
        let arteries = site::<VesselSegment>("systemic arteries");
        let glomerulus = Context::Edge {
            from: site::<CapillaryBed>("glomerular bed"),
            to: site::<VesselSegment>("renal tubule"),
        };
        let aortic = Context::Edge {
            from: site::<VesselSegment>("left ventricle"),
            to: arteries,
        };
        let valves = LawName {
            owner: "CV",
            local: "valves",
        };
        let water = |row: RowId| {
            matches!(
                body.rows()[row.index()].kind(),
                RowKind::Amount {
                    species: Species::Water,
                    ..
                }
            )
        };
        let aortic_water = (column_ids.iter().copied())
            .find(|id| {
                let column = &body.columns()[id.index()];
                let terms = column.terms();
                column.origin() == valves
                    && column.context() == aortic
                    && !terms.is_empty()
                    && terms.iter().all(|&(row, _)| water(row))
            })
            .ok_or(CatalogueError::Missing("aortic valve water column"))?;
        Ok(Self {
            phase: find(
                RowKind::Memory(slot("CV", "phase", Context::Body)),
                "CV phase row",
            )?,
            heart_rate: find(heart_rate(), "CV rate row")?,
            pressure: find(arterial_pressure(), "CV arterial pressure row")?,
            filtration: find(
                RowKind::Algebraic(slot("RN", "filtration", glomerulus)),
                "RN filtration row",
            )?,
            traffic: find(
                RowKind::Algebraic(slot("NS", "sympathetic traffic", Context::Body)),
                "NS sympathetic traffic row",
            )?,
            aortic_water,
            rows,
            columns,
            row_ids: body.rows().iter().map(Row::id).collect(),
            column_ids,
            quantities: body.conserved_basis().ids().collect(),
        })
    }
    pub fn rows(&self) -> &[String] {
        &self.rows
    }
    pub fn columns(&self) -> &[String] {
        &self.columns
    }
    pub fn column_ids(&self) -> &[ColumnId] {
        &self.column_ids
    }
    pub fn quantities(&self) -> &[QuantityId] {
        &self.quantities
    }
    pub fn phase(&self) -> RowId {
        self.phase
    }
    pub fn heart_rate(&self) -> RowId {
        self.heart_rate
    }
    pub fn pressure(&self) -> RowId {
        self.pressure
    }
    pub fn filtration(&self) -> RowId {
        self.filtration
    }
    pub fn aortic_water(&self) -> ColumnId {
        self.aortic_water
    }
    pub fn edge_columns(&self, modes: usize) -> usize {
        2 + modes + 4 * self.rows.len() + 4 * self.columns.len() + 6 * self.quantities.len()
    }
    pub fn text(&self, body: &CompiledBody, lens: &ObservationLens, start: &[ValueRecord]) -> String {
        let mut lines = vec![
            "gp-catalogue 1".to_string(),
            format!("model {}", hex(&body.model_hash().digest())),
        ];
        lines.extend(self.rows.iter().map(|name| format!("row {name}")));
        lines.extend(self.columns.iter().map(|name| format!("column {name}")));
        for combination in body.conserved_basis().combinations() {
            let terms: Vec<String> = (combination.terms().iter())
                .map(|&(row, weight)| format!("{}:{weight}", row.index()))
                .collect();
            lines.push(format!(
                "quantity {} {}",
                book_name(combination.book()),
                terms.join(" ")
            ));
        }
        for record in start {
            if let ValueName::Mode { variable, value } = record.name {
                lines.push(format!("mode {} {value}", slot_name("mode", variable)));
            }
        }
        for channel in lens.channels() {
            let window_ns = channel.window_ns();
            lines.push(format!("lens {} {window_ns}", self.rows[channel.row().index()]));
        }
        lines.push(format!("sampled {}", self.rows[self.traffic.index()]));
        let mut text = lines.join("\n");
        text.push('\n');
        text
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeatReading {
    pub ordinal: u64,
    pub start: SimTime,
    pub end: SimTime,
    pub heart_rate_per_s: f64,
    pub arterial_pressure: f64,
    pub stroke: f64,
    pub filtration: f64,
}
impl BeatReading {
    fn between(ordinal: u64, start: &Edge, end: &Edge) -> Self {
        let length = (end.at.nanoseconds() - start.at.nanoseconds()) as f64;
        let mean = |total: Compensated, before: Compensated| leading(total.minus(before)) / length;
        Self {
            ordinal,
            start: start.at,
            end: end.at,
            heart_rate_per_s: 1e9 / length,
            arterial_pressure: mean(end.pressure, start.pressure),
            stroke: leading(end.ejected.minus(start.ejected)),
            filtration: mean(end.filtration, start.filtration),
        }
    }
    pub fn row(&self) -> [f64; BEAT_COLUMNS] {
        let Self {
            ordinal,
            start,
            end,
            heart_rate_per_s,
            arterial_pressure,
            stroke,
            filtration,
        } = *self;
        [
            ordinal as f64,
            seconds_after_anchor(start),
            seconds_after_anchor(end),
            heart_rate_per_s,
            arterial_pressure,
            stroke,
            filtration,
        ]
    }
    pub fn json(&self, earliest: Stamp) -> String {
        let number = |value: f64| {
            if value.is_finite() {
                format!("{value}")
            } else {
                "null".to_string()
            }
        };
        format!(
            "{{\"beat\":{},\"start_s\":{},\"end_s\":{},\"heart_rate_per_s\":{},\"arterial_pressure\":{},\
             \"stroke\":{},\"filtration\":{},\"earliest_ms\":{}}}",
            self.ordinal,
            number(seconds_after_anchor(self.start)),
            number(seconds_after_anchor(self.end)),
            number(self.heart_rate_per_s),
            number(self.arterial_pressure),
            number(self.stroke),
            number(self.filtration),
            earliest.ms()
        )
    }
}

fn seconds_after_anchor(at: SimTime) -> f64 {
    (at.nanoseconds() - anchor_moment().nanoseconds()) as f64 / 1e9
}

fn leading(value: Compensated) -> f64 {
    f64::from_bits(value.bits()[0])
}

pub fn words(digest: Digest) -> [u64; 4] {
    let (chunks, _) = digest.as_bytes().as_chunks::<8>();
    core::array::from_fn(|at| u64::from_be_bytes(chunks[at]))
}

pub fn digest_of_words(words: [u64; 4]) -> Digest {
    let mut bytes = [0u8; 32];
    let (chunks, _) = bytes.as_chunks_mut::<8>();
    for (chunk, word) in chunks.iter_mut().zip(words) {
        *chunk = word.to_be_bytes();
    }
    Digest::from_bytes(bytes)
}

pub fn step_row(revision: u64, end: SimTime, refusals: u64, seal: Digest) -> [u64; STEP_COLUMNS] {
    let [first, second, third, fourth] = words(seal);
    [
        revision,
        end.nanoseconds(),
        refusals,
        first,
        second,
        third,
        fourth,
    ]
}

#[derive(Clone, Copy)]
struct Edge {
    at: SimTime,
    pressure: Compensated,
    filtration: Compensated,
    ejected: Compensated,
}

fn ejected<S>(session: &Session<'_, S>, column: ColumnId) -> Compensated {
    match session.conservation().head() {
        Some(head) => {
            let (forward, reverse) = head.exchange(column);
            let interval = head.interval();
            let at_end = |curve: Curve<'_>| curve.on(interval).and_then(|ends| ends.last().copied());
            let (forward, reverse) = (at_end(forward), at_end(reverse));
            let expected = "a segment holds its own interval";
            forward.expect(expected).minus(reverse.expect(expected))
        }
        None => Compensated::ZERO,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventIndex(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub event: EventIndex,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Firing {
    pub stream: LawName,
    pub revision: u64,
    pub at: SimTime,
}

pub struct Finished {
    pub arrivals: Vec<Arrival>,
    pub fired: Vec<Firing>,
}

pub struct Capture<'c> {
    body: &'c CompiledBody,
    catalogue: &'c Catalogue,
    edges: NpyWriter<u64>,
    beats: NpyWriter<f64>,
    steps: NpyWriter<u64>,
    samples: NpyWriter<u64>,
    applied: NpyWriter<u64>,
    lens: NpyWriter<u64>,
    integrals: Vec<Compensated>,
    phase: Compensated,
    beat_edge: Option<Edge>,
    applications: Vec<(InputId, u64)>,
    arrivals: Vec<(InputId, u64)>,
    fired: Vec<Firing>,
}
impl<'c> Capture<'c> {
    pub fn create(
        directory: &Path,
        body: &'c CompiledBody,
        catalogue: &'c Catalogue,
        start: &Session<'_, Running>,
    ) -> io::Result<Self> {
        let view = start.record().accepted();
        let width = catalogue.edge_columns(view.modes().len());
        let mut capture = Self {
            body,
            catalogue,
            edges: NpyWriter::create(&directory.join("edges.npy"), width)?,
            beats: NpyWriter::create(&directory.join("beats.npy"), BEAT_COLUMNS)?,
            steps: NpyWriter::create(&directory.join("steps.npy"), STEP_COLUMNS)?,
            samples: NpyWriter::create(&directory.join("samples.npy"), SAMPLE_COLUMNS)?,
            applied: NpyWriter::create(&directory.join("applied.npy"), 2)?,
            lens: NpyWriter::create(&directory.join("lens.npy"), LENS_COLUMNS)?,
            integrals: vec![Compensated::ZERO; catalogue.rows().len()],
            phase: view.value(catalogue.phase()),
            beat_edge: None,
            applications: Vec::new(),
            arrivals: Vec::new(),
            fired: Vec::new(),
        };
        capture.edge(start)?;
        Ok(capture)
    }
    pub fn enqueued(&mut self, id: InputId, revision: u64) {
        self.arrivals.push((id, revision));
    }
    pub fn beats(&self) -> u64 {
        self.beats.rows()
    }
    fn integrate(&mut self, view: AcceptedStateView<'_>) {
        let segment = view.last_segment();
        let step = segment.interval().expect("an accepted step has a chord");
        let length = i64::try_from(step.length_ns()).expect("a step is shorter than 2^63 ns");
        for (total, &row) in self.integrals.iter_mut().zip(self.catalogue.row_ids.iter()) {
            let ends = (segment.sample(row, step.start()), segment.sample(row, step.end()));
            let (Some(start), Some(end)) = ends else {
                unreachable!("a chord holds both of its ends");
            };
            let twice = start.plus(end).scaled(length);
            *total = total.plus(Compensated::between(Compensated::ZERO, twice, 1, 2));
        }
    }
    pub fn accepted(
        &mut self,
        session: &Session<'_, Running>,
        receipt: &StepReceipt,
        refusals: u64,
    ) -> io::Result<Option<BeatReading>> {
        let view = session.record().accepted();
        self.integrate(view);
        let row = step_row(receipt.revision(), view.time(), refusals, receipt.seal().digest());
        self.steps.push(&row)?;
        let [hi, lo] = view.value(self.catalogue.traffic).bits();
        self.samples
            .push(&[receipt.revision(), view.time().nanoseconds(), hi, lo])?;
        for &id in receipt.applied() {
            self.applications.push((id, receipt.revision()));
        }
        self.fired.extend(receipt.fired().iter().map(|fired| Firing {
            stream: fired.stream(),
            revision: receipt.revision(),
            at: fired.at(),
        }));
        let phase = view.value(self.catalogue.phase());
        let at_beat_edge = !self.phase.at_most(phase);
        self.phase = phase;
        if !at_beat_edge {
            return Ok(None);
        }
        self.edge(session)?;
        let edge = Edge {
            at: view.time(),
            pressure: self.integrals[self.catalogue.pressure().index()],
            filtration: self.integrals[self.catalogue.filtration().index()],
            ejected: ejected(session, self.catalogue.aortic_water()),
        };
        let Some(start) = self.beat_edge.replace(edge) else {
            return Ok(None);
        };
        let beat = BeatReading::between(self.beats.rows(), &start, &edge);
        self.beats.push(&beat.row())?;
        Ok(Some(beat))
    }
    pub fn observed(&mut self, observations: &[Observation]) -> io::Result<()> {
        for observation in observations {
            self.lens.push(&observation_words(observation))?;
        }
        Ok(())
    }
    pub fn end<S>(&mut self, session: &Session<'_, S>) -> io::Result<()> {
        self.edge(session)
    }
    pub fn finish_prefix(self) -> io::Result<()> {
        self.edges.finish()?;
        self.beats.finish()?;
        self.steps.finish()?;
        self.samples.finish()?;
        self.applied.finish()?;
        self.lens.finish()?;
        Ok(())
    }
    pub fn snapshot(
        &self,
        session: &Session<'_, Running>,
        checkpoint: &Checkpoint,
        meta: SnapshotMeta<'_>,
        observer: Option<&Observer<'_>>,
    ) -> io::Result<ContinuationSidecar> {
        let positions: BTreeMap<InputId, usize> = (meta.prefix_events.iter().enumerate())
            .map(|(at, event)| (event.id(), at))
            .collect();
        let map_ids = |items: &[(InputId, u64)]| -> io::Result<Vec<(usize, u64)>> {
            items
                .iter()
                .map(|&(id, rev)| {
                    let pos = positions
                        .get(&id)
                        .copied()
                        .ok_or_else(|| io::Error::other("a prefix event is missing from sidecar"))?;
                    Ok((pos, rev))
                })
                .collect()
        };
        let record = session.record();
        Ok(ContinuationSidecar {
            checkpoint_sha256: Digest::of_canonical(checkpoint.as_bytes()),
            identity: meta.identity,
            lens: meta.lens,
            requested_at: meta.requested_at,
            source_commit: meta.source_commit.to_string(),
            first_seal: meta.first_seal,
            revision: record.revision(),
            at: record.accepted().time(),
            seal: record.seal().digest(),
            refusals: meta.refusals,
            beats_written: self.beats.rows(),
            phase: self.phase,
            beat_edge: self.beat_edge.map(|edge| BeatEdgeState {
                at: edge.at,
                pressure: edge.pressure,
                filtration: edge.filtration,
                ejected: edge.ejected,
            }),
            integrals: self.integrals.clone(),
            applications: map_ids(&self.applications)?,
            arrivals: map_ids(&self.arrivals)?,
            fired: self.fired.clone(),
            prefix_events: meta.prefix_events.to_vec(),
            prefix_file_digests: meta.prefix_file_digests.to_vec(),
            observer: observer.map(|obs| obs.checkpoint().as_bytes().to_vec()),
        })
    }
    pub fn resume_from_bundle(
        directory: &Path,
        bundle_dir: &Path,
        body: &'c CompiledBody,
        catalogue: &'c Catalogue,
        sidecar: &ContinuationSidecar,
    ) -> io::Result<Self> {
        let verify_table = |name: &str| -> io::Result<()> {
            let expected = sidecar
                .prefix_file_digests
                .iter()
                .find(|(entry, _)| entry == name)
                .map(|(_, digest)| *digest)
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, format!("missing digest for {name}"))
                })?;
            let actual = Digest::of_canonical(&std::fs::read(bundle_dir.join(name))?);
            if actual != expected {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{name} SHA-256 disagrees with continuation sidecar (L1)"),
                ));
            }
            Ok(())
        };
        for name in ["edges.npy", "beats.npy", "steps.npy", "samples.npy", "lens.npy"] {
            verify_table(name)?;
        }
        let copy_u64 = |name: &str, width: usize| -> io::Result<NpyWriter<u64>> {
            let mut writer = NpyWriter::create(&directory.join(name), width)?;
            let table = Table::<u64>::read(&bundle_dir.join(name))?;
            if table.columns() != width {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{name} has {} columns, expected {width}", table.columns()),
                ));
            }
            for row in table.iter() {
                writer.push(row)?;
            }
            Ok(writer)
        };
        let copy_f64 = |name: &str, width: usize| -> io::Result<NpyWriter<f64>> {
            let mut writer = NpyWriter::create(&directory.join(name), width)?;
            let table = Table::<f64>::read(&bundle_dir.join(name))?;
            if table.columns() != width {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{name} has {} columns, expected {width}", table.columns()),
                ));
            }
            for row in table.iter() {
                writer.push(row)?;
            }
            Ok(writer)
        };
        let prefix_edges = Table::<u64>::read(&bundle_dir.join("edges.npy"))?;
        if prefix_edges.columns() < catalogue.edge_columns(0) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "edges.npy too narrow"));
        }
        let edges_width = prefix_edges.columns();
        let edges = copy_u64("edges.npy", edges_width)?;
        let beats = copy_f64("beats.npy", BEAT_COLUMNS)?;
        if beats.rows() != sidecar.beats_written {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "bundle beats.npy row count disagrees with sidecar",
            ));
        }
        let steps = copy_u64("steps.npy", STEP_COLUMNS)?;
        let samples = copy_u64("samples.npy", SAMPLE_COLUMNS)?;
        let applied = NpyWriter::create(&directory.join("applied.npy"), 2)?;
        let lens = copy_u64("lens.npy", LENS_COLUMNS)?;
        let map_back = |items: &[(usize, u64)]| -> io::Result<Vec<(InputId, u64)>> {
            items
                .iter()
                .map(|&(idx, rev)| {
                    let event = sidecar.prefix_events.get(idx).ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidData, "sidecar event index out of range")
                    })?;
                    Ok((event.id(), rev))
                })
                .collect()
        };
        if sidecar.integrals.len() != catalogue.rows().len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "sidecar integrals length disagrees with catalogue",
            ));
        }
        Ok(Self {
            body,
            catalogue,
            edges,
            beats,
            steps,
            samples,
            applied,
            lens,
            integrals: sidecar.integrals.clone(),
            phase: sidecar.phase,
            beat_edge: sidecar.beat_edge.map(|edge| Edge {
                at: edge.at,
                pressure: edge.pressure,
                filtration: edge.filtration,
                ejected: edge.ejected,
            }),
            applications: map_back(&sidecar.applications)?,
            arrivals: map_back(&sidecar.arrivals)?,
            fired: sidecar.fired.clone(),
        })
    }
    pub fn finish(self, open_loop_events: &[PostureEvent]) -> io::Result<Finished> {
        let Self {
            edges,
            beats,
            steps,
            samples,
            mut applied,
            lens,
            applications,
            arrivals,
            fired,
            ..
        } = self;
        let positions: BTreeMap<InputId, EventIndex> = (open_loop_events.iter().enumerate())
            .map(|(at, event)| (event.id(), EventIndex(at)))
            .collect();
        for &(id, revision) in &applications {
            let index = positions.get(&id);
            let index = index.ok_or_else(|| io::Error::other("a step applied an input no spec names"))?;
            applied.push(&[index.0 as u64, revision])?;
        }
        let arrived = (arrivals.iter())
            .map(|&(id, revision)| Arrival {
                event: positions[&id],
                revision,
            })
            .collect();
        edges.finish()?;
        beats.finish()?;
        steps.finish()?;
        samples.finish()?;
        applied.finish()?;
        lens.finish()?;
        Ok(Finished {
            arrivals: arrived,
            fired,
        })
    }
    fn edge<S>(&mut self, session: &Session<'_, S>) -> io::Result<()> {
        let record = session.record();
        let view = record.accepted();
        let mut row = Vec::with_capacity(self.catalogue.edge_columns(view.modes().len()));
        row.extend([view.time().nanoseconds(), record.revision()]);
        row.extend(view.modes().iter().map(|&mode| mode as u64));
        for &id in &self.catalogue.row_ids {
            row.extend(view.value(id).bits());
        }
        for total in &self.integrals {
            row.extend(total.bits());
        }
        match session.conservation().head() {
            Some(head) => {
                let interval = head.interval();
                let at_end = |curve: Curve<'_>| {
                    let ends = curve.on(interval).and_then(|ends| ends.last().copied());
                    ends.expect("a segment holds its own interval").bits()
                };
                for &column in &self.catalogue.column_ids {
                    let (forward, reverse) = head.exchange(column);
                    row.extend(at_end(forward));
                    row.extend(at_end(reverse));
                }
                for &quantity in &self.catalogue.quantities {
                    row.extend(at_end(head.inventory(quantity)));
                    row.extend(at_end(head.inflow(quantity)));
                    row.extend(at_end(head.outflow(quantity)));
                }
            }
            None => {
                let zero = Compensated::ZERO.bits();
                for _ in &self.catalogue.column_ids {
                    row.extend(zero);
                    row.extend(zero);
                }
                for combination in self.body.conserved_basis().combinations() {
                    let inventory = (combination.terms().iter())
                        .fold(Compensated::ZERO, |sum, &(id, weight)| {
                            sum.plus(view.value(id).scaled(weight))
                        });
                    row.extend(inventory.bits());
                    row.extend(zero);
                    row.extend(zero);
                }
            }
        }
        self.edges.push(&row)
    }
}
