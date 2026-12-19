//! The pump drive reaches the respiratory pump as acetylcholine released at the pump's junction: the nervous card's
//! breath and release, the receptor card's binding and effect, and the musculoskeletal card's force, on one junction
//! with no body admission. A stated vagal traffic stands in for the baroreflex, so a law that lets it reach the pump
//! shows.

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
/// The breath starts within a millisecond of admission and the drive meets its peak within 25 ms.
const STEPPED: Case = Case {
    breath_start: 1e4,
    rise: 1e3,
    ..HELD
};

/// Vesicle, cleft and bound at a held release drive `d`: `C = rho V` with `rho = q d / r`,
/// `B = R k_on C / (k_off + k_on C)` and `V + C + B = T`, so the cleft is the positive root of
/// `alpha k_on C^2 + (alpha k_off + (R - T) k_on) C - T k_off = 0` with `alpha = (1 + rho) / rho`. The effect at
/// efficacy one is `B / R`.
fn steady(drive: f64) -> [f64; 3] {
    let rho = RELEASE * drive / REUPTAKE;
    let alpha = (1.0 + rho) / rho;
    let (a, b, c) = (alpha * ON, alpha * OFF + (SITES - STORE) * ON, STORE * OFF);
    let cleft = 2.0 * c / (b + (b * b + 4.0 * a * c).sqrt());
    let bound = SITES * ON * cleft / (OFF + ON * cleft);
    [cleft / rho, cleft, bound]
}

fn effect(drive: f64) -> f64 {
    steady(drive)[2] / SITES
}

fn compiled() -> Result<CompiledBody, AdmissionError> {
    let origin = || -> Result<Position, AdmissionError> {
        Ok(Position::new(
            Measure::new(0.0)?,
            Measure::new(0.0)?,
            Measure::new(0.0)?,
        ))
    };
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin()?).id();
    let junction = map.site::<Junction>(JUNCTION, origin()?).id();
    map.contain(root, junction);
    map.landmark(Landmark::RespiratoryPump, junction, junction);
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    for space in [Space::Vesicle, Space::Cleft, Space::Bound] {
        schema.pool::<Acetylcholine>(junction, space)?;
    }
    assemble(schema, |mut body| {
        let (mut ns, ports) = body.nervous()?.parts();
        let class = RateClass::new(RateBand::Reflex, SECOND)?;
        let vagal = ns.algebraic::<Dimensionless>("vagal traffic", Admissible::unit_interval());
        let stated =
            ns.parameter::<Dimensionless>(ParameterKey::new("fixture.vagal"), Admissible::unit_interval());
        let residual = ns.kernel(|mut k| {
            let (held, value) = (k.algebraic(&vagal), k.parameter(&stated));
            let residual = k.subtract(held, value);
            k.finish(residual, ns.every_mode(), class)
        });
        ns.residual(&vagal, residual);
        let scale = ns.algebraic::<Dimensionless>("drive scale", Admissible::positive());
        let stated =
            ns.parameter::<Dimensionless>(ParameterKey::new("fixture.drive-scale"), Admissible::positive());
        let residual = ns.kernel(|mut k| {
            let (held, value) = (k.algebraic(&scale), k.parameter(&stated));
            let residual = k.subtract(held, value);
            k.finish(residual, ns.every_mode(), class)
        });
        ns.residual(&scale, residual);
        ng_nervous::breathing(&mut ns, &ports, (&vagal, &scale))?;
        body.add(ns.finish());
        let fragment = ng_receptor::declare(body.receptor()?)?;
        body.add(fragment);
        let (mut ms, ports) = body.musculoskeletal(None)?.parts();
        ng_musculoskeletal::pump(&mut ms, &ports)?;
        body.add(ms.finish());
        body.compile()
    })
}

