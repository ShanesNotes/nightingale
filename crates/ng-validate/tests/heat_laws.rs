//! Staged closed-form checks for ticket 12's thermal, thermostat, skin vascular and airway-heat laws.
//! Each test evaluates `whole_body()`'s compiled kernels through `InitializationSystem::stage_residuals` (plus a tiny
//! synthetic `tissue_heat` session for the live evaporation forcing) with no whole-body admission solve, so the 26
//! law-form mutants replay in seconds instead of minutes.

use core::f64::consts::LN_2;
use core::num::NonZeroU64;
use ng_contract::*;
use ng_record::Step;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const WATER_PER_VOLUME: f64 = 55_508.0;
const PARTIAL_VOLUME: f64 = 1.0 / WATER_PER_VOLUME;

// Synthetic constants matching `crates/ng-validate/src/body/packet.rs`.
const THERMAL_ZERO: f64 = 273.15;
const SKIN_CAPACITY: f64 = 1.7e8;
const SKIN_REFERENCE: f64 = 307.15;
const SKIN_CONDUCTANCE: f64 = 1.4e5;
const RADIANT_CONDUCTANCE: f64 = 1.4e5;
const CONVECTIVE_CONDUCTANCE: f64 = 7.6e4;
const STILL_AIR_SPEED: f64 = 1.0;
const AIR_SPEED_WIDTH: f64 = 0.2;
const CLOTHING_CONDUCTANCE: f64 = 1.7e5;
const CLOTHING_VAPOUR_CONDUCTANCE: f64 = 1.8e5;
const LEWIS_RELATION: f64 = 2.2;
const DIFFUSION_WETTEDNESS: f64 = 0.06;
const LATENT_HEAT: f64 = 2.2e7 / WATER_PER_VOLUME;
const VAPOUR_REFERENCE: f64 = 7.50062;
const VAPOUR_A: f64 = 16.6536;
const VAPOUR_B: f64 = 4030.183;
const VAPOUR_C: f64 = 235.0 - THERMAL_ZERO;
const SWEAT_MAX: f64 = 0.1 * WATER_PER_VOLUME;
const SWEAT_WIDTH: f64 = 4.0;
const EVAPORATION_WIDTH: f64 = 1e3;
const SWEAT_FLOOR: f64 = 10.0 / WATER_PER_VOLUME;
const SWEAT_SLOPE: f64 = 40.0 / WATER_PER_VOLUME;
const COMMAND_WIDTH: f64 = 0.1;
const RELEASE_ACH: f64 = 0.04;
const RELEASE_NE: f64 = 0.005;
const BLOOD_HEAT: f64 = 1e5;
const START_VISCOSITY: f64 = 7.115_102_244_801_436;
const SKIN_RESISTANCE: f64 = 1.4 / (0.1 * WATER_PER_VOLUME);
const SKIN_TONE_GAIN: f64 = 6.0;
const SKIN_DILATOR_GAIN: f64 = 9.0;
const SKIN_WIDTH: f64 = 4.0;
const ROOM_PRESSURE: f64 = 700.0;
const DEAD_SPACE: f64 = 3_400.0;
const DEAD_SPACE_ELASTANCE: f64 = 6.4e-4;
const AIRWAY_CONDUCTANCE: f64 = 15_600.0;
const HEAD_WIDTH: f64 = 0.01;
const WATER_VOLUME: f64 = 24_000.0 / WATER_PER_VOLUME;

fn site<C: SiteClass>(key: &'static str) -> SiteId {
    let z = || Measure::new(0.0).expect("finite");
    AnatomyBuilder::new()
        .site::<C>(key, Position::new(z(), z(), z()))
        .id()
}

fn algebraic(owner: &'static str, local: &'static str, at: Context) -> RowKind {
    RowKind::Algebraic(Slot {
        law: LawName { owner, local },
        at,
    })
}

fn memory(owner: &'static str, local: &'static str) -> RowKind {
    RowKind::Memory(Slot {
        law: LawName { owner, local },
        at: Context::Body,
    })
}

fn amount(site: SiteId, species: Species, space: Space) -> RowKind {
    RowKind::Amount { site, species, space }
}

fn index(body: &CompiledBody, kind: RowKind) -> usize {
    body.rows()
        .iter()
        .position(|r| r.kind() == kind)
        .unwrap_or_else(|| panic!("no row {kind:?}"))
}

fn finite<U>(value: f64) -> Measure<U> {
    Measure::new(value).expect("finite")
}

fn smooth_max(a: f64, b: f64, width: f64) -> f64 {
    0.5 * (a + b + ((a - b) * (a - b) + width * width).sqrt())
}

fn smooth_min(a: f64, b: f64, width: f64) -> f64 {
    0.5 * (a + b - ((a - b) * (a - b) + width * width).sqrt())
}

#[derive(Clone, Copy)]
struct RoomSpec {
    air: f64,
    radiant: f64,
    humidity: f64,
    speed: f64,
    clothing: f64,
}

fn room_event(at: SimTime, spec: RoomSpec) -> BoundaryEvent {
    let mut tag = Vec::new();
    for x in [spec.air, spec.radiant, spec.humidity, spec.speed, spec.clothing] {
        tag.extend_from_slice(&x.to_bits().to_be_bytes());
    }
    tag.extend_from_slice(&at.nanoseconds().to_be_bytes());
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(&tag)),
        at,
        BoundaryInput::Room(Room {
            air: finite(spec.air),
            radiant: finite(spec.radiant),
            humidity: finite(spec.humidity),
            air_speed: finite(spec.speed),
            pressure: finite(760.0),
            oxygen: finite(0.21),
            carbon_dioxide: finite(0.0004),
            clothing: finite(spec.clothing),
        }),
    )
}

