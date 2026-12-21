#[allow(dead_code)]
mod body_common;

use body_common::{MILLISECOND, SECOND, lead};
use core::fmt::Write;
use expect_test::expect;
use ng_contract::*;
use ng_record::{Running, Session, Step};
use ng_validate::*;

const LONGEST_STEP: u64 = 10 * MILLISECOND;
const ONE_HOUR: u64 = 3_600;
const BLOCK_SECONDS: u64 = 600;
const DRY_PRESSURE: f64 = 650.0;
const WATER_VOLUME: f64 = 24_000.0 / 55_508.0;
const SATURATED_VAPOUR_SHARE: f64 = (700.0 - DRY_PRESSURE) / DRY_PRESSURE;

const BREATHING_BOOKS: [Book; 7] = [
    Book::Energy,
    Book::Element(Element::Carbon),
    Book::Element(Element::Oxygen),
    Book::Element(Element::Hydrogen),
    Book::Of(Species::NitrogenGas),
    Book::Of(Species::Water),
    Book::Of(Species::Vasopressin),
];

fn smaller(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

fn larger(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

fn row_id(body: &CompiledBody, kind: RowKind) -> RowId {
    body.rows()
        .iter()
        .find(|row| row.kind() == kind)
        .unwrap_or_else(|| panic!("missing row {kind:?}"))
        .id()
}

fn named(body: &CompiledBody, owner: &'static str, local: &'static str) -> RowId {
    body.rows()
        .iter()
        .find(|row| match row.kind() {
            RowKind::Memory(slot) | RowKind::Algebraic(slot) => {
                slot.law.owner == owner && slot.law.local == local
            }
            _ => false,
        })
        .unwrap_or_else(|| panic!("missing row {owner}:{local}"))
        .id()
}

fn lung_gas(body: &CompiledBody, species: Species) -> RowId {
    let origin = || Measure::new(0.0).expect("finite");
    let lung = AnatomyBuilder::new()
        .site::<CapillaryBed>("pulmonary bed", Position::new(origin(), origin(), origin()))
        .id();
    row_id(
        body,
        RowKind::Amount {
            site: lung,
            species,
            space: Space::Gas,
        },
    )
}

struct EdgeSample {
    period: f64,
    scale: f64,
    peak: f64,
    vent_scale: f64,
    alveolar_co2: f64,
    alveolar_o2: f64,
    wet_share: f64,
}

struct WindowStats {
    breaths: usize,
    period_sum: f64,
    period_min: f64,
    period_max: f64,
    scale_sum: f64,
    scale_min: f64,
    scale_max: f64,
    peak_sum: f64,
    peak_min: f64,
    peak_max: f64,
    vent_scale_sum: f64,
    alveolar_co2_sum: f64,
    alveolar_o2_sum: f64,
    wet_share_sum: f64,
    alveolar_co2_ref: f64,
    last_alveolar_co2: f64,
    book_ref: Vec<f64>,
    book_last: Vec<f64>,
    book_worst: [f64; 7],
}

impl WindowStats {
    fn new(alveolar_co2_ref: f64, book_ref: Vec<f64>) -> Self {
        let book_last = book_ref.clone();
        Self {
            breaths: 0,
            period_sum: 0.0,
            period_min: f64::INFINITY,
            period_max: f64::NEG_INFINITY,
            scale_sum: 0.0,
            scale_min: f64::INFINITY,
            scale_max: f64::NEG_INFINITY,
            peak_sum: 0.0,
            peak_min: f64::INFINITY,
            peak_max: f64::NEG_INFINITY,
            vent_scale_sum: 0.0,
            alveolar_co2_sum: 0.0,
            alveolar_o2_sum: 0.0,
            wet_share_sum: 0.0,
            alveolar_co2_ref,
            last_alveolar_co2: alveolar_co2_ref,
            book_ref,
            book_last,
            book_worst: [0.0; 7],
        }
    }

    fn reset_from_last(&mut self) {
        let alveolar_co2_ref = self.last_alveolar_co2;
        let book_ref = self.book_last.clone();
        *self = Self::new(alveolar_co2_ref, book_ref);
    }

    fn record_edge(&mut self, sample: EdgeSample, inventories: &[f64], combo_books: &[usize]) {
        self.breaths += 1;
        self.period_sum += sample.period;
        self.period_min = smaller(self.period_min, sample.period);
        self.period_max = larger(self.period_max, sample.period);
        self.scale_sum += sample.scale;
        self.scale_min = smaller(self.scale_min, sample.scale);
        self.scale_max = larger(self.scale_max, sample.scale);
        self.peak_sum += sample.peak;
        self.peak_min = smaller(self.peak_min, sample.peak);
        self.peak_max = larger(self.peak_max, sample.peak);
        self.vent_scale_sum += sample.vent_scale;
        self.alveolar_co2_sum += sample.alveolar_co2;
        self.alveolar_o2_sum += sample.alveolar_o2;
        self.wet_share_sum += sample.wet_share;
        self.last_alveolar_co2 = sample.alveolar_co2;
        for (i, &bi) in combo_books.iter().enumerate() {
            let delta = (inventories[i] - self.book_ref[i]).abs();
            self.book_worst[bi] = larger(self.book_worst[bi], delta);
        }
        self.book_last.clear();
        self.book_last.extend_from_slice(inventories);
    }

    fn write_to(&self, out: &mut String, label: &str) {
        if self.breaths == 0 {
            writeln!(out, "{label}: 0 breaths").expect("a string takes it");
            return;
        }
        let n = self.breaths as f64;
        writeln!(
            out,
            "{label}: breaths={} period={:.4} ({:.4}..{:.4}) scale={:.6} ({:.6}..{:.6}) peak={:.6} ({:.6}..{:.6}) vent_scale={:.6} alveolar_co2={:.4} ({:+.4}) alveolar_o2={:.4} h2o_sat={:.6}",
            self.breaths,
            self.period_sum / n,
            self.period_min,
            self.period_max,
            self.scale_sum / n,
            self.scale_min,
            self.scale_max,
            self.peak_sum / n,
            self.peak_min,
            self.peak_max,
            self.vent_scale_sum / n,
            self.alveolar_co2_sum / n,
            self.last_alveolar_co2 - self.alveolar_co2_ref,
            self.alveolar_o2_sum / n,
            self.wet_share_sum / n,
        )
        .expect("a string takes it");
        writeln!(
            out,
            "  books max |delta| over all edges: Energy={:.4e} C={:.4e} O={:.4e} H={:.4e} N2={:.4e} H2O={:.4e} AVP={:.4e}",
            self.book_worst[0],
            self.book_worst[1],
            self.book_worst[2],
            self.book_worst[3],
            self.book_worst[4],
            self.book_worst[5],
            self.book_worst[6],
        )
        .expect("a string takes it");
    }
}

fn step_once<'s>(session: Session<'s, Running>, refused: &mut u64) -> Session<'s, Running> {
    let mut attempt = session.step();
    loop {
        match attempt {
            Step::Accepted(next, _) => return next,
            Step::Refused(retrying) => {
                *refused += 1;
                attempt = retrying.retry();
            }
            Step::Faulted(faulted) => panic!("solver faulted: {:?}", faulted.fault()),
        }
    }
}

