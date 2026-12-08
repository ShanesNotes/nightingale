use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;

const SECOND: u64 = 1_000_000_000;

fn measure<U>(value: f64) -> Measure<U> {
    Measure::new(value).expect("finite")
}

fn squares(rows: usize) -> CompiledBody {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", Position::new(measure(0.0), measure(0.0), measure(0.0)));
    let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    assemble(schema, |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let base =
            laws.parameter::<Dimensionless>(ParameterKey::new("synthetic.base"), Admissible::positive());
        let target =
            laws.parameter::<Dimensionless>(ParameterKey::new("synthetic.target"), Admissible::positive());
        let class = RateClass::new(RateBand::Beat, SECOND / 10)?;
        for &name in &["x", "y"][..rows] {
            let unknown = laws.algebraic::<Dimensionless>(name, Admissible::finite());
            let residual = laws.kernel(|mut k| {
                let (x, b) = (k.algebraic(&unknown), k.parameter(&base));
                let sum = k.add(b, x);
                let square = k.scale(sum, sum);
                let t = k.parameter(&target);
                let value = k.subtract(square, t);
                k.finish(value, laws.every_mode(), class)
            });
            laws.residual(&unknown, residual);
        }
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled")
}

fn system(body: &CompiledBody, target: f64) -> InitializationSystem<'_> {
    let cycle = Cycle::new(
        NonZeroU64::new(SECOND).expect("a period"),
        NonZeroU32::new(4).expect("four intervals"),
    )
    .expect("a cycle");
    let mut packet = ParameterPacket::<SyntheticFixture>::periodic(cycle);
    for (key, value) in [("synthetic.base", 1.0), ("synthetic.target", target)] {
        let value = measure::<Dimensionless>(value);
        packet
            .synthetic(ParameterKey::new(key), Binding::Body, value, "synthetic")
            .expect("once");
    }
    packet.start_rest(body, |_| 0.0, "synthetic").expect("every row");
    let parameters = body.bind(packet).expect("bound");
    let port = BoundaryPort::new(Vec::new()).expect("a port");
    let request = InitializationRequest::at(SimTime::from_ns(0));
    body.initialization(parameters, port, request).expect("a system")
}

fn seeded(system: &InitializationSystem<'_>) -> (AdmissionWorkspace, LegHandle) {
    let mut workspace = system.workspace();
    let leg = workspace.legs_of(1)[0];
    system.seed(&mut workspace, leg);
    (workspace, leg)
}

fn step(
    system: &InitializationSystem<'_>,
    workspace: &AdmissionWorkspace,
    leg: LegHandle,
    scratch: &mut StageScratch,
) -> Option<LegStageStep> {
    let (stop, contraction, noise) = (measure(8.0 * f64::EPSILON), measure(0.5), measure(1e-11));
    system.step_leg(workspace, leg, scratch, &mut None, (&stop, &contraction, &noise))
}

fn stepped(system: &InitializationSystem<'_>) -> StageScratch {
    let (mut workspace, leg) = seeded(system);
    let mut scratch = system.stage_scratch();
    assert!(step(system, &workspace, leg, &mut scratch).is_some());
    let before = bits(&mut workspace);
    system.apply_leg_scratch(&mut workspace, leg, &scratch);
    assert_ne!(bits(&mut workspace), before, "the update moves its own leg");
    scratch
}

fn a_second_move(times_the_last: f64, noise: f64, kept: bool) -> Option<LegStageStep> {
    let body = squares(1);
    let (root, last) = (1.0, 1e-11);
    let system = system(&body, (1.0 + root) * (1.0 + root));
    let (mut workspace, leg) = seeded(&system);
    let mut scratch = system.stage_scratch();
    let mut factored = None;
    let (stop, contraction, noise) = (measure(8.0 * f64::EPSILON), measure(0.5), measure(noise));
    let criteria = (&stop, &contraction, &noise);
    workspace.unknowns_mut().fill(root + last);
    let first = system.step_leg(&workspace, leg, &mut scratch, &mut factored, criteria);
    assert!(matches!(
        first,
        Some(LegStageStep::TakeUpdate {
            drop_factor: false,
            settled: false
        })
    ));
    assert!(factored.is_some());
    if !kept {
        factored = None;
    }
    workspace.unknowns_mut().fill(root + times_the_last * last);
    system.step_leg(&workspace, leg, &mut scratch, &mut factored, criteria)
}

