//! Respiratory pump junction acetylcholine release, binding, effect, force, and missing-pool refusals.

use core::num::NonZeroU64;
use ng_contract::*;
use ng_record::{Running, Session};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const NOTE: &str = "pump junction fixture: synthetic";
const JUNCTION: &str = "respiratory pump junction";
const RELEASE: f64 = 0.05;
const REUPTAKE: f64 = 50.0;
const ON: f64 = 10.0;
const OFF: f64 = 50.0;
const SITES: f64 = 1.0;
const STORE: f64 = 100.0;
const PIMAX: f64 = 60.0;
const VAGAL: f64 = 0.3;
const REST_DRIVE: f64 = 0.4;
const PEAK: f64 = 1.0;
const RATE: f64 = 0.2;

#[derive(Clone, Copy)]
struct Split {
    bend: f64,
    intercept: f64,
    width: f64,
}

/// The bend, intercept and width the body's packet states.
const SPLIT: Split = Split {
    bend: 1.5,
    intercept: 0.0,
    width: 6.7e-9,
};

impl Split {
    /// Research 23's ranges form: above the bend depth is `D_2(C) = (a + sqrt(a^2 + 4 (b - a) C)) / 2`, and the rate
    /// factor is `R(C) = smooth_max(1, C / D_2(C), w)`.
    fn rate(self, scale: f64) -> f64 {
        let Split {
            bend,
            intercept,
            width,
        } = self;
        let above = (intercept + (intercept * intercept + 4.0 * (bend - intercept) * scale).sqrt()) / 2.0;
        let ratio = scale / above;
        0.5 * (1.0 + ratio + ((1.0 - ratio) * (1.0 - ratio) + width * width).sqrt())
    }

    /// The depth factor, `D(C) = C / R(C)`.
    fn depth(self, scale: f64) -> f64 {
        scale / self.rate(scale)
    }
}

#[derive(Clone, Copy)]
struct Case {
    breath_start: f64,
    rise: f64,
    scale: f64,
    split: Split,
}
const HELD: Case = Case {
    breath_start: 0.0,
    rise: 1.5,
    scale: 1.0,
    split: SPLIT,
};
const STEPPED: Case = Case {
    breath_start: 1e4,
    rise: 1e3,
    ..HELD
};

fn steady(drive: f64) -> [f64; 3] {
    let rho = RELEASE * drive / REUPTAKE;
    let alpha = (1.0 + rho) / rho;
    let (a, b, c) = (alpha * ON, alpha * OFF + (SITES - STORE) * ON, STORE * OFF);
    let cleft = 2.0 * c / (b + (b * b + 4.0 * a * c).sqrt());
    [cleft / rho, cleft, SITES * ON * cleft / (OFF + ON * cleft)]
}
fn effect(drive: f64) -> f64 {
    steady(drive)[2] / SITES
}
fn origin() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}
fn site<C: SiteClass>(key: &'static str) -> Result<SiteId, AdmissionError> {
    Ok(AnatomyBuilder::new().site::<C>(key, origin()?).id())
}