fn packet(body: &CompiledBody, case: Case) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    fn set<U: Dimension>(
        packet: &mut ParameterPacket<SyntheticFixture>,
        key: &'static str,
        binding: Binding,
        value: f64,
    ) -> Result<(), AdmissionError> {
        packet.synthetic(ParameterKey::new(key), binding, Measure::<U>::new(value)?, NOTE)
    }
    let mut packet = ParameterPacket::new();
    let p = &mut packet;
    let (all, junctions) = (Binding::Body, Binding::Class(Class::Junction));
    set::<Dimensionless>(p, "fixture.vagal", all, VAGAL)?;
    set::<Dimensionless>(p, "fixture.drive-scale", all, case.scale)?;
    for (key, value) in [
        ("ns.breath-rate", RATE),
        ("ns.drive-rise", case.rise),
        ("ns.drive-fall", 2.0),
        ("ns.rest-speed", 1.0),
        ("ns.share-fall", 1.0),
        ("ns.breath-start", case.breath_start),
    ] {
        set::<Rate<Dimensionless>>(p, key, all, value)?;
    }
    for (key, value) in [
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
        set::<Dimensionless>(p, key, all, value)?;
    }
    set::<Dimensionless>(p, "ns.vagal-share", junctions, 0.0)?;
    set::<Dimensionless>(p, "ns.motor-share", junctions, 1.0)?;
    set::<Rate<Dimensionless>>(p, "ns.release-ach", junctions, RELEASE)?;
    set::<Rate<Dimensionless>>(p, "ns.reuptake-ach", junctions, REUPTAKE)?;
    set::<Acetylcholine>(p, "rc.ach-sites", junctions, SITES)?;
    set::<Affinity<Acetylcholine>>(p, "rc.ach-on", junctions, ON)?;
    set::<Rate<Dimensionless>>(p, "rc.ach-off", junctions, OFF)?;
    set::<Dimensionless>(p, "rc.ach-efficacy", junctions, 1.0)?;
    set::<Pressure>(p, "ms.pump-pressure", all, PIMAX)?;
    let [vesicle, cleft, bound] = steady(REST_DRIVE);
    let guess = |row: RowKind| match row {
        RowKind::Amount {
            space: Space::Vesicle,
            ..
        } => vesicle,
        RowKind::Amount {
            space: Space::Cleft, ..
        } => cleft,
        RowKind::Amount { .. } => bound,
        RowKind::Memory(slot) if slot.law.local == "pump drive" => REST_DRIVE,
        RowKind::Memory(slot) if slot.law.local == "mixing share" => 1.0,
        RowKind::Memory(slot) if slot.law.local == "latched drive scale" => 1.0,
        RowKind::Memory(slot) if slot.law.local == "ventilation scale" => 1.0,
        RowKind::Memory(slot) if slot.law.local == "latched drive peak" => PEAK,
        RowKind::Algebraic(slot) if slot.law.local == "vagal traffic" => VAGAL,
        RowKind::Algebraic(slot) if slot.law.local == "pump_force" => PIMAX * effect(REST_DRIVE),
        RowKind::Algebraic(slot) if slot.law.local == "mixing_share" => 1.0,
        RowKind::Algebraic(slot) if slot.law.local == "ventilation_scale" => 1.0,
        RowKind::Algebraic(slot) if slot.law.owner == Receptor::CARD => effect(REST_DRIVE),
        RowKind::Algebraic(slot) if slot.law.local == "drive scale" => case.scale,
        RowKind::Memory(_) | RowKind::Algebraic(_) => 0.0,
    };
    let breath = LawName {
        owner: Nervous::CARD,
        local: "breath",
    };
    packet.start_mode(breath, "rest", NOTE)?;
    packet.start_rest(body, guess, NOTE)?;
    packet.within(ErrorScales::uniform(Measure::new(1e-12)?, Measure::new(1e-13)?)?);
    Ok(packet)
}