fn anchored_in_room(at: SimTime, spec: RoomSpec) -> Result<BoundaryPort, AdmissionError> {
    BoundaryPort::new(vec![
        body_awake(at),
        room_event(at, spec),
        body_clock(at),
        body_standing_intake(at, 18),
    ])
}

/// Evaluates `stage_residuals` on leg 0 at `at` in `spec` for each staged state vector, returning `(leg_step_s, res)`
/// where `leg_step_s = -res[CV::phase]` because every staged state fixes `CV::rate = 1.0` and `CV::phase = 0.0`.
fn eval_staged(
    body: &CompiledBody,
    packet: ParameterPacket<SyntheticFixture>,
    at: SimTime,
    spec: RoomSpec,
    each: &[Vec<(usize, f64)>],
) -> Result<Vec<(f64, Vec<f64>)>, InitializationFailure> {
    let lens = body_lens(body)?;
    let port = anchored_in_room(at, spec)?;
    let bound = body.bind(packet)?;
    let sys = body.initialization(bound, port, InitializationRequest::at(at).reading(&lens))?;
    let mut ws = sys.workspace();
    let leg = ws.legs_of(0)[0];
    let (stages, rows) = (ws.fitted_slots().start, body.rows().len());
    let rate = index(body, algebraic("CV", "rate", Context::Body));
    let phase = index(body, memory("CV", "phase"));
    let base = ws.unknowns_mut().to_vec();
    let mut out = Vec::with_capacity(each.len());
    for vals in each {
        ws.unknowns_mut().copy_from_slice(&base);
        for &(row, val) in [(rate, 1.0), (phase, 0.0)].iter().chain(vals.iter()) {
            for sl in (0..stages).filter(|sl| sl % rows == row) {
                ws.unknowns_mut()[sl] = val;
            }
        }
        let res = sys.stage_residuals(&ws, leg)?;
        let h = -res[phase];
        assert!(h > 0.0, "expected positive leg step, got {h}");
        out.push((h, res));
    }
    Ok(out)
}

fn antoine(temp: f64) -> f64 {
    VAPOUR_REFERENCE * exp(VAPOUR_A - VAPOUR_B / (temp + VAPOUR_C))
}

fn convective_conductance(speed: f64) -> f64 {
    let effective = smooth_max(speed, STILL_AIR_SPEED, AIR_SPEED_WIDTH);
    CONVECTIVE_CONDUCTANCE * (effective / STILL_AIR_SPEED).sqrt()
}

fn clothed(one_clo: f64, conductance: f64, clothing: f64) -> f64 {
    one_clo / (one_clo + conductance * clothing)
}

fn lead(value: Compensated) -> f64 {
    f64::from_bits(value.bits()[0])
}

fn independent_forcing(amplitude: f64) -> Result<f64, InitializationFailure> {
    const NOTE: &str = "evaporation forcing probe: synthetic";
    let z = || Measure::new(0.0).expect("finite");
    let origin = || Position::new(z(), z(), z());
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let (a, b) = (
        map.site::<VesselSegment>("a", origin()),
        map.site::<VesselSegment>("b", origin()),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    let body = assemble(Schema::new(map.finish()?)?, |mut body| {
        let wave = RateClass::new(RateBand::Wave, 3_600 * SECOND)?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), wave)
        });
        cv.transfer_along(&route, still);
        body.add(cv.finish());
        let (mut mt, _) = body.metabolism(None)?.parts();
        let key = ParameterKey::new;
        let scale = mt.parameter::<Dimensionless>(key("fixture.scale"), Admissible::finite());
        let wandering = mt.forcing(
            "evaporation variability",
            key("mt.evaporation-period"),
            key("mt.evaporation-amplitude"),
        );
        let factor = mt.algebraic::<Dimensionless>("factor", Admissible::finite());
        let law = mt.kernel(|mut k| {
            let (own, scale, drawn) = (k.algebraic(&factor), k.parameter(&scale), k.forcing(&wandering));
            let target = k.scale(scale, drawn);
            let residual = k.subtract(own, target);
            k.finish(residual, mt.every_mode(), wave)
        });
        mt.residual(&factor, law);
        body.add(mt.finish());
        body.compile()
    })?;
    let factor_id = body.rows()[index(&body, algebraic("MT", "factor", Context::Body))].id();
    let mut packet = ParameterPacket::new();
    packet.synthetic::<Dimensionless>(
        ParameterKey::new("fixture.scale"),
        Binding::Body,
        finite(1.0),
        NOTE,
    )?;
    packet.synthetic::<Time>(
        ParameterKey::new("mt.evaporation-period"),
        Binding::Body,
        finite(300.0),
        NOTE,
    )?;
    packet.synthetic::<Dimensionless>(
        ParameterKey::new("mt.evaporation-amplitude"),
        Binding::Body,
        finite(amplitude),
        NOTE,
    )?;
    packet.start_rest(
        &body,
        |kind| match kind {
            RowKind::Algebraic(_) => 1.0,
            _ => 100.0,
        },
        NOTE,
    )?;
    packet.within(ErrorScales::uniform(finite(1e-10), finite(1e-11))?);
    let core = ReferenceIntegrator::new(SECOND / 10);
    let store = MemoryStore::default();
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let port = BoundaryPort::new(Vec::new())?;
    let mut session = admit_solved(&body, packet, port, &core, &lens, &store)?.session;
    let target = SimTime::from_ns(SECOND);
    while session.record().accepted().time() < target {
        let mut attempt = session.step();
        session = loop {
            match attempt {
                Step::Accepted(next, _) => break next,
                Step::Refused(retrying) => attempt = retrying.retry(),
                Step::Faulted(faulted) => panic!("{:?}", faulted.fault()),
            }
        };
    }
    assert_eq!(session.record().accepted().time(), target);
    Ok(lead(session.record().accepted().value(factor_id)))
}