fn bits(workspace: &mut AdmissionWorkspace) -> Vec<u64> {
    workspace
        .unknowns_mut()
        .iter()
        .map(|value| value.to_bits())
        .collect()
}

#[test]
fn a_scratch_of_another_packet_of_one_body_is_refused_and_moves_no_unknown() {
    let body = squares(1);
    let (four, nine) = (system(&body, 4.0), system(&body, 9.0));
    let (mut workspace, leg) = seeded(&nine);
    let before = bits(&mut workspace);
    assert!(step(&nine, &workspace, leg, &mut four.stage_scratch()).is_none());
    nine.apply_leg_scratch(&mut workspace, leg, &stepped(&four));
    assert_eq!(bits(&mut workspace), before);
}

#[test]
fn a_scratch_of_a_body_of_another_size_is_refused_both_ways_and_moves_no_unknown() {
    let (one, two) = (squares(1), squares(2));
    let (small, large) = (system(&one, 4.0), system(&two, 4.0));
    for (stepper, maker) in [(&small, &large), (&large, &small)] {
        let (mut workspace, leg) = seeded(stepper);
        let before = bits(&mut workspace);
        assert!(step(stepper, &workspace, leg, &mut maker.stage_scratch()).is_none());
        stepper.apply_leg_scratch(&mut workspace, leg, &stepped(maker));
        assert_eq!(bits(&mut workspace), before);
    }
}

#[test]
fn step_leg_refuses_a_workspace_of_another_system_with_a_scratch_of_its_own() {
    let body = squares(1);
    let (four, nine) = (system(&body, 4.0), system(&body, 9.0));
    let ((own, leg), (foreign, _)) = (seeded(&four), seeded(&nine));
    assert!(step(&four, &own, leg, &mut four.stage_scratch()).is_some());
    assert!(step(&four, &foreign, leg, &mut four.stage_scratch()).is_none());
}

#[test]
fn a_leg_move_at_or_under_the_noise_and_half_the_last_or_more_settles_fresh_and_skips_kept() {
    assert!(matches!(
        a_second_move(0.75, 1e-11, false),
        Some(LegStageStep::TakeUpdate { settled: true, .. })
    ));
    assert!(matches!(
        a_second_move(0.75, 0.0, false),
        Some(LegStageStep::TakeUpdate { settled: false, .. })
    ));
    assert!(matches!(
        a_second_move(0.75, 1e-11, true),
        Some(LegStageStep::SkipUpdate { drop_factor: true })
    ));
}

#[test]
fn a_fresh_move_at_the_noise_after_an_applied_kept_move_does_not_settle_against_it() {
    let body = squares(1);
    let (root, first) = (1.0, 1e-11);
    let system = system(&body, (1.0 + root) * (1.0 + root));
    let (mut workspace, leg) = seeded(&system);
    let mut scratch = system.stage_scratch();
    let mut factored = None;
    let (stop, contraction, noise) = (measure(8.0 * f64::EPSILON), measure(0.5), measure(1e-11));
    let criteria = (&stop, &contraction, &noise);
    workspace.unknowns_mut().fill(root + first);
    let fresh = system.step_leg(&workspace, leg, &mut scratch, &mut factored, criteria);
    assert!(matches!(
        fresh,
        Some(LegStageStep::TakeUpdate { settled: false, .. })
    ));
    assert!(factored.is_some());
    workspace.unknowns_mut().fill(root + 0.4 * first);
    let kept = system.step_leg(&workspace, leg, &mut scratch, &mut factored, criteria);
    assert!(matches!(
        kept,
        Some(LegStageStep::TakeUpdate { settled: false, .. })
    ));
    factored = None;
    workspace.unknowns_mut().fill(root + 0.3 * first);
    let third = system.step_leg(&workspace, leg, &mut scratch, &mut factored, criteria);
    assert!(matches!(
        third,
        Some(LegStageStep::TakeUpdate { settled: false, .. })
    ));
}