#[test]
#[ignore = "one-hour pass of the whole body: a job's evidence, not the merge proof's"]
fn the_whole_body_holds_its_breathing_books_over_one_hour() {
    let body = whole_body().expect("compiled");
    let core = ng_solver::Core::new(LONGEST_STEP);
    let packet = body_packet(&body).expect("a packet");
    let lens = body_lens(&body).expect("a lens");
    let port = BoundaryPort::new(WholeBody::anchored(anchor_moment())).expect("awake");
    let (system, workspace) = solve_fixture(&body, packet, port, &lens, anchor_moment())
        .unwrap_or_else(|refused| panic!("admission refused: {refused:?}"));
    let history = MethodHistory::new(core.resolution().policy(), anchor_moment(), Vec::new());
    let initial = system
        .admit(workspace, history)
        .unwrap_or_else(|refused| panic!("admission refused: {refused:?}"));
    let identity = RunIdentity::new(
        body.model_hash(),
        initial.packet_hash(),
        arena_seed(),
        core.resolution(),
    );
    let mut session = Session::admit(&body, &core, initial, identity, &KeepsNothing).expect("admitted");

    let phase_row = named(&body, "NS", "breath phase");
    let scale_row = named(&body, "NS", "drive scale");
    let peak_row = named(&body, "NS", "latched drive peak");
    let vent_scale_row = named(&body, "NS", "ventilation_scale");
    let lung = [Species::Oxygen, Species::CarbonDioxide, Species::NitrogenGas]
        .map(|species| lung_gas(&body, species));
    let lung_water_row = lung_gas(&body, Species::Water);

    let mut tracked_combos: Vec<(usize, Vec<(RowId, i64)>)> = Vec::new();
    for combination in body.conserved_basis().combinations() {
        if let Some(bi) = BREATHING_BOOKS.iter().position(|&b| b == combination.book()) {
            tracked_combos.push((bi, combination.terms().to_vec()));
        }
    }
    let combo_books: Vec<usize> = tracked_combos.iter().map(|(bi, _)| *bi).collect();
    let mut inventories = vec![0.0; tracked_combos.len()];
    let mut edge_inventories: Vec<(f64, Vec<f64>)> = Vec::new();

    let anchor = anchor_moment().nanoseconds();
    let end = anchor + ONE_HOUR * SECOND;
    let mut prev_phase = lead(session.record().accepted().value(phase_row));
    let mut last_edge_ns: Option<u64> = None;
    let mut block_end = BLOCK_SECONDS;
    let mut stats: Option<WindowStats> = None;
    let mut total_breaths = 0usize;
    let mut refused = 0u64;
    let mut global_alveolar_co2 = (f64::INFINITY, f64::NEG_INFINITY);
    let mut global_scale = (f64::INFINITY, f64::NEG_INFINITY);
    let mut global_period = (f64::INFINITY, f64::NEG_INFINITY);
    let mut report = String::new();

    while session.record().accepted().time().nanoseconds() < end {
        session = step_once(session, &mut refused);
        let view = session.record().accepted();
        let now_ns = view.time().nanoseconds();
        let elapsed_s = (now_ns - anchor) as f64 / SECOND as f64;
        let phase = lead(view.value(phase_row));
        if phase < prev_phase {
            let [o2, co2, n2] = lung.map(|r| lead(view.value(r)));
            let dry = o2 + co2 + n2;
            let water = lead(view.value(lung_water_row));
            let alveolar_o2 = DRY_PRESSURE * o2 / dry;
            let alveolar_co2 = DRY_PRESSURE * co2 / dry;
            let wet_share = (WATER_VOLUME * water / dry) / SATURATED_VAPOUR_SHARE;
            let scale = lead(view.value(scale_row));
            let peak = lead(view.value(peak_row));
            let vent_scale = lead(view.value(vent_scale_row));
            assert!(
                dry.is_finite() && dry > 0.0 && water.is_finite() && water > 0.0,
                "invalid lung gas at {elapsed_s:.3} s: dry={dry}, water={water}\n{report}"
            );
            assert!(
                scale.is_finite() && (0.5..=1.5).contains(&scale),
                "drive scale out of bounds at {elapsed_s:.3} s: {scale}\n{report}"
            );
            assert!(
                peak.is_finite() && peak > 0.0,
                "latched drive peak invalid at {elapsed_s:.3} s: {peak}\n{report}"
            );
            assert!(
                alveolar_co2.is_finite() && (15.0..=50.0).contains(&alveolar_co2),
                "alveolar CO2 out of bounds at {elapsed_s:.3} s: {alveolar_co2}\n{report}"
            );
            for (slot, (_, terms)) in inventories.iter_mut().zip(&tracked_combos) {
                let value: f64 = terms
                    .iter()
                    .map(|(row, coeff)| *coeff as f64 * lead(view.value(*row)))
                    .sum();
                assert!(
                    value.is_finite(),
                    "non-finite conserved quantity at {elapsed_s:.3} s\n{report}"
                );
                *slot = value;
            }
            edge_inventories.push((elapsed_s, inventories.clone()));
            global_alveolar_co2 = (
                smaller(global_alveolar_co2.0, alveolar_co2),
                larger(global_alveolar_co2.1, alveolar_co2),
            );
            global_scale = (smaller(global_scale.0, scale), larger(global_scale.1, scale));

            if let Some(prev_edge) = last_edge_ns {
                let period = (now_ns - prev_edge) as f64 / SECOND as f64;
                assert!(
                    period.is_finite() && (3.5..=6.5).contains(&period),
                    "breath period out of bounds at {elapsed_s:.3} s: {period}\n{report}"
                );
                global_period = (smaller(global_period.0, period), larger(global_period.1, period));
                stats.as_mut().expect("initialized at first edge").record_edge(
                    EdgeSample {
                        period,
                        scale,
                        peak,
                        vent_scale,
                        alveolar_co2,
                        alveolar_o2,
                        wet_share,
                    },
                    &inventories,
                    &combo_books,
                );
                total_breaths += 1;
            } else {
                stats = Some(WindowStats::new(alveolar_co2, inventories.clone()));
            }
            last_edge_ns = Some(now_ns);
        }
        prev_phase = phase;

        if now_ns >= anchor + block_end * SECOND {
            if let Some(window) = stats.as_mut() {
                window.write_to(
                    &mut report,
                    &format!("{:4}..{:4} s", block_end - BLOCK_SECONDS, block_end),
                );
                window.reset_from_last();
            }
            block_end += BLOCK_SECONDS;
        }
    }

    if let Some(window) = stats.as_ref()
        && window.breaths > 0
    {
        window.write_to(
            &mut report,
            &format!("{:4}..{:4} s", block_end - BLOCK_SECONDS, ONE_HOUR),
        );
    }
    assert_eq!(
        edge_inventories.len(),
        total_breaths + 1,
        "every breath edge must retain its inventory snapshot"
    );
    writeln!(
        report,
        "SUMMARY: accepted={} refused={refused} breaths={total_breaths} edges_kept={} combos={} period={:.4}..{:.4} s scale={:.6}..{:.6} alveolar_co2={:.4}..{:.4}",
        session.record().revision(),
        edge_inventories.len(),
        tracked_combos.len(),
        global_period.0,
        global_period.1,
        global_scale.0,
        global_scale.1,
        global_alveolar_co2.0,
        global_alveolar_co2.1,
    )
    .expect("a string takes it");
    assert!(
        total_breaths >= 650,
        "too few breaths in one hour: {total_breaths}\n{report}"
    );
    expect![[r#"
           0.. 600 s: breaths=118 period=5.0000 (5.0000..5.0001) scale=1.006077 (0.996208..1.010003) peak=1.006077 (0.996208..1.010003) vent_scale=1.006061 alveolar_co2=29.8120 (+0.3126) alveolar_o2=98.5005 h2o_sat=1.002568
          books max |delta| over all edges: Energy=2.2336e7 C=2.8871e2 O=3.1567e2 H=3.1047e0 N2=7.2262e1 H2O=1.2273e0 AVP=9.4607e-1
         600..1200 s: breaths=120 period=5.0000 (5.0000..5.0001) scale=1.009397 (1.005944..1.012754) peak=1.009397 (1.005944..1.012754) vent_scale=1.009339 alveolar_co2=29.8841 (-0.0206) alveolar_o2=98.3563 h2o_sat=1.002474
          books max |delta| over all edges: Energy=1.6961e6 C=1.2015e2 O=2.9689e2 H=8.8019e0 N2=1.1955e1 H2O=1.4786e-1 AVP=1.4285e0
        1200..1800 s: breaths=120 period=5.0000 (5.0000..5.0001) scale=1.011631 (1.007085..1.014788) peak=1.011631 (1.007085..1.014788) vent_scale=1.011679 alveolar_co2=29.8213 (+0.0055) alveolar_o2=98.6887 h2o_sat=1.002501
          books max |delta| over all edges: Energy=2.5116e6 C=4.8836e1 O=7.9356e1 H=7.9345e0 N2=1.5973e1 H2O=2.0795e-1 AVP=1.3189e0
        1800..2400 s: breaths=120 period=5.0000 (5.0000..5.0001) scale=1.009508 (1.007028..1.012849) peak=1.009508 (1.007028..1.012849) vent_scale=1.009459 alveolar_co2=29.8944 (+0.0159) alveolar_o2=98.3565 h2o_sat=1.002516
          books max |delta| over all edges: Energy=1.5228e7 C=8.3979e1 O=1.9621e2 H=1.0100e1 N2=7.2641e0 H2O=8.7650e-1 AVP=2.2285e0
        2400..3000 s: breaths=120 period=5.0000 (5.0000..5.0000) scale=1.012202 (1.007473..1.015601) peak=1.012202 (1.007473..1.015601) vent_scale=1.012247 alveolar_co2=29.8347 (-0.0033) alveolar_o2=98.6837 h2o_sat=1.002501
          books max |delta| over all edges: Energy=1.3171e7 C=7.4904e1 O=1.3104e2 H=9.1982e0 N2=1.9145e1 H2O=5.9815e-1 AVP=1.3997e0
        3000..3600 s: breaths=120 period=5.0000 (5.0000..5.0000) scale=1.010689 (1.007480..1.014338) peak=1.010689 (1.007480..1.014338) vent_scale=1.010632 alveolar_co2=29.8924 (-0.0203) alveolar_o2=98.4167 h2o_sat=1.002495
          books max |delta| over all edges: Energy=1.3811e7 C=5.1079e1 O=1.2335e2 H=8.0978e0 N2=7.1045e0 H2O=8.1573e-1 AVP=2.1713e0
        SUMMARY: accepted=699528 refused=41047 breaths=718 edges_kept=719 combos=19 period=5.0000..5.0001 s scale=0.996208..1.015601 alveolar_co2=29.5656..29.9082
    "#]].assert_eq(&report);
}