fn forcing_fixture() -> Result<CompiledBody, AdmissionError> {
    let z = || Measure::new(0.0).expect("finite");
    let origin = || Position::new(z(), z(), z());
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let skin_site = map.site::<TissueSite>("skin heat site", origin());
    let skin_bed = map.site::<CapillaryBed>("skin bed", origin());
    let skin_j = map.site::<Junction>("skin junction", origin());
    let vessel = map.site::<VesselSegment>("vessel", origin());
    map.serves(&skin_bed, Tissue::Skin);
    map.contain(root.id(), skin_site.id());
    map.contain(skin_site.id(), skin_bed.id());
    map.contain(root.id(), skin_j.id());
    map.contain(root.id(), vessel.id());
    map.supply(&skin_j, &[skin_bed.id()]);
    map.connect(Network::Vascular, vessel.id(), skin_bed.id());
    map.connect(Network::Vascular, skin_bed.id(), vessel.id());
    let mut schema = Schema::new(map.finish()?)?;
    schema.leave_out(Space::Cells, "one skin bed's interstitium and thermal store");
    schema.pool::<Energy>(root.id(), Space::Thermal)?;
    schema.pool::<Energy>(skin_site.id(), Space::Thermal)?;
    schema.pool::<Water>(skin_bed.id(), Space::Interstitium)?;
    schema.pool::<Sodium>(skin_bed.id(), Space::Interstitium)?;
    schema.pool::<Chloride>(skin_bed.id(), Space::Interstitium)?;
    schema.pool::<Acetylcholine>(skin_j.id(), Space::Cleft)?;
    schema.pool::<Acetylcholine>(skin_j.id(), Space::Bound)?;
    schema.process::<DryHeatLoss>(skin_site.id(), Space::Thermal)?;
    schema.process::<SkinEvaporativeHeat>(skin_site.id(), Space::Thermal)?;
    schema.process::<SkinEvaporation>(skin_bed.id(), Space::Interstitium)?;
    schema.process::<Sweat<Water>>(skin_bed.id(), Space::Interstitium)?;
    schema.process::<Sweat<Sodium>>(skin_bed.id(), Space::Interstitium)?;
    schema.process::<Sweat<Chloride>>(skin_bed.id(), Space::Interstitium)?;
    assemble(schema, |mut body| {
        let class = RateClass::new(RateBand::Reflex, SECOND)?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        body.add(cv.finish());
        let (mut mt, ports) = body.metabolism(None)?.parts();
        ng_metabolism::tissue_heat(&mut mt, &ports)?;
        body.add(mt.finish());
        let (mut rc, ports) = body.receptor()?.parts();
        let binding = ports.binding::<Junction, Acetylcholine>(&mut rc);
        let still_bind = rc.site_kernel(|mut k| {
            let zero = k.zero::<Rate<Acetylcholine>>();
            k.finish(zero, rc.every_mode(), class)
        });
        rc.transfer_at(&binding, still_bind);
        let output = ports.effect::<Junction, Acetylcholine>(&mut rc);
        let held =
            rc.parameter::<Dimensionless>(ParameterKey::new("fixture.ach-effect"), Admissible::nonnegative());
        let effect = rc.site_kernel(|mut k| {
            let val = k.parameter(&held);
            k.finish(val, rc.every_mode(), class)
        });
        rc.define_at(&output, effect);
        body.add(rc.finish());
        body.compile()
    })
}

