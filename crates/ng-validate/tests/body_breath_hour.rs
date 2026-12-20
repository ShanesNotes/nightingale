#[allow(dead_code)]
mod body_common;

use body_common::{MILLISECOND, SECOND, holds, lead};
use core::fmt::Write;
use expect_test::expect;
use ng_contract::*;
use ng_record::{Running, Session, Step};
use ng_validate::*;

const LONGEST_STEP: u64 = 10 * MILLISECOND;
const ONE_HOUR: u64 = 3_600;
const BLOCK_SECONDS: u64 = 600;
const DRY_PRESSURE: f64 = 650.0;
const WATER_VOLUME: f64 = 24_000.0;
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
    paco2: f64,
    pao2: f64,
    wet_share: f64,
}

#[derive(Default)]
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
    paco2_sum: f64,
    pao2_sum: f64,
    wet_share_sum: f64,
    first_paco2: Option<f64>,
    last_paco2: f64,
    book_start: Option<Vec<f64>>,
    book_end: Vec<f64>,
}

impl WindowStats {
    fn reset(&mut self) {
        *self = Self {
            period_min: f64::INFINITY,
            period_max: f64::NEG_INFINITY,
            scale_min: f64::INFINITY,
            scale_max: f64::NEG_INFINITY,
            peak_min: f64::INFINITY,
            peak_max: f64::NEG_INFINITY,
            ..Self::default()
        };
    }

    fn record_edge(&mut self, sample: EdgeSample, inventories: &[f64]) {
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
        self.paco2_sum += sample.paco2;
        self.pao2_sum += sample.pao2;
        self.wet_share_sum += sample.wet_share;
        if self.first_paco2.is_none() {
            self.first_paco2 = Some(sample.paco2);
        }
        self.last_paco2 = sample.paco2;
        if self.book_start.is_none() {
            self.book_start = Some(inventories.to_vec());
        }
        self.book_end.clear();
        self.book_end.extend_from_slice(inventories);
    }

    fn write_to(&self, out: &mut String, label: &str, combo_books: &[usize]) {
        if self.breaths == 0 {
            writeln!(out, "{label}: 0 breaths").expect("a string takes it");
            return;
        }
        let n = self.breaths as f64;
        let first = self.first_paco2.unwrap_or(self.last_paco2);
        let start = self.book_start.as_deref().unwrap_or(&self.book_end);
        let mut worst = [0.0f64; 7];
        for (i, &bi) in combo_books.iter().enumerate() {
            let delta = (self.book_end[i] - start[i]).abs();
            if delta > worst[bi] {
                worst[bi] = delta;
            }
        }
        writeln!(
            out,
            "{label}: breaths={} period={:.4} ({:.4}..{:.4}) scale={:.6} ({:.6}..{:.6}) peak={:.6} ({:.6}..{:.6}) vent_scale={:.6} paco2={:.4} ({:+.4}) pao2={:.4} h2o_sat={:.6}",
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
            self.paco2_sum / n,
            self.last_paco2 - first,
            self.pao2_sum / n,
            self.wet_share_sum / n,
        )
        .expect("a string takes it");
        writeln!(
            out,
            "  books worst |delta|: Energy={:.4e} C={:.4e} O={:.4e} H={:.4e} N2={:.4e} H2O={:.4e} AVP={:.4e}",
            worst[0], worst[1], worst[2], worst[3], worst[4], worst[5], worst[6],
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
        if let Some(bi) = BREATHING_BOOKS.iter().position(|&b| b == combination.book())
            && holds(
                &body,
                (combination.book(), body_common::Sits::Anywhere),
                combination.id(),
            )
        {
            tracked_combos.push((bi, combination.terms().to_vec()));
        }
    }
    let combo_books: Vec<usize> = tracked_combos.iter().map(|(bi, _)| *bi).collect();
    let mut inventories = vec![0.0; tracked_combos.len()];

    let anchor = anchor_moment().nanoseconds();
    let end = anchor + ONE_HOUR * SECOND;
    let mut prev_phase = lead(session.record().accepted().value(phase_row));
    let mut last_edge_ns: Option<u64> = None;
    let mut block_end = BLOCK_SECONDS;
    let mut stats = WindowStats::default();
    stats.reset();
    let mut total_breaths = 0usize;
    let mut refused = 0u64;
    let mut global_paco2 = (f64::INFINITY, f64::NEG_INFINITY);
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
            let pao2 = DRY_PRESSURE * o2 / dry;
            let paco2 = DRY_PRESSURE * co2 / dry;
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
                paco2.is_finite() && (15.0..=50.0).contains(&paco2),
                "alveolar PCO2 out of bounds at {elapsed_s:.3} s: {paco2}\n{report}"
            );
            global_paco2 = (smaller(global_paco2.0, paco2), larger(global_paco2.1, paco2));
            global_scale = (smaller(global_scale.0, scale), larger(global_scale.1, scale));