#[test]
fn step_leg_with_zero_noise_does_not_settle_an_unconverged_large_scale_row() {
    let origin = Position::new(measure(0.0), measure(0.0), measure(0.0));
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin);
    let schema = Schema::new(map.finish().expect("anatomy")).expect("schema");
    let scale_key = ParameterKey::new("fixture.scale");
    let target_key = ParameterKey::new("fixture.target");
    let body = assemble(schema, |mut body| {
        let (mut laws, _) = body.cardiovascular()?.parts();
        let scale = laws.parameter::<Dimensionless>(scale_key, Admissible::positive());
        let target = laws.parameter::<Dimensionless>(target_key, Admissible::positive());
        let unknown = laws.algebraic::<Dimensionless>("large", Admissible::finite());
        let beat = RateClass::new(RateBand::Beat, 100_000_000)?;
        let residual = laws.kernel(|mut k| {
            let x = k.algebraic(&unknown);
            let s = k.parameter(&scale);
            let t = k.parameter(&target);
            let sx = k.scale(s, x);
            let sq = k.scale(sx, sx);
            let diff = k.subtract(sq, t);
            k.finish(diff, laws.every_mode(), beat)
        });
        laws.residual(&unknown, residual);
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    let period = NonZeroU64::new(SECOND).expect("non-zero");
    let cycle = Cycle::new(period, NonZeroU32::new(4).expect("non-zero")).expect("cycle");
    let mut packet = ParameterPacket::<SyntheticFixture>::periodic(cycle);
    packet
        .synthetic(
            scale_key,
            Binding::Body,
            measure::<Dimensionless>(1e-308),
            "synthetic",
        )
        .expect("once");
    packet
        .synthetic(
            target_key,
            Binding::Body,
            measure::<Dimensionless>(0.81),
            "synthetic",
        )
        .expect("once");
    let row = body.rows()[0].kind();
    packet
        .start(row, measure::<Dimensionless>(1e308), "synthetic")
        .expect("once");
    packet
        .row_scale(row, measure::<Dimensionless>(1e308))
        .expect("once");
    let parameters = body.bind(packet).expect("bound");
    let port = BoundaryPort::new(Vec::new()).expect("port");
    let request = InitializationRequest::at(SimTime::from_ns(0));
    let system = body.initialization(parameters, port, request).expect("system");
    let (mut workspace, leg) = seeded(&system);
    let mut scratch = system.stage_scratch();
    let mut factored = None;
    let (stop, contraction, noise) = (measure(8.0 * f64::EPSILON), measure(0.5), measure(0.0));
    let criteria = (&stop, &contraction, &noise);

    let first = system.step_leg(&workspace, leg, &mut scratch, &mut factored, criteria);
    assert!(matches!(
        first,
        Some(LegStageStep::TakeUpdate {
            drop_factor: false,
            settled: false
        })
    ));
    system.apply_leg_scratch(&mut workspace, leg, &scratch);

    let second = system.step_leg(&workspace, leg, &mut scratch, &mut factored, criteria);
    match second {
        Some(LegStageStep::TakeUpdate {
            drop_factor: false,
            settled: false,
        }) => {}
        Some(LegStageStep::TakeUpdate { drop_factor, settled }) => {
            panic!(
                "expected TakeUpdate {{ drop_factor: false, settled: false }}, got TakeUpdate {{ drop_factor: {drop_factor}, settled: {settled} }}"
            );
        }
        Some(LegStageStep::SkipUpdate { drop_factor }) => {
            panic!(
                "expected TakeUpdate {{ drop_factor: false, settled: false }}, got SkipUpdate {{ drop_factor: {drop_factor} }}"
            );
        }
        None => panic!("expected Some(TakeUpdate), got None"),
    }
}

#[test]
fn a_kept_move_against_an_infinite_last_move_is_discarded() {
    let body = squares(1);
    let system = system(&body, 4.0);
    let (mut workspace, leg) = seeded(&system);
    let mut scratch = system.stage_scratch();
    let mut factored = None;
    let (stop, contraction, noise) = (measure(8.0 * f64::EPSILON), measure(0.5), measure(1e-11));
    let criteria = (&stop, &contraction, &noise);
    let first = system.step_leg(&workspace, leg, &mut scratch, &mut factored, criteria);
    assert!(matches!(
        first,
        Some(LegStageStep::TakeUpdate { settled: false, .. })
    ));
    assert!(factored.is_some());
    system.apply_leg_scratch(&mut workspace, leg, &scratch);
    scratch.reset_leg();
    let kept = system.step_leg(&workspace, leg, &mut scratch, &mut factored, criteria);
    assert!(
        matches!(kept, Some(LegStageStep::SkipUpdate { drop_factor: true })),
        "a kept move against an infinite last move was not discarded"
    );
}