fn run_forcing_step(
    body: &CompiledBody,
    room: RoomSpec,
    ach_effect: f64,
    amplitude: f64,
) -> Result<(f64, f64, f64), InitializationFailure> {
    type Capacity = Quotient<Energy, Temperature>;
    type HeatConductance = Quotient<Rate<Energy>, Temperature>;
    type LatentHeat = Quotient<Rate<Energy>, Rate<Water>>;
    const NOTE: &str = "evaporation forcing fixture: synthetic";

    let mut packet = ParameterPacket::new();
    let b = Binding::Body;
    let skin_site = Binding::Site(site::<TissueSite>("skin heat site"));
    packet.synthetic::<Temperature>(
        ParameterKey::new("mt.thermal-zero"),
        b,
        finite(THERMAL_ZERO),
        NOTE,
    )?;
    packet.synthetic::<Capacity>(ParameterKey::new("mt.core-capacity"), b, finite(4e9), NOTE)?;
    packet.synthetic::<Capacity>(
        ParameterKey::new("mt.tissue-capacity"),
        skin_site,
        finite(SKIN_CAPACITY),
        NOTE,
    )?;
    packet.synthetic::<HeatConductance>(
        ParameterKey::new("mt.heat-conductance"),
        skin_site,
        finite(SKIN_CONDUCTANCE),
        NOTE,
    )?;
    packet.synthetic::<HeatConductance>(
        ParameterKey::new("mt.radiant-conductance"),
        b,
        finite(RADIANT_CONDUCTANCE),
        NOTE,
    )?;
    packet.synthetic::<HeatConductance>(
        ParameterKey::new("mt.convective-conductance"),
        b,
        finite(CONVECTIVE_CONDUCTANCE),
        NOTE,
    )?;
    packet.synthetic::<Dimensionless>(
        ParameterKey::new("mt.still-air-speed"),
        b,
        finite(STILL_AIR_SPEED),
        NOTE,
    )?;
    packet.synthetic::<Dimensionless>(
        ParameterKey::new("mt.air-speed-width"),
        b,
        finite(AIR_SPEED_WIDTH),
        NOTE,
    )?;
    packet.synthetic::<Dimensionless>(ParameterKey::new("mt.air-speed-exponent"), b, finite(0.5), NOTE)?;
    packet.synthetic::<HeatConductance>(
        ParameterKey::new("mt.clothing-conductance"),
        b,
        finite(CLOTHING_CONDUCTANCE),
        NOTE,
    )?;
    packet.synthetic::<HeatConductance>(
        ParameterKey::new("mt.clothing-vapour-conductance"),
        b,
        finite(CLOTHING_VAPOUR_CONDUCTANCE),
        NOTE,
    )?;
    packet.synthetic::<Quotient<Temperature, Pressure>>(
        ParameterKey::new("mt.lewis-relation"),
        b,
        finite(LEWIS_RELATION),
        NOTE,
    )?;
    packet.synthetic::<Dimensionless>(
        ParameterKey::new("mt.diffusion-wettedness"),
        b,
        finite(DIFFUSION_WETTEDNESS),
        NOTE,
    )?;
    packet.synthetic::<Time>(ParameterKey::new("mt.evaporation-period"), b, finite(300.0), NOTE)?;
    packet.synthetic::<Dimensionless>(
        ParameterKey::new("mt.evaporation-amplitude"),
        b,
        finite(amplitude),
        NOTE,
    )?;
    packet.synthetic::<LatentHeat>(ParameterKey::new("mt.latent-heat"), b, finite(LATENT_HEAT), NOTE)?;
    packet.synthetic::<Pressure>(
        ParameterKey::new("mt.vapour-reference"),
        b,
        finite(VAPOUR_REFERENCE),
        NOTE,
    )?;
    packet.synthetic::<Dimensionless>(ParameterKey::new("mt.vapour-a"), b, finite(VAPOUR_A), NOTE)?;
    packet.synthetic::<Temperature>(ParameterKey::new("mt.vapour-b"), b, finite(VAPOUR_B), NOTE)?;
    packet.synthetic::<Temperature>(ParameterKey::new("mt.vapour-c"), b, finite(VAPOUR_C), NOTE)?;
    packet.synthetic::<Rate<Water>>(
        ParameterKey::new("mt.sweat-gland-maximal-rate"),
        b,
        finite(SWEAT_MAX),
        NOTE,
    )?;
    packet.synthetic::<Deviation<Temperature>>(
        ParameterKey::new("mt.sweat-width"),
        b,
        finite(SWEAT_WIDTH),
        NOTE,
    )?;
    packet.synthetic::<Reference<Temperature>>(
        ParameterKey::new("ns.skin-reference"),
        b,
        finite(SKIN_REFERENCE),
        NOTE,
    )?;
    packet.synthetic::<Dimensionless>(ParameterKey::new("mt.ln-two"), b, finite(LN_2), NOTE)?;
    packet.synthetic::<Rate<Energy>>(
        ParameterKey::new("mt.evaporation-width"),
        b,
        finite(EVAPORATION_WIDTH),
        NOTE,
    )?;
    packet.synthetic::<Quotient<Sodium, Water>>(
        ParameterKey::new("mt.sweat-sodium-floor"),
        b,
        finite(SWEAT_FLOOR),
        NOTE,
    )?;
    packet.synthetic::<Quotient<Sodium, Water>>(
        ParameterKey::new("mt.sweat-sodium-slope"),
        b,
        finite(SWEAT_SLOPE),
        NOTE,
    )?;
    packet.synthetic::<Quotient<Chloride, Water>>(
        ParameterKey::new("mt.sweat-chloride-floor"),
        b,
        finite(SWEAT_FLOOR),
        NOTE,
    )?;
    packet.synthetic::<Quotient<Chloride, Water>>(
        ParameterKey::new("mt.sweat-chloride-slope"),
        b,
        finite(SWEAT_SLOPE),
        NOTE,
    )?;
    packet.synthetic::<Dimensionless>(
        ParameterKey::new("fixture.ach-effect"),
        b,
        finite(ach_effect),
        NOTE,
    )?;

    packet.start_rest(
        body,
        |kind| match kind {
            RowKind::Amount {
                site,
                species: Species::Energy,
                space: Space::Thermal,
            } if site.key() == "body" => 4e9 * (310.15 - THERMAL_ZERO),
            RowKind::Amount {
                species: Species::Energy,
                space: Space::Thermal,
                ..
            } => SKIN_CAPACITY * (309.15 - THERMAL_ZERO),
            RowKind::Amount {
                species: Species::Water,
                ..
            } => 1_000.0 * WATER_PER_VOLUME,
            RowKind::Amount { .. } => 1_000.0,
            RowKind::Algebraic(slot) if slot.law.local == "core_temperature" => 310.15,
            RowKind::Algebraic(slot) if slot.law.local == "tissue_temperature" => 309.15,
            RowKind::Algebraic(slot) if slot.law.local == "effect acetylcholine" => ach_effect,
            _ => 0.0,
        },
        NOTE,
    )?;
    packet.within(ErrorScales::uniform(finite(1e-10), finite(1e-11))?);

    let core = ReferenceIntegrator::new(SECOND / 10);
    let store = MemoryStore::default();
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let origin = SimTime::from_ns(0);
    let port = BoundaryPort::new(vec![room_event(origin, room)])?;
    let mut session = admit_solved(body, packet, port, &core, &lens, &store)?.session;
    let target = SimTime::from_ns(SECOND);
    while session.record().accepted().time() < target {
        let mut attempt = session.step();
        session = loop {
            match attempt {
                Step::Accepted(next, _) => break next,
                Step::Refused(retrying) => attempt = retrying.retry(),
                Step::Faulted(faulted) => panic!("{:?}", faulted.fault()),
            }
        };
    }
    assert_eq!(session.record().accepted().time(), target);
    let view = session.record().accepted();
    let skin_id = body.rows()[index(
        body,
        algebraic(
            "MT",
            "tissue_temperature",
            Context::Site(site::<TissueSite>("skin heat site")),
        ),
    )]
    .id();
    let sweat_id = body.rows()[index(body, algebraic("MT", "sweat rate", Context::Body))].id();
    let evap_id = body.rows()[index(body, algebraic("MT", "evaporation", Context::Body))].id();
    Ok((
        lead(view.value(skin_id)),
        lead(view.value(sweat_id)),
        lead(view.value(evap_id)),
    ))
}