fn compiled_with_pump_spaces(spaces: &[Space]) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin()?).id();
    let junc = map.site::<Junction>(JUNCTION, origin()?).id();
    map.contain(root, junc);
    map.landmark(Landmark::RespiratoryPump, junc, junc);
    let mut s = Schema::new(map.finish()?)?;
    s.partial_volume(Measure::new(1.0)?)?;
    for &sp in spaces {
        s.pool::<Acetylcholine>(junc, sp)?;
    }
    assemble(s, |mut body| {
        let (mut ns, ports) = body.nervous()?.parts();
        let class = RateClass::new(RateBand::Reflex, SECOND)?;
        fn pin<'b>(
            ns: &mut FragmentBuilder<'b, Nervous>,
            nm: &'static str,
            key: &'static str,
            unit: bool,
            class: RateClass,
        ) -> AlgebraicSlot<'b, Nervous, Dimensionless> {
            let mk = || {
                if unit {
                    Admissible::unit_interval()
                } else {
                    Admissible::positive()
                }
            };
            let alg = ns.algebraic::<Dimensionless>(nm, mk());
            let par = ns.parameter::<Dimensionless>(ParameterKey::new(key), mk());
            let res = ns.kernel(|mut k| {
                let (h, v) = (k.algebraic(&alg), k.parameter(&par));
                let g = k.subtract(h, v);
                k.finish(g, ns.every_mode(), class)
            });
            ns.residual(&alg, res);
            alg
        }
        let vagal = pin(&mut ns, "vagal traffic", "fixture.vagal", true, class);
        let scale = pin(&mut ns, "drive scale", "fixture.drive-scale", false, class);
        ng_nervous::breathing(&mut ns, &ports, (&vagal, &scale))?;
        body.add(ns.finish());
        let rc = ng_receptor::declare(body.receptor()?)?;
        body.add(rc);
        let (mut ms, ports) = body.musculoskeletal(None)?.parts();
        ng_musculoskeletal::pump(&mut ms, &ports)?;
        body.add(ms.finish());
        body.compile()
    })
}

fn packet(body: &CompiledBody, case: Case) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    fn set<U: Dimension>(
        p: &mut ParameterPacket<SyntheticFixture>,
        k: &'static str,
        b: Binding,
        v: f64,
    ) -> Result<(), AdmissionError> {
        p.synthetic(ParameterKey::new(k), b, Measure::<U>::new(v)?, NOTE)
    }
    let (mut pkt, body_b, junc) = (
        ParameterPacket::new(),
        Binding::Body,
        Binding::Class(Class::Junction),
    );
    for (k, v) in [
        ("ns.breath-rate", RATE),
        ("ns.drive-rise", case.rise),
        ("ns.drive-fall", 2.0),
        ("ns.rest-speed", 1.0),
        ("ns.share-fall", 1.0),
        ("ns.breath-start", case.breath_start),
    ] {
        set::<Rate<Dimensionless>>(&mut pkt, k, body_b, v)?;
    }
    for (k, v) in [
        ("fixture.vagal", VAGAL),
        ("fixture.drive-scale", case.scale),
        ("ns.inspiration-length", 0.4),
        ("ns.expiration-length", 0.6),
        ("ns.drive-peak", PEAK),
        ("ns.rest-drive", REST_DRIVE),
        ("ns.rest-share", 1.0),
        ("ns.unit", 1.0),
        ("ns.breath-split-bend", case.split.bend),
        ("ns.breath-split-intercept", case.split.intercept),
        ("ns.breath-split-width", case.split.width),
    ] {
        set::<Dimensionless>(&mut pkt, k, body_b, v)?;
    }
    for (k, v) in [
        ("ns.vagal-share", 0.0),
        ("ns.motor-share", 1.0),
        ("rc.ach-efficacy", 1.0),
    ] {
        set::<Dimensionless>(&mut pkt, k, junc, v)?;
    }
    for (k, v) in [
        ("ns.release-ach", RELEASE),
        ("ns.reuptake-ach", REUPTAKE),
        ("rc.ach-off", OFF),
    ] {
        set::<Rate<Dimensionless>>(&mut pkt, k, junc, v)?;
    }
    set::<Acetylcholine>(&mut pkt, "rc.ach-sites", junc, SITES)?;
    set::<Affinity<Acetylcholine>>(&mut pkt, "rc.ach-on", junc, ON)?;
    set::<Pressure>(&mut pkt, "ms.pump-pressure", body_b, PIMAX)?;
    let ([ves, clf, bnd], eff) = (steady(REST_DRIVE), effect(REST_DRIVE));
    pkt.start_mode(
        LawName {
            owner: Nervous::CARD,
            local: "breath",
        },
        "rest",
        NOTE,
    )?;
    pkt.start_rest(
        body,
        |row| match row {
            RowKind::Amount {
                space: Space::Vesicle,
                ..
            } => ves,
            RowKind::Amount {
                space: Space::Cleft, ..
            } => clf,
            RowKind::Amount { .. } => bnd,
            RowKind::Memory(s) if s.law.local == "pump drive" => REST_DRIVE,
            RowKind::Memory(s) if s.law.local == "mixing share" => 1.0,
            RowKind::Memory(s) if s.law.local == "latched drive scale" => 1.0,
            RowKind::Memory(s) if s.law.local == "ventilation scale" => 1.0,
            RowKind::Memory(s) if s.law.local == "latched drive peak" => PEAK,
            RowKind::Algebraic(s) if s.law.local == "vagal traffic" => VAGAL,
            RowKind::Algebraic(s) if s.law.local == "pump_force" => PIMAX * eff,
            RowKind::Algebraic(s)
                if matches!(s.law.local, "mixing_share" | "ventilation_scale" | "drive scale") =>
            {
                1.0
            }
            RowKind::Algebraic(s) if s.law.owner == Receptor::CARD => eff,
            _ => 0.0,
        },
        NOTE,
    )?;
    pkt.within(ErrorScales::uniform(Measure::new(1e-12)?, Measure::new(1e-13)?)?);
    Ok(pkt)
}