            if let Some(prev_edge) = last_edge_ns {
                let period = (now_ns - prev_edge) as f64 / SECOND as f64;
                assert!(
                    period.is_finite() && (3.5..=6.5).contains(&period),
                    "breath period out of bounds at {elapsed_s:.3} s: {period}\n{report}"
                );
                global_period = (smaller(global_period.0, period), larger(global_period.1, period));
                for (slot, (_, terms)) in inventories.iter_mut().zip(&tracked_combos) {
                    *slot = terms
                        .iter()
                        .map(|(row, coeff)| *coeff as f64 * lead(view.value(*row)))
                        .sum();
                }
                stats.record_edge(
                    EdgeSample {
                        period,
                        scale,
                        peak,
                        vent_scale,
                        paco2,
                        pao2,
                        wet_share,
                    },
                    &inventories,
                );
                total_breaths += 1;
            }
            last_edge_ns = Some(now_ns);
        }
        prev_phase = phase;

        if now_ns >= anchor + block_end * SECOND {
            stats.write_to(
                &mut report,
                &format!("{:4}..{:4} s", block_end - BLOCK_SECONDS, block_end),
                &combo_books,
            );
            stats.reset();
            block_end += BLOCK_SECONDS;
        }
    }

    if stats.breaths > 0 {
        stats.write_to(
            &mut report,
            &format!("{:4}..{:4} s", block_end - BLOCK_SECONDS, ONE_HOUR),
            &combo_books,
        );
    }
    writeln!(
        report,
        "SUMMARY: accepted={} refused={refused} breaths={total_breaths} period={:.4}..{:.4} s scale={:.6}..{:.6} paco2={:.4}..{:.4}",
        session.record().revision(),
        global_period.0,
        global_period.1,
        global_scale.0,
        global_scale.1,
        global_paco2.0,
        global_paco2.1,
    )
    .expect("a string takes it");
    assert!(
        total_breaths >= 650,
        "too few breaths in one hour: {total_breaths}\n{report}"
    );
    expect![[r#"
           0.. 600 s: breaths=118 period=5.0000 (5.0000..5.0001) scale=1.006077 (0.996208..1.010003) peak=1.006077 (0.996208..1.010003) vent_scale=1.006061 paco2=29.8120 (+0.2034) pao2=98.5005 h2o_sat=1.002568
          books worst |delta|: Energy=2.1899e7 C=2.8359e2 O=3.3485e2 H=5.4116e-5 N2=7.0013e1 H2O=1.2176e0 AVP=9.4640e-1
         600..1200 s: breaths=120 period=5.0000 (5.0000..5.0001) scale=1.009397 (1.005944..1.012754) peak=1.009397 (1.005944..1.012754) vent_scale=1.009339 paco2=29.8841 (-0.0213) pao2=98.3563 h2o_sat=1.002474
          books worst |delta|: Energy=8.8365e5 C=1.1727e2 O=2.9243e2 H=3.1826e-5 N2=1.2005e1 H2O=1.4722e-1 AVP=1.4155e0
        1200..1800 s: breaths=120 period=5.0000 (5.0000..5.0001) scale=1.011631 (1.007085..1.014788) peak=1.011631 (1.007085..1.014788) vent_scale=1.011679 paco2=29.8213 (+0.0064) pao2=98.6887 h2o_sat=1.002501
          books worst |delta|: Energy=2.5250e6 C=3.2984e0 O=2.3575e1 H=1.3607e-5 N2=6.2561e-1 H2O=2.0742e-1 AVP=1.3070e0
        1800..2400 s: breaths=120 period=5.0000 (5.0000..5.0001) scale=1.009508 (1.007028..1.012849) peak=1.009508 (1.007028..1.012849) vent_scale=1.009459 paco2=29.8944 (+0.0144) pao2=98.3565 h2o_sat=1.002516
          books worst |delta|: Energy=1.0091e7 C=7.8798e1 O=1.9359e2 H=1.8768e-5 N2=7.2763e-2 H2O=7.0919e-1 AVP=2.2161e0
        2400..3000 s: breaths=120 period=5.0000 (5.0000..5.0000) scale=1.012202 (1.007473..1.015601) peak=1.012202 (1.007473..1.015601) vent_scale=1.012247 paco2=29.8347 (-0.0024) pao2=98.6837 h2o_sat=1.002501
          books worst |delta|: Energy=7.5835e6 C=3.6055e1 O=9.5895e1 H=1.4385e-5 N2=8.5114e-1 H2O=3.5714e-1 AVP=1.3809e0
        3000..3600 s: breaths=120 period=5.0000 (5.0000..5.0000) scale=1.010689 (1.007480..1.014338) peak=1.010689 (1.007480..1.014338) vent_scale=1.010632 paco2=29.8924 (-0.0218) pao2=98.4167 h2o_sat=1.002495
          books worst |delta|: Energy=1.3611e7 C=2.8356e1 O=1.0409e2 H=2.0855e-5 N2=5.9336e0 H2O=8.0645e-1 AVP=2.1591e0
        SUMMARY: accepted=699528 refused=41047 breaths=718 period=5.0000..5.0001 s scale=0.996208..1.015601 paco2=29.5656..29.9082
    "#]].assert_eq(&report);
}