#[test]
fn tissue_heat_conduction_and_dry_loss_match_their_forms() -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let skin_site = site::<TissueSite>("skin heat site");
    let skin_thermal = index(&body, amount(skin_site, Species::Energy, Space::Thermal));
    let core_temp = index(&body, algebraic("MT", "core_temperature", Context::Body));
    let skin_temp = index(
        &body,
        algebraic("MT", "tissue_temperature", Context::Site(skin_site)),
    );
    let skin_inflow = index(
        &body,
        algebraic(
            "CV",
            "circulation",
            Context::Edge {
                from: site::<VesselSegment>("systemic arteries"),
                to: site::<CapillaryBed>("skin bed"),
            },
        ),
    );
    let evap = index(&body, algebraic("MT", "evaporation", Context::Body));

    let still_room = RoomSpec {
        air: 296.15,
        radiant: 300.15,
        humidity: 0.5,
        speed: 1.0,
        clothing: 0.8,
    };
    let windy_room = RoomSpec {
        air: 294.15,
        radiant: 302.15,
        humidity: 0.5,
        speed: 15.0,
        clothing: 1.1,
    };

    // Stage a finite positive skin_temp so Antoine vapour pressure stays defined while reading the residual.
    let staged_heat = 8.0e7;
    let guess_t = 300.0;
    let runs = eval_staged(
        &body,
        body_packet(&body)?,
        anchor_moment(),
        still_room,
        &[vec![(skin_thermal, staged_heat), (skin_temp, guess_t)]],
    )?;
    let t_skin = guess_t - runs[0].1[skin_temp];
    let want_t = THERMAL_ZERO + staged_heat / SKIN_CAPACITY;
    assert!(
        (t_skin - want_t).abs() <= 1e-11 * want_t,
        "skin temperature {t_skin:e}, expected {want_t:e}"
    );

    // Hold inflow and evaporation at zero so only conduction changes with T_core.
    let base_temp = 306.15;
    let delta_t = 4.0;
    let cond_runs = eval_staged(
        &body,
        body_packet(&body)?,
        anchor_moment(),
        still_room,
        &[
            vec![
                (core_temp, base_temp),
                (skin_temp, base_temp),
                (skin_inflow, 0.0),
                (evap, 0.0),
            ],
            vec![
                (core_temp, base_temp + delta_t),
                (skin_temp, base_temp),
                (skin_inflow, 0.0),
                (evap, 0.0),
            ],
        ],
    )?;
    let r0 = -cond_runs[0].1[skin_thermal] / cond_runs[0].0;
    let r1 = -cond_runs[1].1[skin_thermal] / cond_runs[1].0;
    let want_cond = SKIN_CONDUCTANCE * delta_t;
    assert!(
        ((r1 - r0) - want_cond).abs() <= 1e-10 * want_cond.abs(),
        "conduction delta {:e}, expected {want_cond:e}",
        r1 - r0
    );

    // With core_temp == skin_temp, inflow = 0 and evap = 0, skin_thermal residual is purely dry heat loss.
    for room in [still_room, windy_room] {
        let dry_runs = eval_staged(
            &body,
            body_packet(&body)?,
            anchor_moment(),
            room,
            &[vec![
                (core_temp, base_temp),
                (skin_temp, base_temp),
                (skin_inflow, 0.0),
                (evap, 0.0),
            ]],
        )?;
        let loss = dry_runs[0].1[skin_thermal] / dry_runs[0].0;
        let h_c = convective_conductance(room.speed);
        let bare = RADIANT_CONDUCTANCE * (base_temp - room.radiant) + h_c * (base_temp - room.air);
        let want_dry = bare * clothed(CLOTHING_CONDUCTANCE, RADIANT_CONDUCTANCE + h_c, room.clothing);
        assert!(
            (loss - want_dry).abs() <= 1e-10 * want_dry.abs(),
            "dry heat loss {loss:e}, expected {want_dry:e}"
        );
    }
    Ok(())
}