fn run<T>(
    case: Case,
    then: impl FnOnce(&CompiledBody, Session<'_, Running>) -> T,
) -> Result<T, InitializationFailure> {
    let body = compiled_with_pump_spaces(&[Space::Vesicle, Space::Cleft, Space::Bound])?;
    let (core, store) = (ng_solver::Core::new(SECOND / 1_000), MemoryStore::default());
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let sess = admit_solved(
        &body,
        packet(&body, case)?,
        BoundaryPort::new(Vec::new())?,
        &core,
        &lens,
        &store,
    )?
    .session;
    Ok(then(&body, sess))
}

fn algebraic(body: &CompiledBody, owner: &str, local: Option<&str>) -> RowId {
    body.rows()
        .iter()
        .find(|r| matches!(r.kind(), RowKind::Algebraic(s) if s.law.owner == owner && local.is_none_or(|l| s.law.local == l)))
        .expect("row")
        .id()
}

fn memory(body: &CompiledBody, local: &str) -> RowId {
    body.rows()
        .iter()
        .find(|r| matches!(r.kind(), RowKind::Memory(s) if s.law.local == local))
        .expect("row")
        .id()
}

fn now(s: &Session<'_, Running>, r: RowId) -> f64 {
    f64::from_bits(s.record().accepted().value(r).bits()[0])
}
fn until(s: Session<'_, Running>, secs: f64) -> Session<'_, Running> {
    run_until(s, SimTime::from_ns((secs * SECOND as f64) as u64))
        .unwrap_or_else(|e| panic!("{:?}", e.fault()))
}
fn close_within(got: f64, want: f64, tol: f64) -> bool {
    (got - want).abs() <= tol * want.abs()
}
fn close(got: f64, want: f64) -> bool {
    (got - want).abs() <= 1e-9 * want.abs()
}

#[test]
fn at_a_held_drive_the_pumps_effect_and_force_meet_the_junctions_closed_form()
-> Result<(), InitializationFailure> {
    let exp = effect(REST_DRIVE);
    let rds = run(HELD, |b, s| {
        let (er, fr) = (
            algebraic(b, Receptor::CARD, None),
            algebraic(b, Musculoskeletal::CARD, Some("pump_force")),
        );
        let first = (now(&s, er), now(&s, fr));
        let s = until(s, 1.0);
        [first, (now(&s, er), now(&s, fr))]
    })?;
    for (eff, frc) in rds {
        assert!(close(eff, exp) && close(frc, PIMAX * exp));
    }
    Ok(())
}

fn slice_with_sinoatrial_spaces(spaces: &[Space]) -> Result<CompiledBody, AdmissionError> {
    let mut s = Schema::new(arena_anatomy()?)?;
    s.partial_volume(Measure::new(1.0)?)?;
    fn ions<Q: Substance>(s: &mut Schema) {
        s.carry::<Q, Blood>(Space::Plasma);
        s.carry::<Q, Blood>(Space::Lumen);
        s.carry::<Q, CapillaryBed>(Space::Interstitium);
        s.carry::<Q, Urinary>(Space::Lumen);
    }
    ions::<Sodium>(&mut s);
    ions::<Potassium>(&mut s);
    ions::<Chloride>(&mut s);
    s.carry::<Albumin, Blood>(Space::Plasma);
    s.carry::<Albumin, Blood>(Space::Lumen);
    s.carry::<Albumin, CapillaryBed>(Space::Interstitium);
    s.carry::<Vasopressin, Blood>(Space::Plasma);
    s.carry::<Vasopressin, Blood>(Space::Lumen);
    for sp in [Space::Vesicle, Space::Cleft, Space::Bound] {
        s.carry::<Norepinephrine, Junction>(sp);
    }
    for &sp in spaces {
        s.pool::<Acetylcholine>(site::<Junction>("sinoatrial junction")?, sp)?;
    }
    s.pool::<Vasopressin>(site::<CapillaryBed>("peritubular bed")?, Space::Bound)?;
    let root = site::<TissueSite>("body")?;
    s.pool::<Energy>(root, Space::Elastic)?;
    s.pool::<Energy>(root, Space::Thermal)?;
    let (into, out, spl) = (
        BoundaryDirection::IntoBody,
        BoundaryDirection::OutOfBody,
        site::<VesselSegment>("splanchnic veins")?,
    );
    s.boundary::<Water>("gut water", into, spl, Space::Lumen)?;
    s.boundary::<Sodium>("gut sodium", into, spl, Space::Lumen)?;
    s.boundary::<Potassium>("gut potassium", into, spl, Space::Lumen)?;
    s.boundary::<Chloride>("gut chloride", into, spl, Space::Lumen)?;
    s.boundary::<Water>(
        "skin water",
        out,
        site::<CapillaryBed>("leg bed")?,
        Space::Interstitium,
    )?;
    s.drain("urine", site::<VesselSegment>("bladder")?, Space::Lumen)?;
    s.boundary::<Energy>("heat", out, root, Space::Thermal)?;
    let cv = site::<VesselSegment>("central veins")?;
    s.boundary::<Vasopressin>("vasopressin secretion", into, cv, Space::Lumen)?;
    s.boundary::<Vasopressin>("vasopressin clearance", out, cv, Space::Lumen)?;
    assemble(s, |mut b| {
        hold_outside_slice(&mut b)?;
        arena_organs(&mut b)?;
        b.compile()
    })
}

fn routed<Q: Substance>(spaces: &[Space], release: bool) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let (root, junc) = (
        map.site::<TissueSite>("body", origin()?).id(),
        map.site::<Junction>("junction", origin()?).id(),
    );
    map.contain(root, junc);
    let mut s = Schema::new(map.finish()?)?;
    for &sp in spaces {
        s.pool::<Q>(junc, sp)?;
    }
    assemble(s, |mut body| {
        let class = RateClass::new(RateBand::Reflex, SECOND)?;
        let (mut ns, ports) = body.nervous()?.parts();
        let mv = if release {
            ports.release::<Q>(&mut ns)
        } else {
            ports.reuptake::<Q>(&mut ns)
        };
        let still = ns.site_kernel(|mut k| {
            let z = k.zero::<Rate<Q>>();
            k.finish(z, ns.every_mode(), class)
        });
        ns.transfer_at(&mv, still);
        body.add(ns.finish());
        body.compile()
    })
}

fn nervous(local: &'static str) -> LawName {
    LawName {
        owner: Nervous::CARD,
        local,
    }
}
fn left_out(res: Result<CompiledBody, AdmissionError>) -> (LawName, &'static str, Space) {
    match res {
        Err(AdmissionError::Compile(CompileDefect::LeftOutTouched { law, site, space })) => {
            (law, site.key(), space)
        }
        Err(e) => panic!("unexpected: {e:?}"),
        Ok(_) => panic!("compiled/bound"),
    }
}

#[test]
fn a_pump_without_a_vesicle_names_the_missing_release_pool() -> Result<(), InitializationFailure> {
    run(HELD, |_, _| ())?;
    let res =
        compiled_with_pump_spaces(&[Space::Cleft, Space::Bound]).and_then(|b| b.bind(packet(&b, HELD)?));
    match res {
        Err(AdmissionError::Compile(CompileDefect::LeftOutTouched { law, site, space })) => {
            assert_eq!(
                (site.key(), space, law.owner),
                (JUNCTION, Space::Vesicle, Nervous::CARD)
            );
            assert!(matches!(
                law.local,
                "release acetylcholine" | "reuptake acetylcholine"
            ));
        }
        Err(e) => panic!("unexpected: {e:?}"),
        Ok(_) => panic!("compiled/bound"),
    }
    for (sp, miss) in [
        (&[Space::Cleft, Space::Bound][..], Space::Vesicle),
        (&[Space::Vesicle, Space::Bound], Space::Cleft),
        (&[Space::Vesicle], Space::Cleft),
        (&[Space::Cleft], Space::Vesicle),
        (&[Space::Bound], Space::Vesicle),
    ] {
        assert_eq!(
            left_out(compiled_with_pump_spaces(sp)),
            (nervous("release acetylcholine"), JUNCTION, miss)
        );
    }
    for (sp, miss) in [
        (&[Space::Cleft, Space::Bound][..], Space::Vesicle),
        (&[Space::Vesicle, Space::Bound], Space::Cleft),
    ] {
        assert_eq!(
            left_out(routed::<Acetylcholine>(sp, false)),
            (nervous("reuptake acetylcholine"), "junction", miss)
        );
    }
    assert_eq!(
        left_out(routed::<Norepinephrine>(&[Space::Cleft, Space::Bound], true)),
        (nervous("release norepinephrine"), "junction", Space::Vesicle)
    );
    assert_eq!(
        left_out(routed::<Norepinephrine>(&[Space::Vesicle], false)),
        (nervous("reuptake norepinephrine"), "junction", Space::Cleft)
    );
    assert_eq!(
        left_out(slice_with_sinoatrial_spaces(&[Space::Cleft, Space::Bound])),
        (
            nervous("release acetylcholine"),
            "sinoatrial junction",
            Space::Vesicle
        )
    );
    Ok(())
}

#[test]
fn stepped_drive_response_and_slice_acetylcholine_sites() -> Result<(), InitializationFailure> {
    let (low, high) = (effect(REST_DRIVE), effect(PEAK));
    let (stepped, late) = run(STEPPED, |b, s| {
        let er = algebraic(b, Receptor::CARD, None);
        let s = until(s, 0.1);
        let v1 = now(&s, er);
        (v1, now(&until(s, 1.5), er))
    })?;
    assert!((stepped - high).abs() <= 0.1 * (high - low) && close(late, high));

    let body = slice_with_sinoatrial_spaces(&[Space::Vesicle, Space::Cleft, Space::Bound])?;
    assert_eq!(body.model_hash(), arena_body()?.model_hash());
    let holding = |want: Species| {
        let mut sites: Vec<_> = body
            .rows()
            .iter()
            .filter_map(|r| match r.kind() {
                RowKind::Amount { site, species, .. } if species == want => Some(site.key()),
                _ => None,
            })
            .collect();
        sites.sort_unstable();
        sites.dedup();
        sites
    };
    assert_eq!(holding(Species::Acetylcholine), ["sinoatrial junction"]);
    assert!(holding(Species::Norepinephrine).len() > 1);
    Ok(())
}

/// Stated points of the drive scale below the bend, at it and above it, one with an intercept and one at a width wide
/// enough to move both factors at a drive scale of one. The breath's start latches the peak at `ns.drive-peak` times
/// the depth factor, to four units in the last place, since the law takes its root as `exp(ln(x) / 2)`. The phase's
/// speed is `ns.breath-rate` times the rate factor, read over one second of inspiration.
#[test]
fn the_drive_scale_splits_into_the_ranges_forms_rate_factor_and_depth_factor_at_stated_points()
-> Result<(), InitializationFailure> {
    let with_an_intercept = Split {
        intercept: 0.5,
        ..SPLIT
    };
    let wide = Split { width: 0.2, ..SPLIT };
    let points = [
        (0.75, SPLIT),
        (1.5, SPLIT),
        (2.0, SPLIT),
        (3.0, SPLIT),
        (2.0, with_an_intercept),
        (1.0, wide),
    ];
    for (scale, split) in points {
        let case = Case {
            scale,
            split,
            ..STEPPED
        };
        let (latched, advanced) = run(case, |body, session| {
            let (phase, peak) = (memory(body, "breath phase"), memory(body, "latched drive peak"));
            let session = until(session, 0.25);
            let (from, latched) = (now(&session, phase), now(&session, peak));
            let session = until(session, 1.25);
            (latched, now(&session, phase) - from)
        })?;
        let Split {
            bend,
            intercept,
            width,
        } = split;
        let (rate, depth) = (split.rate(scale), split.depth(scale));
        assert!(
            close_within(latched, PEAK * depth, 4.0 * f64::EPSILON),
            "at a drive scale of {scale}, with a bend of {bend}, an intercept of {intercept} and a width of {width}, \
             the latched peak is {latched}, the peak times the depth factor {}",
            PEAK * depth
        );
        assert!(
            close_within(advanced, RATE * rate, 1e-9),
            "at a drive scale of {scale}, with a bend of {bend}, an intercept of {intercept} and a width of {width}, \
             the phase advanced {advanced} in a second, the breath's rate times the rate factor {}",
            RATE * rate
        );
    }
    Ok(())
}

/// The peak is one here, so the latched peak is the depth factor, and `C / R` is one only if `R` is one: at a drive
/// scale of one both factors are exactly one, and the breath keeps the bits of a breath with no split.
#[test]
fn at_a_drive_scale_of_one_the_latched_peak_is_the_packets_peak_to_the_bit()
-> Result<(), InitializationFailure> {
    let latched = run(STEPPED, |body, session| {
        now(&until(session, 0.25), memory(body, "latched drive peak"))
    })?;
    assert!(
        latched.to_bits() == PEAK.to_bits(),
        "the latched peak is {latched} ({:016x})",
        latched.to_bits()
    );
    Ok(())
}

/// The pump drive rises toward the latched peak, not the packet's: late in inspiration at a drive scale of two the
/// effect meets the junction's closed form at `ns.drive-peak` times the depth factor.
#[test]
fn late_in_inspiration_the_pumps_effect_meets_the_closed_form_at_the_latched_peak()
-> Result<(), InitializationFailure> {
    let case = Case {
        scale: 2.0,
        ..STEPPED
    };
    let late = run(case, |body, session| {
        now(&until(session, 1.5), algebraic(body, Receptor::CARD, None))
    })?;
    let (high, unscaled) = (effect(PEAK * SPLIT.depth(case.scale)), effect(PEAK));
    assert!(
        close_within(late, high, 1e-9),
        "late in inspiration the effect is {late}, the closed form at the latched peak {high}, and at the packet's \
         peak {unscaled}"
    );
    Ok(())
}