fn run<T>(
    case: Case,
    then: impl FnOnce(&CompiledBody, Session<'_, Running>) -> T,
) -> Result<T, InitializationFailure> {
    let body = compiled()?;
    let core = ng_solver::Core::new(SECOND / 1_000);
    let store = MemoryStore::default();
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let port = BoundaryPort::new(Vec::new())?;
    let session = admit_solved(&body, packet(&body, case)?, port, &core, &lens, &store)?.session;
    Ok(then(&body, session))
}

fn algebraic(body: &CompiledBody, owner: &str, local: Option<&str>) -> RowId {
    (body.rows().iter())
        .find(|row| {
            matches!(row.kind(), RowKind::Algebraic(slot)
                if slot.law.owner == owner && local.is_none_or(|local| slot.law.local == local))
        })
        .unwrap_or_else(|| panic!("no algebraic row of {owner}"))
        .id()
}

fn memory(body: &CompiledBody, local: &str) -> RowId {
    (body.rows().iter())
        .find(|row| matches!(row.kind(), RowKind::Memory(slot) if slot.law.local == local))
        .unwrap_or_else(|| panic!("no memory {local}"))
        .id()
}

fn now(session: &Session<'_, Running>, row: RowId) -> f64 {
    f64::from_bits(session.record().accepted().value(row).bits()[0])
}

fn until<'b>(session: Session<'b, Running>, seconds: f64) -> Session<'b, Running> {
    let at = SimTime::from_ns((seconds * SECOND as f64) as u64);
    run_until(session, at).unwrap_or_else(|stopped| panic!("{:?}", stopped.fault()))
}

fn close(measured: f64, expected: f64, relative: f64) -> bool {
    (measured - expected).abs() <= relative * expected.abs()
}

/// At a held drive the junction sits where release from the vesicle meets reuptake and binding meets unbinding, so
/// the effect is the closed form's at the pump drive alone, whatever the vagal traffic, and the force is `PImax E`.
#[test]
fn at_a_held_drive_the_pumps_effect_and_force_meet_the_junctions_closed_form()
-> Result<(), InitializationFailure> {
    let expected = effect(REST_DRIVE);
    let readings = run(HELD, |body, session| {
        let (effect_row, force_row) = (
            algebraic(body, Receptor::CARD, None),
            algebraic(body, Musculoskeletal::CARD, Some("pump_force")),
        );
        let first = (0.0, now(&session, effect_row), now(&session, force_row));
        let session = until(session, 1.0);
        [first, (1.0, now(&session, effect_row), now(&session, force_row))]
    })?;
    for (at, measured, force) in readings {
        assert!(
            close(measured, expected, 1e-9),
            "at {at} s the effect is {measured}, the closed form at the held drive {expected}"
        );
        assert!(
            close(force, PIMAX * expected, 1e-9),
            "at {at} s the pump's force is {force}, PImax times the closed form {}",
            PIMAX * expected
        );
    }
    Ok(())
}
/// The breath starts at once and the drive steps to its peak, and the effect follows within a tenth of a second: the
/// junction's slowest mode is about 31 ms, so 0.1 s leaves about 4% of the step. Late in inspiration the drive holds
/// at its peak and the effect meets the closed form there.
#[test]
fn the_pumps_effect_follows_a_step_in_the_drive_within_a_tenth_of_a_second()
-> Result<(), InitializationFailure> {
    let (low, high) = (effect(REST_DRIVE), effect(PEAK));
    let (stepped, late) = run(STEPPED, |body, session| {
        let effect_row = algebraic(body, Receptor::CARD, None);
        let session = until(session, 0.1);
        let stepped = now(&session, effect_row);
        let session = until(session, 1.5);
        (stepped, now(&session, effect_row))
    })?;
    let gap = (stepped - high).abs();
    assert!(
        gap <= 0.1 * (high - low),
        "0.1 s after the step the effect is {gap} from the closed form at the peak, of a step of {}",
        high - low
    );
    assert!(
        close(late, high, 1e-9),
        "late in inspiration the effect is {late}, the closed form at the peak {high}"
    );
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
            close(latched, PEAK * depth, 4.0 * f64::EPSILON),
            "at a drive scale of {scale}, with a bend of {bend}, an intercept of {intercept} and a width of {width}, \
             the latched peak is {latched}, the peak times the depth factor {}",
            PEAK * depth
        );
        assert!(
            close(advanced, RATE * rate, 1e-9),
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
        close(late, high, 1e-9),
        "late in inspiration the effect is {late}, the closed form at the latched peak {high}, and at the packet's \
         peak {unscaled}"
    );
    Ok(())
}