#[test]
fn skin_evaporation_sweat_and_salts_match_their_forms() -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let skin_site = site::<TissueSite>("skin heat site");
    let skin_bed = site::<CapillaryBed>("skin bed");
    let skin_junction = site::<Junction>("skin junction");
    let skin_thermal = index(&body, amount(skin_site, Species::Energy, Space::Thermal));
    let skin_water = index(&body, amount(skin_bed, Species::Water, Space::Interstitium));
    let skin_na = index(&body, amount(skin_bed, Species::Sodium, Space::Interstitium));
    let skin_cl = index(&body, amount(skin_bed, Species::Chloride, Space::Interstitium));
    let skin_temp = index(
        &body,
        algebraic("MT", "tissue_temperature", Context::Site(skin_site)),
    );
    let core_temp = index(&body, algebraic("MT", "core_temperature", Context::Body));
    let skin_inflow = index(
        &body,
        algebraic(
            "CV",
            "circulation",
            Context::Edge {
                from: site::<VesselSegment>("systemic arteries"),
                to: skin_bed,
            },
        ),
    );
    let ach_effect = index(
        &body,
        algebraic(
            Receptor::CARD,
            "effect acetylcholine",
            Context::Site(skin_junction),
        ),
    );
    let sweat_row = index(&body, algebraic("MT", "sweat rate", Context::Body));
    let evap_row = index(&body, algebraic("MT", "evaporation", Context::Body));

    let humid_room = RoomSpec {
        air: 306.15,
        radiant: 306.15,
        humidity: 0.75,
        speed: 1.0,
        clothing: 0.6,
    };

    let warm_skin = 309.15;
    let felt = 0.25;
    let sweat_runs = eval_staged(
        &body,
        body_packet_with_steady_evaporation(&body)?,
        anchor_moment(),
        humid_room,
        &[vec![(skin_temp, warm_skin), (ach_effect, felt), (sweat_row, 0.0)]],
    )?;
    let got_sweat = -sweat_runs[0].1[sweat_row];
    let want_sweat = SWEAT_MAX * felt * exp(LN_2 * (warm_skin - SKIN_REFERENCE) / SWEAT_WIDTH);
    assert!(
        (got_sweat - want_sweat).abs() <= 1e-11 * want_sweat,
        "sweat rate {got_sweat:e}, expected {want_sweat:e}"
    );

    // Choose high_sweat so E_rsw > E_max in the humid room, making unevaporated sweat nonzero and distinct from E_sk.
    let h_c = convective_conductance(humid_room.speed);
    let e_max = LEWIS_RELATION
        * h_c
        * (antoine(warm_skin) - humid_room.humidity * antoine(humid_room.air))
        * clothed(CLOTHING_VAPOUR_CONDUCTANCE, h_c, humid_room.clothing);
    let high_sweat = 2.0 * e_max / LATENT_HEAT;
    let e_rsw = LATENT_HEAT * high_sweat;
    let taken = smooth_min(e_rsw, e_max, EVAPORATION_WIDTH);
    let want_evap = DIFFUSION_WETTEDNESS * e_max + (1.0 - DIFFUSION_WETTEDNESS) * taken;

    let steady_runs = eval_staged(
        &body,
        body_packet_with_steady_evaporation(&body)?,
        anchor_moment(),
        humid_room,
        &[
            vec![
                (core_temp, warm_skin),
                (skin_temp, warm_skin),
                (skin_inflow, 0.0),
                (sweat_row, 0.0),
                (evap_row, 0.0),
            ],
            vec![
                (core_temp, warm_skin),
                (skin_temp, warm_skin),
                (skin_inflow, 0.0),
                (sweat_row, high_sweat),
                (evap_row, 0.0),
            ],
            vec![
                (core_temp, warm_skin),
                (skin_temp, warm_skin),
                (skin_inflow, 0.0),
                (sweat_row, high_sweat),
                (evap_row, want_evap),
            ],
        ],
    )?;
    let got_evap = -steady_runs[1].1[evap_row];
    assert!(
        (got_evap - want_evap).abs() <= 1e-10 * want_evap,
        "evaporation {got_evap:e}, expected {want_evap:e}"
    );

    let th1 = steady_runs[1].1[skin_thermal] / steady_runs[1].0;
    let th2 = steady_runs[2].1[skin_thermal] / steady_runs[2].0;
    let heat_delta = th2 - th1;
    assert!(
        (heat_delta - want_evap).abs() <= 1e-10 * want_evap,
        "evaporative heat delta {heat_delta:e}, expected {want_evap:e}"
    );
    let w1 = steady_runs[1].1[skin_water] / steady_runs[1].0;
    let w2 = steady_runs[2].1[skin_water] / steady_runs[2].0;
    let water_delta = w2 - w1;
    assert!(
        (water_delta * LATENT_HEAT - heat_delta).abs() <= 1e-12 * heat_delta.abs(),
        "evaporated water delta {water_delta:e} against heat {heat_delta:e} over latent heat {LATENT_HEAT:e}"
    );

    // Hold evap_row at zero while varying sweat_row so unevaporated sweat water and sweat salts isolate from evaporation.
    let w0 = steady_runs[0].1[skin_water] / steady_runs[0].0;
    let want_unevap = (e_rsw - taken) / LATENT_HEAT;
    let base_unevap = -smooth_min(0.0, e_max, EVAPORATION_WIDTH) / LATENT_HEAT;
    assert!(
        ((w1 - w0) - (want_unevap - base_unevap)).abs() <= 1e-10 * want_unevap.abs(),
        "unevaporated water delta {:e}, expected {:e}",
        w1 - w0,
        want_unevap - base_unevap
    );

    let want_salt = high_sweat * (SWEAT_FLOOR + SWEAT_SLOPE * high_sweat / SWEAT_MAX);
    for (name, row) in [("sodium", skin_na), ("chloride", skin_cl)] {
        let s0 = steady_runs[0].1[row] / steady_runs[0].0;
        let s1 = steady_runs[1].1[row] / steady_runs[1].0;
        assert!(
            ((s1 - s0) - want_salt).abs() <= 1e-10 * want_salt,
            "sweat {name} delta {:e}, expected {want_salt:e}",
            s1 - s0
        );
    }

    // Live forcing requires a post-admission Session; admission holds forcings at 1.0.
    // Read the seeded forcing independently so neither run can validate an altered forcing law against itself.
    let factor = independent_forcing(0.5)?;
    assert!(
        (factor - 1.0).abs() > 1e-3,
        "independent evaporation forcing factor {factor:e} did not move off 1.0"
    );
    let fixture = forcing_fixture()?;
    for ach in [0.0, 0.5] {
        let (skin_t, sweat_r, evap_r) = run_forcing_step(&fixture, humid_room, ach, 0.5)?;
        let e_max_t = LEWIS_RELATION
            * h_c
            * (antoine(skin_t) - humid_room.humidity * antoine(humid_room.air))
            * clothed(CLOTHING_VAPOUR_CONDUCTANCE, h_c, humid_room.clothing);
        let taken_t = smooth_min(LATENT_HEAT * sweat_r, e_max_t, EVAPORATION_WIDTH);
        let want_t = factor * DIFFUSION_WETTEDNESS * e_max_t + (1.0 - DIFFUSION_WETTEDNESS) * taken_t;
        assert!(
            (evap_r - want_t).abs() <= 1e-9 * want_t,
            "evaporation at ach={ach} with forcing {evap_r:e}, expected {want_t:e}"
        );
    }
    Ok(())
}

#[test]
fn thermostat_commands_and_skin_junction_release_match_their_forms() -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let skin_site = site::<TissueSite>("skin heat site");
    let core_temp = index(&body, algebraic("MT", "core_temperature", Context::Body));
    let skin_temp = index(
        &body,
        algebraic("MT", "tissue_temperature", Context::Site(skin_site)),
    );
    let set_point = index(&body, memory("NS", "thermostat set point"));
    let sudomotor = index(&body, algebraic("NS", "sudomotor command", Context::Body));
    let constrictor = index(&body, algebraic("NS", "constrictor command", Context::Body));
    let shiver = index(&body, algebraic("NS", "shiver command", Context::Body));

    let room = RoomSpec {
        air: 298.15,
        radiant: 298.15,
        humidity: 0.5,
        speed: 1.0,
        clothing: 0.6,
    };

    let sp = 310.15;
    let cmd_runs = eval_staged(
        &body,
        body_packet(&body)?,
        anchor_moment(),
        room,
        &[
            vec![
                (core_temp, sp + 0.5),
                (set_point, sp),
                (skin_temp, 309.15),
                (sudomotor, 0.0),
                (constrictor, 0.0),
                (shiver, 0.0),
            ],
            vec![
                (core_temp, sp - 0.5),
                (set_point, sp),
                (skin_temp, 301.15),
                (sudomotor, 0.0),
                (constrictor, 0.0),
                (shiver, 0.0),
            ],
        ],
    )?;
    for ((core_t, skin_t), (_, res)) in [(sp + 0.5, 309.15), (sp - 0.5, 301.15)]
        .into_iter()
        .zip(&cmd_runs)
    {
        for (name, row, warm, dc, ds, th) in [
            ("sudomotor", sudomotor, true, 1.0, 10.0, 1.0),
            ("constrictor", constrictor, false, 1.0, 4.0, -0.5),
            ("shiver", shiver, false, 1.0, 4.0, -1.0),
        ] {
            let load = (core_t - sp) / dc + (skin_t - SKIN_REFERENCE) / ds;
            let past = if warm { load - th } else { th - load };
            let want = smooth_max(past, 0.0, COMMAND_WIDTH);
            let got = -res[row];
            assert!(
                (got - want).abs() <= 1e-11 * (1.0 + want),
                "{name} command got {got:e}, expected {want:e}"
            );
        }
    }

    // Staging cleft = 0 zeroes reuptake so vesicle residuals measure release alone.
    let skin_j = site::<Junction>("skin junction");
    let ach_ves = index(&body, amount(skin_j, Species::Acetylcholine, Space::Vesicle));
    let ach_cleft = index(&body, amount(skin_j, Species::Acetylcholine, Space::Cleft));
    let ne_ves = index(&body, amount(skin_j, Species::Norepinephrine, Space::Vesicle));
    let ne_cleft = index(&body, amount(skin_j, Species::Norepinephrine, Space::Cleft));
    let vagal = index(&body, algebraic("NS", "vagal traffic", Context::Body));
    let pump = index(&body, memory("NS", "pump drive"));
    let symp = index(&body, algebraic("NS", "sympathetic traffic", Context::Body));

    let rel_runs = eval_staged(
        &body,
        body_packet(&body)?,
        anchor_moment(),
        room,
        &[vec![
            (ach_ves, 100.0),
            (ach_cleft, 0.0),
            (ne_ves, 100.0),
            (ne_cleft, 0.0),
            (vagal, 0.2),
            (pump, 0.3),
            (sudomotor, 0.7),
            (symp, 0.15),
            (constrictor, 0.85),
        ]],
    )?;
    let (h, res) = &rel_runs[0];
    let got_ach = res[ach_ves] / h;
    let want_ach = RELEASE_ACH * 100.0 * 0.7;
    assert!(
        (got_ach - want_ach).abs() <= 1e-10 * want_ach,
        "skin ach release {got_ach:e}, expected {want_ach:e}"
    );
    let got_ne = res[ne_ves] / h;
    let want_ne = RELEASE_NE * 100.0 * (0.15 + 0.85);
    assert!(
        (got_ne - want_ne).abs() <= 1e-10 * want_ne,
        "skin ne release {got_ne:e}, expected {want_ne:e}"
    );
    Ok(())
}

#[test]
fn skin_blood_carriage_and_arteriole_opening_match_their_forms() -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let arteries = site::<VesselSegment>("systemic arteries");
    let skin_bed = site::<CapillaryBed>("skin bed");
    let skin_site = site::<TissueSite>("skin heat site");
    let skin_j = site::<Junction>("skin junction");

    let skin_thermal = index(&body, amount(skin_site, Species::Energy, Space::Thermal));
    let core_temp = index(&body, algebraic("MT", "core_temperature", Context::Body));
    let skin_temp = index(
        &body,
        algebraic("MT", "tissue_temperature", Context::Site(skin_site)),
    );
    let skin_inflow = index(
        &body,
        algebraic(
            "CV",
            "circulation",
            Context::Edge {
                from: arteries,
                to: skin_bed,
            },
        ),
    );
    let evap = index(&body, algebraic("MT", "evaporation", Context::Body));
    let p_art = index(&body, algebraic("CV", "blood pressure", Context::Site(arteries)));
    let p_skin = index(&body, algebraic("CV", "blood pressure", Context::Site(skin_bed)));
    let visc = index(&body, algebraic("HC", "viscosity", Context::Body));
    let debt = index(
        &body,
        algebraic("MT", "oxygen_debt_per_bed", Context::Site(skin_bed)),
    );
    let ach_eff = index(
        &body,
        algebraic(Receptor::CARD, "effect acetylcholine", Context::Site(skin_j)),
    );
    let ne_eff = index(
        &body,
        algebraic(Receptor::CARD, "effect norepinephrine", Context::Site(skin_j)),
    );
    let skin_exp = index(
        &body,
        algebraic("CV", "skin arteriole exponent", Context::Site(skin_bed)),
    );

    let room = RoomSpec {
        air: 298.15,
        radiant: 298.15,
        humidity: 0.5,
        speed: 1.0,
        clothing: 0.6,
    };

    let (t_core, t_skin, flow) = (310.15, 305.15, 12.0 * WATER_PER_VOLUME);
    let car_runs = eval_staged(
        &body,
        body_packet(&body)?,
        anchor_moment(),
        room,
        &[
            vec![
                (core_temp, t_core),
                (skin_temp, t_skin),
                (skin_inflow, 0.0),
                (evap, 0.0),
            ],
            vec![
                (core_temp, t_core),
                (skin_temp, t_skin),
                (skin_inflow, flow),
                (evap, 0.0),
            ],
        ],
    )?;
    let r0 = -car_runs[0].1[skin_thermal] / car_runs[0].0;
    let r1 = -car_runs[1].1[skin_thermal] / car_runs[1].0;
    let want_carriage = BLOOD_HEAT * PARTIAL_VOLUME * flow * (t_core - t_skin);
    assert!(
        ((r1 - r0) - want_carriage).abs() <= 1e-10 * want_carriage,
        "blood heat carriage {:e}, expected {want_carriage:e}",
        r1 - r0
    );

    let warm_skin = 309.15;
    let (e_ach, e_ne) = (0.4, 0.2);
    let exp_runs = eval_staged(
        &body,
        body_packet(&body)?,
        anchor_moment(),
        room,
        &[vec![
            (skin_temp, warm_skin),
            (ach_eff, e_ach),
            (ne_eff, e_ne),
            (skin_exp, 0.0),
        ]],
    )?;
    let got_exp = -exp_runs[0].1[skin_exp];
    let flow_runs = eval_staged(
        &body,
        body_packet(&body)?,
        anchor_moment(),
        room,
        &[vec![
            (p_art, 100.0),
            (p_skin, 20.0),
            (visc, START_VISCOSITY),
            (debt, 0.0),
            (skin_temp, warm_skin),
            (ach_eff, e_ach),
            (ne_eff, e_ne),
            (skin_exp, got_exp),
            (skin_inflow, 0.0),
        ]],
    )?;
    let got_flow = -flow_runs[0].1[skin_inflow];
    let got_res = 80.0 / got_flow;
    let base_res = SKIN_RESISTANCE * (1.0 + SKIN_TONE_GAIN * e_ne);
    let opening = (1.0 + SKIN_DILATOR_GAIN * e_ach) * exp(LN_2 * (warm_skin - SKIN_REFERENCE) / SKIN_WIDTH);
    let want_res = base_res / opening;
    assert!(
        (got_res - want_res).abs() <= 1e-10 * want_res,
        "skin arteriole resistance {got_res:e}, expected {want_res:e}"
    );
    Ok(())
}

#[test]
fn airway_heat_and_room_vapour_match_their_forms() -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let airway = site::<TissueSite>("conducting airway");
    let airway_thermal = index(&body, amount(airway, Species::Energy, Space::Thermal));
    let core_temp = index(&body, algebraic("MT", "core_temperature", Context::Body));
    let airway_temp = index(
        &body,
        algebraic("MT", "tissue_temperature", Context::Site(airway)),
    );
    let mixing_share = index(&body, algebraic("NS", "mixing_share", Context::Body));
    let aw_o2 = index(&body, amount(airway, Species::Oxygen, Space::Gas));
    let aw_co2 = index(&body, amount(airway, Species::CarbonDioxide, Space::Gas));
    let aw_n2 = index(&body, amount(airway, Species::NitrogenGas, Space::Gas));
    let aw_w = index(&body, amount(airway, Species::Water, Space::Gas));

    // Distinct air vs radiant temperatures and intermediate humidity catch every room-vapour mutant.
    let room = RoomSpec {
        air: 303.15,
        radiant: 293.15,
        humidity: 0.4,
        speed: 1.0,
        clothing: 0.6,
    };

    let t = 310.15;
    // Point 1 has V = 2000 < DEAD_SPACE (inward bulk flow dominates); point 2 has V = 5000 > DEAD_SPACE (outward).
    let points = [
        (400.0, 100.0, 1_500.0, 0.005 * WATER_PER_VOLUME),
        (1_000.0, 250.0, 3_750.0, 0.015 * WATER_PER_VOLUME),
    ];
    let each: Vec<_> = points
        .iter()
        .map(|&(o2, co2, n2, w)| {
            vec![
                (core_temp, t),
                (airway_temp, t),
                (mixing_share, 0.0),
                (aw_o2, o2),
                (aw_co2, co2),
                (aw_n2, n2),
                (aw_w, w),
            ]
        })
        .collect();
    let runs = eval_staged(&body, body_packet(&body)?, anchor_moment(), room, &each)?;

    let vapour = room.humidity * antoine(room.air);
    let room_share = vapour / (ROOM_PRESSURE - vapour);
    for ((o2, co2, n2, w), (h, res)) in points.into_iter().zip(&runs) {
        let vol = o2 + co2 + n2;
        let head = DEAD_SPACE_ELASTANCE * (DEAD_SPACE - vol);
        let inward = smooth_max(head, 0.0, HEAD_WIDTH);
        let outward = smooth_max(-head, 0.0, HEAD_WIDTH);
        let share = (WATER_VOLUME * w) / vol;
        let leaving = (AIRWAY_CONDUCTANCE * outward * share) / WATER_VOLUME;
        let entering = (AIRWAY_CONDUCTANCE * inward * room_share) / WATER_VOLUME;
        let want_heat = LATENT_HEAT * (leaving - entering);
        let got_heat = res[airway_thermal] / h;
        assert!(
            (got_heat - want_heat).abs() <= 1e-10 * want_heat.abs(),
            "airway heat {got_heat:e}, expected {want_heat:e}"
        );
    }
    Ok(())
}
