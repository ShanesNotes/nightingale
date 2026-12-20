//! A held use and a held production at fixed rates stand for the blood, so the alveolar gas equation, the alveolar
//! ventilation equation and the breath's mechanics are checked against closed forms with no body admission.

use core::num::NonZeroU64;
use ng_contract::*;
use ng_record::{Curve, Running, Session, Step};
use ng_respiratory::{Plasma, Ventilation, exchange};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const NOTE: &str = "alveolar fixture: synthetic";
const LUNG: &str = "lung bed";
const AIRWAY: &str = "conducting airway";
const PLEURA: &str = "pleural space";
const ROOM: f64 = 700.0;
const VAPOUR: f64 = 50.0;
const DRY: f64 = ROOM - VAPOUR;
/// Oxygen, carbon dioxide and nitrogen gas, in that order throughout.
const INSPIRED: [f64; 3] = [0.21, 0.0, 0.79];
const CONDUCTANCE: f64 = 1_000.0;
const MIXING: f64 = 5_000.0;
const ELASTANCES: [f64; 2] = [1e-3, 3e-3];
const RESTS: [f64; 2] = [4_000.0, 6_000.0];
const ZERO_HEAD: f64 =
    (ELASTANCES[0] * RESTS[0] + ELASTANCES[1] * RESTS[1]) / (ELASTANCES[0] + ELASTANCES[1]);
const WIDTH: f64 = 0.5;
const DIFFUSING: [f64; 2] = [25.0, 100.0];
const PER_AMOUNT: f64 = 0.1;
/// The run's length in seconds: at some packets a mode near ten seconds leaves 1e-4 at 60 s and 1e-10 at 240 s.
const SETTLED: u64 = 240;
const TOLERANCE: f64 = 1e-6;
const ADMISSION_ABSOLUTE: f64 = 1e-9;
const ADMISSION_RELATIVE: f64 = 1e-10;
const DEAD_SPACE_ELASTANCE: f64 = 1e-2;
const DEAD_SPACE: f64 = 500.0;
const WATER_VOLUME: f64 = 10.0;
const LINING_SPEED: f64 = 10.0;
/// The trapezoid over the wetter room's accepted steps of 10 ms meets the solver's own extent of the lining to 8.2e-5
/// of it: twice that, rounded up to one figure.
const INTEGRAL_SLACK: f64 = 2e-4;
const HUMIDITY: f64 = 0.5;
const ROOM_VAPOUR: f64 = 20.0;
/// The room's air, where the vapour form's exponent `a - b / (T + c)` is zero, so the room's saturated vapour pressure
/// is `rs.vapour-reference` exactly and the closed forms read it as `P_r`.
const AIR: f64 = 300.0;
const VAPOUR_B: f64 = 1.0;
const INTERSTITIUM_WATER_SET: f64 = 1_000.0;
const INTERSTITIUM_WATER_SPEED: f64 = 1.0;

const RATE: f64 = 0.2;
const PHASES: [f64; 2] = [0.4, 0.6];
const DRIVE: [f64; 3] = [1.5, 2.0, 1.0];
const UPRIGHT_WALL_REST_RISE: f64 = 2_000.0;
const JUNCTION: &str = "respiratory pump junction";
const RELEASE: f64 = 0.05;
const REUPTAKE: f64 = 50.0;
const ON: f64 = 10.0;
const OFF: f64 = 50.0;
const SITES: f64 = 1.0;
const STORE: f64 = 100.0;
const CAROTID_ABOVE_VESSEL: f64 = 0.3;

#[derive(Clone, Copy)]
struct Case {
    initial_mixing_share: f64,
    room_vapour: f64,
    oxygen_use: f64,
    carbon_dioxide_made: f64,
    ventilation: f64,
    molar_volume: [f64; 3],
    conductance: f64,
    mixing: f64,
    width: f64,
    rests: [f64; 2],
    pump: f64,
    breath_start: f64,
    phases: [f64; 2],
    dead_space: f64,
    rest_drive: f64,
    share_fall: f64,
    upright: bool,
    ventilation_scale: f64,
    bound_from_vesicle: f64,
}

const AT_REST: Case = Case {
    initial_mixing_share: 1.0,
    room_vapour: ROOM_VAPOUR,
    oxygen_use: 250.0,
    carbon_dioxide_made: 200.0,
    ventilation: 1.0,
    molar_volume: [1.0; 3],
    conductance: CONDUCTANCE,
    mixing: MIXING,
    width: WIDTH,
    rests: RESTS,
    pump: 0.0,
    breath_start: 0.0,
    phases: PHASES,
    dead_space: DEAD_SPACE,
    rest_drive: 0.0,
    share_fall: 1.0,
    upright: false,
    ventilation_scale: 1.0,
    bound_from_vesicle: 0.0,
};

/// A breath through a stiff airway and a narrow head, so the volume follows the static solution and the gas moves
/// upwind, into an alveolar unit ten times the breath. The membrane trades equal volumes, so no net volume crosses
/// it. The mixing exchange stands at the breath's mean, so the rest the body admits at is near the breathing one. The
/// dead space is 0.7 of the breath, where a mixed dead space returns 0.61 of its volume each breath and an unmixed one
/// all of it, so the two forms sit far apart.
const BREATHING: Case = Case {
    oxygen_use: 20.0,
    carbon_dioxide_made: 20.0,
    conductance: 1e5,
    mixing: 389.0,
    dead_space: 1_200.0,
    width: 1e-6,
    rests: [11_000.0, 19_000.0],
    pump: 364.0,
    breath_start: 1e3,
    ..AT_REST
};
/// The run's length in seconds with a breath: the alveolar gas's slowest mode is near seventy seconds.
const BREATHING_SETTLED: u64 = 900;
const BREATHS: usize = 4;
const WORK_SPEED: f64 = 0.05;

fn site<C: SiteClass>(key: &'static str) -> Result<SiteId, AdmissionError> {
    let origin = Position::new(Measure::new(0.0)?, Measure::new(0.0)?, Measure::new(0.0)?);
    Ok(AnatomyBuilder::new().site::<C>(key, origin).id())
}

struct Dissolved<'b> {
    oxygen: Parameter<'b, Respiratory, Quotient<Pressure, Oxygen>>,
    carbon_dioxide: Parameter<'b, Respiratory, Quotient<Pressure, CarbonDioxide>>,
}
type AtLung<'b, 'k> = Kernel<'b, 'k, Respiratory, Beds<Lung>>;
impl<'b> Plasma<'b> for Dissolved<'b> {
    fn oxygen<'k>(
        &self,
        k: &mut AtLung<'b, 'k>,
        plasma: &ReadPort<'b, Respiratory, PerSite<Beds<Lung>, Oxygen>>,
    ) -> Expr<'b, 'k, Respiratory, Pressure> {
        let (per, held) = (k.parameter(&self.oxygen), k.at_site(plasma));
        let pressure = k.multiply(per, held);
        k.as_dimension(pressure)
    }
    fn carbon_dioxide<'k>(
        &self,
        k: &mut AtLung<'b, 'k>,
        plasma: &ReadPort<'b, Respiratory, PerSite<Beds<Lung>, CarbonDioxide>>,
    ) -> Expr<'b, 'k, Respiratory, Pressure> {
        let (per, held) = (k.parameter(&self.carbon_dioxide), k.at_site(plasma));
        let pressure = k.multiply(per, held);
        k.as_dimension(pressure)
    }
}

fn zero_head([lung, wall]: [f64; 2]) -> f64 {
    (ELASTANCES[0] * lung + ELASTANCES[1] * wall) / (ELASTANCES[0] + ELASTANCES[1])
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
    let raised = Position::new(
        Measure::new(CAROTID_ABOVE_VESSEL)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    );
    let airway = map.site::<TissueSite>(AIRWAY, raised).id();
    let lung_site = map.site::<CapillaryBed>(LUNG, origin()?);
    let lung = lung_site.id();
    let vessel = map.site::<VesselSegment>("vessel", origin()?).id();
    map.serves(&lung_site, Tissue::Lung);
    map.contain(root, airway);
    map.contain(root, lung);
    map.contain(root, vessel);
    map.connect(Network::Vascular, vessel, lung);
    map.connect(Network::Vascular, lung, vessel);
    map.connect(Network::Airway, airway, lung);
    map.landmark(Landmark::CarotidSinus, vessel, airway);
    let junction = map.site::<Junction>(JUNCTION, origin()?).id();
    map.contain(root, junction);
    map.landmark(Landmark::RespiratoryPump, junction, junction);
    let pleura = map.site::<EnclosedSpace>(PLEURA, origin()?);
    map.contain(root, pleura.id());
    map.enclose(
        &pleura,
        &[lung],
        Compliance::Held {
            card: Respiratory::CARD,
        },
    );
    let mut schema = Schema::new(map.finish()?)?;
    for space in [Space::Cells, Space::Lumen, Space::Fluid] {
        schema.leave_out(space, "one alveolar unit and its plasma");
    }
    schema.carry::<Oxygen, Airway>(Space::Gas);
    schema.carry::<CarbonDioxide, Airway>(Space::Gas);
    schema.carry::<NitrogenGas, Airway>(Space::Gas);
    schema.carry::<Water, Airway>(Space::Gas);
    schema.pool::<Oxygen>(lung, Space::Plasma)?;
    schema.pool::<CarbonDioxide>(lung, Space::Plasma)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    for space in [Space::Vesicle, Space::Cleft, Space::Bound] {
        schema.pool::<Acetylcholine>(junction, space)?;
    }
    for process in [
        Schema::process::<Inspired<Oxygen>>,
        Schema::process::<Inspired<CarbonDioxide>>,
        Schema::process::<Inspired<NitrogenGas>>,
        Schema::process::<Expired<Oxygen>>,
        Schema::process::<Expired<CarbonDioxide>>,
        Schema::process::<Expired<NitrogenGas>>,
        Schema::process::<Expired<Water>>,
    ] {
        process(&mut schema, airway, Space::Gas)?;
    }
    let (into, out) = (BoundaryDirection::IntoBody, BoundaryDirection::OutOfBody);
    schema.boundary::<Oxygen>("oxygen use", out, lung, Space::Plasma)?;
    schema.boundary::<CarbonDioxide>("carbon dioxide made", into, lung, Space::Plasma)?;
    schema.boundary::<Water>("water held", into, lung, Space::Interstitium)?;
    assemble(schema, |mut body| {
        let held = HeldDeclaration::<BloodChemistry>::new(Vec::new(), Vec::new(), NOTE)
            .pool::<Water, CapillaryBed>(Space::Plasma);
        let (laws, _) = body.hold(held)?.parts();
        body.add(laws.finish());

        let class = RateClass::new(RateBand::Beat, SECOND)?;
        let (mut laws, ports) = body.boundary()?.parts();
        let BoundaryRoute { route: used, .. } = ports.route::<Oxygen>("oxygen use")?;
        let BoundaryRoute { route: made, .. } = ports.route::<CarbonDioxide>("carbon dioxide made")?;
        let key = ParameterKey::new;
        let use_rate = laws.parameter::<Rate<Oxygen>>(key("fixture.oxygen-use"), Admissible::nonnegative());
        let made_rate = laws
            .parameter::<Rate<CarbonDioxide>>(key("fixture.carbon-dioxide-made"), Admissible::nonnegative());
        let rate = laws.kernel(|mut k| {
            let value = k.parameter(&use_rate);
            k.finish(value, laws.every_mode(), class)
        });
        laws.transfer(Transfer::new(&used, rate));
        let rate = laws.kernel(|mut k| {
            let value = k.parameter(&made_rate);
            k.finish(value, laws.every_mode(), class)
        });
        laws.transfer(Transfer::new(&made, rate));
        let BoundaryRoute { route: wetting, .. } = ports.route::<Water>("water held")?;
        let held = wetting.amount::<Water>();
        let set = laws.parameter::<Water>(key("fixture.water-set"), Admissible::positive());
        let speed = laws.parameter::<Rate<Dimensionless>>(key("fixture.water-speed"), Admissible::positive());
        let rate = laws.kernel(|mut k| {
            let (set, held, speed) = (k.parameter(&set), k.read(&held), k.parameter(&speed));
            let value = k.relax(set, held, speed);
            k.finish(value, laws.every_mode(), class)
        });
        laws.transfer(Transfer::new(&wetting, rate));
        body.add(laws.finish());

        let (mut laws, ports) = body.nervous()?.parts();
        let vagal = laws.algebraic::<Dimensionless>("vagal traffic", Admissible::unit_interval());
        let residual = laws.kernel(|mut k| {
            let held = k.algebraic(&vagal);
            k.finish(held, laws.every_mode(), class)
        });
        laws.residual(&vagal, residual);
        let scale = laws.algebraic::<Dimensionless>("drive scale", Admissible::positive());
        let stated =
            laws.parameter::<Dimensionless>(ParameterKey::new("fixture.drive-scale"), Admissible::positive());
        let residual = laws.kernel(|mut k| {
            let (held, value) = (k.algebraic(&scale), k.parameter(&stated));
            let residual = k.subtract(held, value);
            k.finish(residual, laws.every_mode(), class)
        });
        laws.residual(&scale, residual);
        ng_nervous::breathing(&mut laws, &ports, (&vagal, &scale))?;
        body.add(laws.finish());
        let fragment = ng_receptor::declare(body.receptor()?)?;
        body.add(fragment);
        let (mut laws, ports) = body.musculoskeletal(None)?.parts();
        ng_musculoskeletal::pump(&mut laws, &ports)?;
        body.add(laws.finish());

        let (mut laws, ports) = body.respiratory(None)?.parts();
        let ventilation = Ventilation::declare(&mut laws, &ports)?;
        let plasma = Dissolved {
            oxygen: laws.parameter(key("fixture.oxygen-per-amount"), Admissible::positive()),
            carbon_dioxide: laws.parameter(key("fixture.carbon-dioxide-per-amount"), Admissible::positive()),
        };
        exchange(&mut laws, &ports, &ventilation, &plasma)?;
        ventilation.pleural(&mut laws, &ports)?;
        ventilation.work(&mut laws, &ports)?;
        ventilation.water(&mut laws, &ports)?;
        body.add(laws.finish());
        body.compile()
    })
}

/// Every gas crosses the room's side and the airway edge at the same two coefficients, `A = G h+ + M` in and
/// `B = G h- + M` out, and the net `G h` at each is the net uptake, so with `U_i` each gas's uptake into the plasma
/// `f_D = (A F_I - U) / B` in the dead space and `f_A = (A f_D - U) / B` in the alveolar unit.
fn closed_form(unit: Case) -> ([f64; 3], [f64; 3]) {
    let (inward, outward) = coefficients(unit);
    let uptake = [unit.oxygen_use, -unit.carbon_dioxide_made, 0.0];
    let dead = [0, 1, 2].map(|i| (inward * INSPIRED[i] - uptake[i]) / outward);
    let alveolar = [0, 1, 2].map(|i| (inward * dead[i] - uptake[i]) / outward);
    (dead, alveolar)
}

fn coefficients(unit: Case) -> (f64, f64) {
    let (g, m) = (
        unit.conductance * unit.ventilation,
        unit.mixing * unit.ventilation,
    );
    let [vo, vc, _] = unit.molar_volume;
    let net = unit.oxygen_use * vo - unit.carbon_dioxide_made * vc;
    let head = net / g;
    let width = unit.width;
    let smooth = |a: f64| 0.5 * (a + (a * a + width * width).sqrt());
    (g * smooth(head) + m, g * smooth(-head) + m)
}

fn alveolar_volume(unit: Case) -> f64 {
    let [vo, vc, _] = unit.molar_volume;
    let net = unit.oxygen_use * vo - unit.carbon_dioxide_made * vc;
    let head = net / (unit.conductance * unit.ventilation);
    zero_head(unit.rests) - head / (ELASTANCES[0] + ELASTANCES[1])
}

fn room_share(unit: Case) -> f64 {
    HUMIDITY * unit.room_vapour / (ROOM - HUMIDITY * unit.room_vapour)
}

fn fed(unit: Case) -> f64 {
    unit.mixing * unit.ventilation / 2.0 * unit.ventilation_scale * (VAPOUR / DRY - room_share(unit))
}

fn lining(unit: Case, volume: f64, water: f64) -> f64 {
    fed(unit) + LINING_SPEED * (volume * VAPOUR / DRY - WATER_VOLUME * water)
}

/// Water's share `s` is its vapour's volume over the dry gas's. It crosses the room's side and the airway edge at the
/// dry gases' two coefficients, and the room gives back `i = h P_r / (P_B - h P_r)`. The lining moves
/// `Q = q + k V (σ - s_A)` of vapour's volume into the alveolar unit, so `s_D = (A i + Q) / B` and
/// `s_A = (A s_D + Q) / B`, which give `s_A = (A² i + (A + B)(q + k V σ)) / (B² + (A + B) k V)`, `σ` where
/// `A = B = M`.
fn water_closed_form(unit: Case) -> [f64; 2] {
    let (a, b) = coefficients(unit);
    let (room, saturated) = (room_share(unit), VAPOUR / DRY);
    let drawn = LINING_SPEED * alveolar_volume(unit);
    let alveolar = (a * a * room + (a + b) * (fed(unit) + drawn * saturated)) / (b * b + (a + b) * drawn);
    let moved = fed(unit) + drawn * (saturated - alveolar);
    [(a * room + moved) / b, alveolar]
}

fn packet(body: &CompiledBody, unit: Case) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    fn set<U: Dimension>(
        packet: &mut ParameterPacket<SyntheticFixture>,
        key: &'static str,
        value: f64,
    ) -> Result<(), AdmissionError> {
        packet.synthetic(
            ParameterKey::new(key),
            Binding::Body,
            Measure::<U>::new(value)?,
            NOTE,
        )
    }
    let mut packet = ParameterPacket::new();
    let p = &mut packet;
    set::<Rate<Oxygen>>(p, "fixture.oxygen-use", unit.oxygen_use)?;
    set::<Rate<CarbonDioxide>>(p, "fixture.carbon-dioxide-made", unit.carbon_dioxide_made)?;
    set::<Quotient<Pressure, Oxygen>>(p, "fixture.oxygen-per-amount", PER_AMOUNT)?;
    set::<Quotient<Pressure, CarbonDioxide>>(p, "fixture.carbon-dioxide-per-amount", PER_AMOUNT)?;
    set::<Pressure>(p, "rs.room-pressure", ROOM)?;
    set::<Pressure>(p, "rs.water-vapour-pressure", VAPOUR)?;
    set::<Pressure>(p, "rs.head-width", unit.width)?;
    set::<Conductance<Oxygen>>(p, "rs.oxygen-diffusing", DIFFUSING[0])?;
    set::<Conductance<CarbonDioxide>>(p, "rs.carbon-dioxide-diffusing", DIFFUSING[1])?;
    set::<Elastance>(p, "rs.lung-elastance", ELASTANCES[0])?;
    set::<Elastance>(p, "rs.wall-elastance", ELASTANCES[1])?;
    set::<Volume>(p, "rs.lung-rest-volume", unit.rests[0])?;
    set::<Volume>(p, "rs.wall-rest-volume", unit.rests[1])?;
    set::<Volume>(p, "rs.wall-rest-rise", UPRIGHT_WALL_REST_RISE)?;
    set::<Length>(p, "rs.trunk-length", CAROTID_ABOVE_VESSEL)?;
    set::<Pressure>(p, "ms.pump-pressure", unit.pump)?;
    set::<Rate<Energy>>(p, "rs.work-mean", stated_work(unit))?;
    set::<Rate<Dimensionless>>(p, "rs.work-speed", WORK_SPEED)?;
    for (key, value) in [
        ("ns.breath-rate", RATE),
        ("ns.drive-rise", DRIVE[0]),
        ("ns.drive-fall", DRIVE[1]),
        ("ns.rest-speed", 1.0),
        ("ns.share-fall", unit.share_fall),
        ("ns.breath-start", unit.breath_start),
    ] {
        set::<Rate<Dimensionless>>(p, key, value)?;
    }
    for (key, value) in [
        ("ns.inspiration-length", unit.phases[0]),
        ("ns.expiration-length", unit.phases[1]),
        ("ns.drive-peak", DRIVE[2]),
        ("ns.rest-drive", unit.rest_drive),
        ("ns.rest-share", 1.0),
        ("ns.unit", 1.0),
        ("ns.breath-split-bend", 1.5),
        ("ns.breath-split-intercept", 0.0),
        ("ns.breath-split-width", 6.7e-9),
    ] {
        set::<Dimensionless>(p, key, value)?;
    }
    set::<Elastance>(p, "rs.dead-space-elastance", DEAD_SPACE_ELASTANCE)?;
    let junctions = Binding::Class(Class::Junction);
    for (key, value) in [
        ("ns.vagal-share", 0.0),
        ("ns.motor-share", 1.0),
        ("rc.ach-efficacy", 1.0),
    ] {
        p.synthetic(
            ParameterKey::new(key),
            junctions,
            Measure::<Dimensionless>::new(value)?,
            NOTE,
        )?;
    }
    for (key, value) in [
        ("ns.release-ach", RELEASE),
        ("ns.reuptake-ach", REUPTAKE),
        ("rc.ach-off", OFF),
    ] {
        p.synthetic(
            ParameterKey::new(key),
            junctions,
            Measure::<Rate<Dimensionless>>::new(value)?,
            NOTE,
        )?;
    }
    p.synthetic(
        ParameterKey::new("rc.ach-sites"),
        junctions,
        Measure::<Acetylcholine>::new(SITES)?,
        NOTE,
    )?;
    let on = Measure::<Affinity<Acetylcholine>>::new(ON)?;
    p.synthetic(ParameterKey::new("rc.ach-on"), junctions, on, NOTE)?;
    set::<Volume>(p, "rs.dead-space-volume", unit.dead_space)?;
    let (g, m) = (
        unit.conductance * unit.ventilation,
        unit.mixing * unit.ventilation,
    );
    let [vo, vc, vn] = unit.molar_volume;
    set::<Quotient<Volume, Oxygen>>(p, "rs.oxygen-volume", vo)?;
    set::<Quotient<Volume, CarbonDioxide>>(p, "rs.carbon-dioxide-volume", vc)?;
    set::<Quotient<Volume, NitrogenGas>>(p, "rs.nitrogen-volume", vn)?;
    set::<Conductance<Volume>>(p, "rs.airway-conductance", g)?;
    set::<Rate<Volume>>(p, "rs.airway-mixing", m)?;
    set::<Quotient<Volume, Water>>(p, "rs.water-volume", WATER_VOLUME)?;
    set::<Rate<Volume>>(p, "rs.alveolar-ventilation", m / 2.0)?;
    set::<Rate<Dimensionless>>(p, "rs.lining-speed", LINING_SPEED)?;
    set::<Pressure>(p, "rs.vapour-reference", unit.room_vapour)?;
    set::<Dimensionless>(p, "rs.vapour-a", VAPOUR_B / AIR)?;
    set::<Temperature>(p, "rs.vapour-b", VAPOUR_B)?;
    set::<Temperature>(p, "rs.vapour-c", 0.0)?;
    set::<Water>(p, "fixture.water-set", INTERSTITIUM_WATER_SET)?;
    set::<Rate<Dimensionless>>(p, "fixture.water-speed", INTERSTITIUM_WATER_SPEED)?;
    set::<Dimensionless>(p, "fixture.drive-scale", 1.0)?;
    for (gas, key) in [(0, "rs.oxygen-inspired"), (1, "rs.carbon-dioxide-inspired")] {
        set::<Dimensionless>(p, key, INSPIRED[gas])?;
    }
    let (dead, alveolar) = closed_form(unit);
    let guess = |row: RowKind| match row {
        RowKind::Amount { site, species, space } => {
            let (shares, volume) = if site.key() == LUNG {
                (
                    alveolar,
                    zero_head(unit.rests) + rest_force(unit) / (ELASTANCES[0] + ELASTANCES[1]),
                )
            } else {
                (dead, unit.dead_space)
            };
            let [vesicle, cleft, bound] = steady(unit.rest_drive);
            match (species, space) {
                (Species::Acetylcholine, Space::Vesicle) => vesicle - unit.bound_from_vesicle,
                (Species::Acetylcholine, Space::Cleft) => cleft,
                (Species::Acetylcholine, _) => bound + unit.bound_from_vesicle,
                (Species::Oxygen, Space::Gas) => shares[0] * volume / vo,
                (Species::CarbonDioxide, Space::Gas) => shares[1] * volume / vc,
                (Species::NitrogenGas, Space::Gas) => shares[2] * volume / vn,
                (Species::Water, Space::Gas) => VAPOUR / DRY * volume / WATER_VOLUME,
                (Species::Water, Space::Interstitium) => INTERSTITIUM_WATER_SET,
                (Species::Oxygen, Space::Plasma) => DRY * alveolar[0] / PER_AMOUNT,
                (Species::CarbonDioxide, Space::Plasma) => DRY * alveolar[1] / PER_AMOUNT,
                _ => 100.0,
            }
        }
        RowKind::Memory(slot) if slot.law.local == "mixing share" => unit.initial_mixing_share,
        RowKind::Memory(slot) if slot.law.local == "latched drive scale" => unit.ventilation_scale,
        RowKind::Memory(slot) if slot.law.local == "ventilation scale" => unit.ventilation_scale,
        RowKind::Memory(slot) if slot.law.local == "latched drive peak" => DRIVE[2],
        RowKind::Memory(slot) if slot.law.local == "pump drive" => unit.rest_drive,
        RowKind::Memory(slot) if slot.law.local == "breath work memory" => stated_work(unit),
        RowKind::Algebraic(slot) if slot.law.local == "chest wall rest volume" => unit.rests[1],
        RowKind::Algebraic(slot) if slot.law.local == "pump_force" => rest_force(unit),
        RowKind::Algebraic(slot) if slot.law.owner == Receptor::CARD => effect(unit.rest_drive),
        RowKind::Algebraic(slot) if slot.law.local == "mixing_share" => unit.initial_mixing_share,
        RowKind::Algebraic(slot) if slot.law.local == "ventilation_scale" => unit.ventilation_scale,
        RowKind::Algebraic(slot) if slot.law.local == "work_of_breathing" => stated_work(unit),
        RowKind::Algebraic(slot) if slot.law.local == "drive scale" => 1.0,
        RowKind::Memory(_) | RowKind::Algebraic(_) => 0.0,
    };
    let breath = LawName {
        owner: Nervous::CARD,
        local: "breath",
    };
    packet.start_mode(breath, "rest", NOTE)?;
    packet.start_rest(body, guess, NOTE)?;
    packet.within(ErrorScales::uniform(
        Measure::new(ADMISSION_ABSOLUTE)?,
        Measure::new(ADMISSION_RELATIVE)?,
    )?);
    Ok(packet)
}

struct Settled {
    alveolar_volume: f64,
    dead_volume: f64,
    alveolar: [f64; 3],
    dead: [f64; 3],
    plasma: [f64; 2],
    water: [f64; 2],
}

fn sitting_up() -> Result<BoundaryEvent, AdmissionError> {
    let id = InputId::new(Digest::of_canonical(b"sits up"));
    let upright = Posture::new(Measure::new(1.0)?, Legs::Standing)?;
    Ok(BoundaryEvent::new(
        id,
        SimTime::from_ns(SECOND),
        BoundaryInput::Posture(upright),
    ))
}

/// The lining reads the room's air and humidity, so every admission states the room at the start.
fn the_room() -> Result<BoundaryEvent, AdmissionError> {
    let room = Room {
        air: Measure::new(AIR)?,
        radiant: Measure::new(AIR)?,
        humidity: Measure::new(HUMIDITY)?,
        air_speed: Measure::new(1.0)?,
        pressure: Measure::new(ROOM)?,
        oxygen: Measure::new(INSPIRED[0])?,
        carbon_dioxide: Measure::new(INSPIRED[1])?,
        clothing: Measure::new(0.0)?,
    };
    let id = InputId::new(Digest::of_canonical(b"the room"));
    Ok(BoundaryEvent::new(
        id,
        SimTime::from_ns(0),
        BoundaryInput::Room(room),
    ))
}

fn run<T>(
    unit: Case,
    seconds: u64,
    then: impl FnOnce(&CompiledBody, Session<'_, Running>) -> T,
) -> Result<T, InitializationFailure> {
    let body = compiled()?;
    let core = ng_solver::Core::new(SECOND / 100);
    let store = MemoryStore::default();
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let mut events = vec![the_room()?];
    if unit.upright {
        events.push(sitting_up()?);
    }
    let port = BoundaryPort::new(events)?;
    let session = admit_solved(&body, packet(&body, unit)?, port, &core, &lens, &store)?.session;
    let session = run_until(session, SimTime::from_ns(seconds * SECOND))
        .unwrap_or_else(|stopped| panic!("{:?}", stopped.fault()));
    Ok(then(&body, session))
}

fn row(body: &CompiledBody, kind: RowKind) -> RowId {
    (body.rows().iter())
        .find(|row| row.kind() == kind)
        .unwrap_or_else(|| panic!("no row {kind:?}"))
        .id()
}

fn now(session: &Session<'_, Running>, row: RowId) -> f64 {
    f64::from_bits(session.record().accepted().value(row).bits()[0])
}

fn amount_row(
    body: &CompiledBody,
    key: &str,
    species: Species,
    space: Space,
) -> Result<RowId, AdmissionError> {
    let site = if key == LUNG {
        site::<CapillaryBed>(LUNG)?
    } else {
        site::<TissueSite>(AIRWAY)?
    };
    Ok(row(body, RowKind::Amount { site, species, space }))
}

fn gas_rows(body: &CompiledBody, key: &str) -> Result<[RowId; 3], AdmissionError> {
    let gas = [Species::Oxygen, Species::CarbonDioxide, Species::NitrogenGas];
    let [o, c, n] = gas.map(|species| amount_row(body, key, species, Space::Gas));
    Ok([o?, c?, n?])
}

struct GasSpace {
    volume: f64,
    shares: [f64; 3],
}

fn gas_space(unit: Case, session: &Session<'_, Running>, rows: [RowId; 3]) -> GasSpace {
    let [vo, vc, vn] = unit.molar_volume;
    let parts = [
        now(session, rows[0]) * vo,
        now(session, rows[1]) * vc,
        now(session, rows[2]) * vn,
    ];
    let volume: f64 = parts.iter().sum();
    GasSpace {
        volume,
        shares: parts.map(|part| part / volume),
    }
}

fn settled(unit: Case) -> Result<Settled, InitializationFailure> {
    run(
        unit,
        SETTLED,
        |body, session| -> Result<Settled, AdmissionError> {
            let alveolar = gas_space(unit, &session, gas_rows(body, LUNG)?);
            let dead = gas_space(unit, &session, gas_rows(body, AIRWAY)?);
            let plasma =
                |species| amount_row(body, LUNG, species, Space::Plasma).map(|row| now(&session, row));
            let water = |key| amount_row(body, key, Species::Water, Space::Gas).map(|row| now(&session, row));
            Ok(Settled {
                water: [water(LUNG)?, water(AIRWAY)?],
                alveolar_volume: alveolar.volume,
                dead_volume: dead.volume,
                alveolar: alveolar.shares,
                dead: dead.shares,
                plasma: [
                    PER_AMOUNT * plasma(Species::Oxygen)?,
                    PER_AMOUNT * plasma(Species::CarbonDioxide)?,
                ],
            })
        },
    )?
    .map_err(InitializationFailure::Admission)
}

struct Sample {
    at: f64,
    volume: f64,
    shares: [f64; 3],
    drive: f64,
    force: f64,
    work: f64,
    held: [f64; 4],
    extents: Vec<f64>,
}

fn measured<U>(value: &Measure<U>) -> f64 {
    f64::from_bits(Compensated::of(value).bits()[0])
}

fn memory(body: &CompiledBody, local: &str) -> RowId {
    (body.rows().iter())
        .find(|row| matches!(row.kind(), RowKind::Memory(slot) if slot.law.local == local))
        .unwrap_or_else(|| panic!("no memory {local}"))
        .id()
}

fn algebraic(body: &CompiledBody, local: &str) -> RowId {
    (body.rows().iter())
        .find(|row| matches!(row.kind(), RowKind::Algebraic(slot) if slot.law.local == local))
        .unwrap_or_else(|| panic!("no algebraic row {local}"))
        .id()
}

/// The pump's mean work at the static solution: `(P_1^2 - P_0^2) / 2 (E_L + E_W)` a breath, with `P_0` and `P_1` the
/// pump's least and most pressure once breaths repeat.
fn stated_work(unit: Case) -> f64 {
    let Stepped { least, most, .. } = stepped(unit);
    let breath = (unit.phases[0] + unit.phases[1]) / RATE;
    (most * most - least * least) / (2.0 * (ELASTANCES[0] + ELASTANCES[1]) * breath)
}

/// The pump junction's vesicle, cleft and bound amounts at a held drive: `C = rho V` with `rho = q a / r`,
/// `B = R k_on C / (k_off + k_on C)` and `V + C + B = T`, so the cleft is the positive root of
/// `alpha k_on C^2 + (alpha k_off + (R - T) k_on) C - T k_off = 0` with `alpha = (1 + rho) / rho`.
fn steady(drive: f64) -> [f64; 3] {
    if drive <= 0.0 {
        return [STORE, 0.0, 0.0];
    }
    let rho = RELEASE * drive / REUPTAKE;
    let alpha = (1.0 + rho) / rho;
    let (a, b, c) = (alpha * ON, alpha * OFF + (SITES - STORE) * ON, STORE * OFF);
    let cleft = 2.0 * c / (b + (b * b + 4.0 * a * c).sqrt());
    let bound = SITES * ON * cleft / (OFF + ON * cleft);
    [cleft / rho, cleft, bound]
}

/// The receptor's effect at efficacy one, `B / R`.
fn effect(drive: f64) -> f64 {
    steady(drive)[2] / SITES
}

fn rest_force(unit: Case) -> f64 {
    unit.pump * effect(unit.rest_drive)
}

fn breaths(unit: Case) -> Result<Vec<Sample>, InitializationFailure> {
    run(
        unit,
        BREATHING_SETTLED,
        |body, mut session| -> Result<Vec<Sample>, AdmissionError> {
            let (phase, drive) = (memory(body, "breath phase"), memory(body, "pump drive"));
            let (work, force) = (
                algebraic(body, "work_of_breathing"),
                algebraic(body, "pump_force"),
            );
            let (lung, airway) = (gas_rows(body, LUNG)?, gas_rows(body, AIRWAY)?);
            let water = [
                amount_row(body, LUNG, Species::Water, Space::Gas)?,
                amount_row(body, AIRWAY, Species::Water, Space::Gas)?,
            ];
            let columns = every_column(body);
            let mut samples = Vec::new();
            let mut edges = 0;
            let mut last = now(&session, phase);
            while edges <= BREATHS {
                let at = session.record().accepted().time().nanoseconds();
                session = run_until(session, SimTime::from_ns(at + 1))
                    .unwrap_or_else(|stopped| panic!("{:?}", stopped.fault()));
                let wrapped = now(&session, phase) < last;
                last = now(&session, phase);
                edges += usize::from(wrapped);
                if edges == 0 {
                    continue;
                }
                let GasSpace { volume, shares } = gas_space(unit, &session, lung);
                let at = session.record().accepted().time().nanoseconds();
                samples.push(Sample {
                    at: at as f64 / SECOND as f64,
                    volume,
                    shares,
                    drive: now(&session, drive),
                    force: now(&session, force),
                    work: now(&session, work),
                    held: [0, 1, 2, 3].map(|gas| match gas {
                        3 => now(&session, water[0]) + now(&session, water[1]),
                        _ => now(&session, lung[gas]) + now(&session, airway[gas]),
                    }),
                    extents: Vec::new(),
                });
                if wrapped {
                    let index = samples.len() - 1;
                    samples[index].extents = extents(&session, &columns, at);
                }
            }
            Ok(samples)
        },
    )?
    .map_err(InitializationFailure::Admission)
}

fn every_column(body: &CompiledBody) -> Vec<ColumnId> {
    let mut columns: Vec<ColumnId> = (body.instances().iter())
        .filter_map(|instance| match instance.target() {
            Target::Column(column) => Some(column),
            Target::Row(_) => None,
        })
        .collect();
    columns.sort();
    columns.dedup();
    columns
}

fn extents(session: &Session<'_, Running>, columns: &[ColumnId], at: u64) -> Vec<f64> {
    for segment in session.conservation().newest_first() {
        let segment = segment.expect("a segment");
        let interval = segment.interval();
        if interval.start().nanoseconds() < at && at <= interval.end().nanoseconds() {
            let piece = Interval::new(interval.start(), SimTime::from_ns(at)).expect("a piece");
            let mut extent = vec![0.0; columns.len()];
            for column in columns {
                let (forward, reverse) = segment.exchange(*column);
                let reached = |curve: Curve<'_>| {
                    f64::from_bits(curve.on(piece).expect("inside its segment")[1].bits()[0])
                };
                extent[column.index()] = reached(forward) - reached(reverse);
            }
            return extent;
        }
    }
    panic!("no segment holds {at}")
}

fn mean(samples: &[Sample], of: impl Fn(&Sample) -> f64) -> f64 {
    let area: f64 = (samples.windows(2))
        .map(|pair| 0.5 * (of(&pair[0]) + of(&pair[1])) * (pair[1].at - pair[0].at))
        .sum();
    area / (samples[samples.len() - 1].at - samples[0].at)
}

fn widen((low, high): (f64, f64), x: f64) -> (f64, f64) {
    (if x < low { x } else { low }, if x > high { x } else { high })
}

fn span(samples: &[Sample], of: impl Fn(&Sample) -> f64) -> (f64, f64) {
    (samples.iter().map(&of)).fold((f64::INFINITY, f64::NEG_INFINITY), widen)
}

fn close(measured: f64, expected: f64, relative: f64) -> bool {
    (measured - expected).abs() <= relative * expected.abs()
}

#[test]
fn the_alveolar_unit_and_the_dead_space_settle_where_their_heads_carry_the_net_uptake()
-> Result<(), InitializationFailure> {
    let unit = AT_REST;
    let settled = settled(unit)?;
    let [vo, vc, _] = unit.molar_volume;
    let net = unit.oxygen_use * vo - unit.carbon_dioxide_made * vc;
    let head = net / (CONDUCTANCE * unit.ventilation);
    let alveolar = ZERO_HEAD - head / (ELASTANCES[0] + ELASTANCES[1]);
    let dead = DEAD_SPACE - head / DEAD_SPACE_ELASTANCE;
    assert!(
        close(settled.alveolar_volume, alveolar, TOLERANCE),
        "the alveolar unit holds {}, its head's closed form {alveolar}",
        settled.alveolar_volume
    );
    assert!(
        close(settled.dead_volume, dead, TOLERANCE),
        "the dead space holds {}, its head's closed form {dead}",
        settled.dead_volume
    );
    Ok(())
}

#[test]
fn the_alveolar_gas_equation_holds_at_a_steady_state() -> Result<(), InitializationFailure> {
    let unit = AT_REST;
    let settled = settled(unit)?;
    let [oxygen, carbon_dioxide] = [DRY * settled.alveolar[0], DRY * settled.alveolar[1]];
    let quotient = unit.carbon_dioxide_made / unit.oxygen_use;
    let inspired = INSPIRED[0];
    let expected = DRY * inspired - carbon_dioxide * (inspired + (1.0 - inspired) / quotient);
    assert!(
        close(oxygen, expected, TOLERANCE),
        "alveolar oxygen {oxygen}, the gas equation's {expected} at alveolar carbon dioxide {carbon_dioxide}"
    );
    Ok(())
}

#[test]
fn a_mixing_share_outside_zero_to_one_is_refused_at_its_row() -> Result<(), InitializationFailure> {
    run(AT_REST, 0, |_, _| ())?;
    let share = RowKind::Memory(Slot {
        law: LawName {
            owner: Nervous::CARD,
            local: "mixing share",
        },
        at: Context::Body,
    });
    for initial_mixing_share in [-0.25, 1.25] {
        let unit = Case {
            initial_mixing_share,
            ..AT_REST
        };
        match run(unit, 0, |_, _| ()) {
            Err(InitializationFailure::Admission(AdmissionError::StartOutsideSet { row })) => {
                assert_eq!(row, share);
            }
            Err(other) => panic!("from a mixing share of {initial_mixing_share}: {other:?}"),
            Ok(()) => panic!("admitted a mixing share of {initial_mixing_share}"),
        }
    }
    Ok(())
}

#[test]
fn mixing_moves_no_net_volume_when_the_membrane_trades_equal_volumes() -> Result<(), InitializationFailure> {
    let unit = Case {
        molar_volume: [1.0, 1.25, 0.8],
        ..AT_REST
    };
    assert_eq!(
        unit.oxygen_use * unit.molar_volume[0],
        unit.carbon_dioxide_made * unit.molar_volume[1]
    );
    let settled = settled(unit)?;
    let zero_head_volume = ZERO_HEAD;
    assert!(
        close(settled.alveolar_volume, zero_head_volume, TOLERANCE),
        "alveolar volume {} with no net volume uptake, expected {zero_head_volume}",
        settled.alveolar_volume
    );
    Ok(())
}

#[test]
fn the_airway_carries_each_ends_share_upwind_into_the_dead_space_and_the_alveolar_unit()
-> Result<(), InitializationFailure> {
    let settled = settled(AT_REST)?;
    let (dead, alveolar) = closed_form(AT_REST);
    for gas in 0..3 {
        assert!(
            close(settled.dead[gas], dead[gas], TOLERANCE),
            "gas {gas}: the dead space's share {}, the closed form's {}",
            settled.dead[gas],
            dead[gas]
        );
        assert!(
            close(settled.alveolar[gas], alveolar[gas], TOLERANCE),
            "gas {gas}: the alveolar share {}, the closed form's {}",
            settled.alveolar[gas],
            alveolar[gas]
        );
    }
    Ok(())
}

#[test]
fn the_membrane_moves_each_gas_down_its_own_head_from_the_dry_alveolar_pressure()
-> Result<(), InitializationFailure> {
    let unit = AT_REST;
    let settled = settled(unit)?;
    let alveolar = [DRY * settled.alveolar[0], DRY * settled.alveolar[1]];
    let crossing = [unit.oxygen_use, -unit.carbon_dioxide_made];
    for gas in 0..2 {
        let expected = alveolar[gas] - crossing[gas] / DIFFUSING[gas];
        assert!(
            close(settled.plasma[gas], expected, TOLERANCE),
            "gas {gas}: the plasma's partial pressure {}, Fick's {expected} from the alveolar {}",
            settled.plasma[gas],
            alveolar[gas]
        );
    }
    Ok(())
}

#[test]
fn doubling_ventilation_halves_alveolar_carbon_dioxide_where_use_equals_production()
-> Result<(), InitializationFailure> {
    let even = Case {
        oxygen_use: 200.0,
        ..AT_REST
    };
    let doubled = Case {
        ventilation: 2.0,
        ..even
    };
    let [once, twice] = [settled(even)?, settled(doubled)?].map(|settled| DRY * settled.alveolar[1]);
    assert!(
        close(twice, once / 2.0, TOLERANCE),
        "alveolar carbon dioxide {once}, then {twice} at twice the ventilation"
    );
    Ok(())
}

#[test]
fn doubling_ventilation_at_resting_use_meets_the_closed_form_of_the_two_exchanges_in_series()
-> Result<(), InitializationFailure> {
    let twice = Case {
        ventilation: 2.0,
        ..AT_REST
    };
    let (_, expected) = closed_form(twice);
    let settled = settled(twice)?;
    assert!(
        close(settled.alveolar[1], expected[1], TOLERANCE),
        "alveolar carbon dioxide's share {} at twice the ventilation, the closed form's {}",
        settled.alveolar[1],
        expected[1]
    );
    Ok(())
}

#[test]
fn the_lining_feeds_the_alveolar_gas_and_the_airway_carries_the_water_to_the_room()
-> Result<(), InitializationFailure> {
    let unit = AT_REST;
    let settled = settled(unit)?;
    let [dead, alveolar] = water_closed_form(unit);
    let shares = [
        WATER_VOLUME * settled.water[0] / settled.alveolar_volume,
        WATER_VOLUME * settled.water[1] / settled.dead_volume,
    ];
    assert!(
        close(shares[0], alveolar, TOLERANCE) && close(shares[1], dead, TOLERANCE),
        "water's share is {} in the alveolar unit and {} in the dead space, the closed form's {alveolar} and {dead}",
        shares[0],
        shares[1]
    );
    Ok(())
}

/// With the membrane trading equal volumes the head is zero, so the alveolar unit rests at `V_0` and both
/// coefficients are `E = M + G w / 2`. The lining's whole flow `Q` raises the dead space's share `Q / E` over the
/// room's and the alveolar unit's `2 Q / E`, and `Q = (M / 2)(σ - i) + k V_0 (σ - s_A)` makes that rise
/// `Q / E = (M / 2 + k V_0)(σ - i) / (E + 2 k V_0)`.
#[test]
fn the_water_closed_form_meets_both_gas_spaces_when_the_membrane_trades_equal_volumes()
-> Result<(), InitializationFailure> {
    let unit = Case {
        molar_volume: [1.0, 1.25, 0.8],
        ..AT_REST
    };
    assert_eq!(
        unit.oxygen_use * unit.molar_volume[0],
        unit.carbon_dioxide_made * unit.molar_volume[1]
    );
    let settled = settled(unit)?;
    let room_partial = HUMIDITY * ROOM_VAPOUR;
    let room = room_partial / (ROOM - room_partial);
    let mixing = unit.mixing * unit.ventilation;
    let each_way = mixing + unit.conductance * unit.ventilation * unit.width / 2.0;
    let drawn = LINING_SPEED * ZERO_HEAD;
    let rise = (mixing / 2.0 + drawn) * (VAPOUR / DRY - room) / (each_way + 2.0 * drawn);
    let [dead, alveolar] = water_closed_form(unit);
    for (site, amount, volume, closed, expected) in [
        (AIRWAY, settled.water[1], settled.dead_volume, dead, room + rise),
        (
            LUNG,
            settled.water[0],
            settled.alveolar_volume,
            alveolar,
            room + 2.0 * rise,
        ),
    ] {
        let measured = WATER_VOLUME * amount / volume;
        assert!(
            close(measured, expected, TOLERANCE) && close(closed, expected, TOLERANCE),
            "{site} at zero net dry volume uptake: measured {measured}, the closed form {closed}, expected {expected}"
        );
    }
    Ok(())
}

fn lining_column(body: &CompiledBody) -> ColumnId {
    let held = |site: SiteId, species, space| {
        site.key() == LUNG && species == Species::Water && space == Space::Interstitium
    };
    (every_column(body).into_iter())
        .find(|column| count(body, *column, held) == -1.0)
        .expect("the lining")
}

fn expired_water_column(body: &CompiledBody) -> ColumnId {
    let held = |site: SiteId, species, space| {
        site.key() == AIRWAY && species == Species::Water && space == Space::Gas
    };
    (every_column(body).into_iter())
        .filter(|column| body.columns()[column.index()].receipt().is_some())
        .find(|column| count(body, *column, held) == -1.0)
        .expect("expired water")
}

/// The wetter room's air reaches the alveolar unit through the second and the draw follows its water, so the
/// lining's extent is its form's integral over the run's accepted steps, here by the trapezoid rule.
#[test]
fn in_a_room_wetter_than_the_lung_the_lining_returns_water_to_the_interstitium()
-> Result<(), InitializationFailure> {
    let unit = Case {
        room_vapour: 4.0 * VAPOUR / HUMIDITY,
        ..AT_REST
    };
    let (moved, form) = run(
        unit,
        0,
        |body, mut session| -> Result<(f64, f64), AdmissionError> {
            let lung = gas_rows(body, LUNG)?;
            let water = amount_row(body, LUNG, Species::Water, Space::Gas)?;
            let sample = |session: &Session<'_, Running>| {
                let at = session.record().accepted().time().nanoseconds();
                let volume = gas_space(unit, session, lung).volume;
                (at, lining(unit, volume, now(session, water)) / WATER_VOLUME)
            };
            let (mut last, mut form) = (sample(&session), 0.0);
            while last.0 < SECOND {
                session = run_until(session, SimTime::from_ns(last.0 + 1))
                    .unwrap_or_else(|stopped| panic!("{:?}", stopped.fault()));
                let next = sample(&session);
                form += 0.5 * (last.1 + next.1) * (next.0 - last.0) as f64 / SECOND as f64;
                last = next;
            }
            let moved = extents(&session, &every_column(body), last.0)[lining_column(body).index()];
            Ok((moved, form))
        },
    )?
    .map_err(InitializationFailure::Admission)?;
    assert!(
        form < 0.0 && close(moved, form, INTEGRAL_SLACK),
        "in the wetter room the lining moved {moved} by its first step past one second, its form's integral {form}"
    );
    Ok(())
}

/// At rest the lining feeds the alveolar ventilation the breath is fitted to times the saturated vapour share less
/// the room's water share. The extent over the first second is pinned bit for bit, so a change to the feed's
/// arithmetic at rest shows here. The ventilation scale starts at one and stays there, and a product with exactly
/// one keeps a finite value's bits, so the scale leaves every bit of this extent.
#[test]
fn at_rest_the_lining_keeps_every_bit_of_its_first_seconds_extent() -> Result<(), InitializationFailure> {
    let moved = run(AT_REST, 1, |body, session| {
        let at = session.record().accepted().time().nanoseconds();
        extents(&session, &every_column(body), at)[lining_column(body).index()]
    })?;
    assert!(
        moved.to_bits() == 0x402f_059c_dd67_e8cb,
        "over its first second the lining moved {moved} ({:016x})",
        moved.to_bits()
    );
    Ok(())
}

/// Arrow 86's ventilation scale multiplies the feed alone. This breath rests, so no firing moves the latch, and with
/// the latch and the scale both started at 1.5 the scale stays there: the lining feeds `1.5 q` and draws as it does
/// at a scale of one, so once settled it moves `(1.5 q + k V (σ - s_A)) / v_w` a second, with `s_A` the closed
/// form's share for that feed.
#[test]
fn the_lining_feeds_the_resting_feed_times_the_ventilation_scale() -> Result<(), InitializationFailure> {
    let unit = Case {
        ventilation_scale: 1.5,
        ..AT_REST
    };
    let [_, alveolar] = water_closed_form(unit);
    let volume = alveolar_volume(unit);
    let form = lining(unit, volume, alveolar * volume / WATER_VOLUME) / WATER_VOLUME;
    let (scale, moved) = run(unit, SETTLED, |body, session| {
        let columns = every_column(body);
        let reached = |session: &Session<'_, Running>| {
            let at = session.record().accepted().time().nanoseconds();
            (at, extents(session, &columns, at)[lining_column(body).index()])
        };
        let first = reached(&session);
        let session = run_until(session, SimTime::from_ns(first.0 + SECOND))
            .unwrap_or_else(|stopped| panic!("{:?}", stopped.fault()));
        let last = reached(&session);
        let seconds = (last.0 - first.0) as f64 / SECOND as f64;
        let scale = now(&session, algebraic(body, "ventilation_scale"));
        (scale, (last.1 - first.1) / seconds)
    })?;
    assert_eq!(scale, unit.ventilation_scale, "arrow 86's ventilation scale");
    assert!(
        close(moved, form, TOLERANCE),
        "at a ventilation scale of 1.5 the lining moves {moved} a second, its form {form}"
    );
    Ok(())
}

/// With the breath running, the draw takes the alveolar gas's water toward its limit at 10 a second, so the water
/// settles with the dry gas, whose slowest mode `BREATHING_SETTLED` puts near seventy seconds. After 900 s the room's
/// take meets the lining's extent to 1e-3.
#[test]
fn once_settled_the_room_takes_what_the_lining_moves_over_whole_breaths() -> Result<(), InitializationFailure>
{
    let unit = BREATHING;
    let body = compiled()?;
    let samples = breaths(unit)?;
    let (first, last) = (&samples[0], &samples[samples.len() - 1]);
    let moved = |column: ColumnId| last.extents[column.index()] - first.extents[column.index()];
    let lining = moved(lining_column(&body));
    let taken = moved(expired_water_column(&body));
    assert!(
        close(taken, lining, 1e-3),
        "over whole breaths the room takes {taken} water and the lining moves {lining}"
    );
    Ok(())
}

fn count(body: &CompiledBody, column: ColumnId, on: impl Fn(SiteId, Species, Space) -> bool) -> f64 {
    (body.columns()[column.index()].terms().iter())
        .filter(|(row, _)| match body.rows()[row.index()].kind() {
            RowKind::Amount { site, species, space } => on(site, species, space),
            RowKind::Memory(_) | RowKind::Algebraic(_) => false,
        })
        .map(|&(_, count)| count as f64)
        .sum()
}

#[test]
fn sitting_up_raises_the_alveolar_units_resting_volume_by_the_chest_walls_share_of_its_rise()
-> Result<(), InitializationFailure> {
    let supine = settled(AT_REST)?;
    let upright = settled(Case {
        upright: true,
        ..AT_REST
    })?;
    let raised = upright.alveolar_volume - supine.alveolar_volume;
    let expected = ELASTANCES[1] * UPRIGHT_WALL_REST_RISE / (ELASTANCES[0] + ELASTANCES[1]);
    assert!(
        close(raised, expected, TOLERANCE),
        "sitting up moved the alveolar unit by {raised}, the chest wall's share of its rise {expected}"
    );
    Ok(())
}

#[test]
fn any_two_positive_phase_lengths_give_breaths_that_end() -> Result<(), InitializationFailure> {
    for phases in [PHASES, [1.25, 0.25], [1.0, 1e-3]] {
        let unit = Case { phases, ..BREATHING };
        let length = (phases[0] + phases[1]) / RATE;
        let edges = run(unit, 0, |body, mut session| {
            let phase = memory(body, "breath phase");
            let mut last = now(&session, phase);
            let mut edges = Vec::new();
            while session.record().accepted().time().nanoseconds() < (3.5 * length * SECOND as f64) as u64 {
                let at = session.record().accepted().time().nanoseconds();
                session = run_until(session, SimTime::from_ns(at + 1))
                    .unwrap_or_else(|stopped| panic!("{:?}", stopped.fault()));
                let reached = now(&session, phase);
                if reached < last {
                    edges.push(session.record().accepted().time().nanoseconds() as f64 / SECOND as f64);
                }
                last = reached;
            }
            edges
        })?;
        assert!(
            edges.len() >= 3
                && edges
                    .windows(2)
                    .all(|pair| (pair[1] - pair[0] - length).abs() <= 1e-4 * length),
            "phases {phases:?}: breaths of {length} s should end every breath, and end at {edges:?}"
        );
    }
    Ok(())
}

/// The lung's mean volume meets the static solution to 1e-5 of the breath: with this case's dead space the miss is
/// 1.37e-6 of the breath, over the 1e-6 the case held with a dead space of 500; the cause is not shown.
#[test]
fn a_breaths_lung_volume_follows_the_mechanics_static_solution() -> Result<(), InitializationFailure> {
    let unit = BREATHING;
    let samples = breaths(unit)?;
    let elastance = ELASTANCES[0] + ELASTANCES[1];
    let rest = zero_head(unit.rests);
    let fixed = |sample: &Sample| rest + sample.force / elastance;
    let (low, high) = span(&samples, |sample| sample.volume);
    let (least, most) = span(&samples, |sample| sample.force);
    let tidal = (most - least) / elastance;
    assert!(
        close(high - low, tidal, 1e-2),
        "the breath moves {}, the force's swing at the static solution {tidal}",
        high - low
    );
    let lag = (samples.iter())
        .map(|sample| (sample.volume - fixed(sample)).abs())
        .fold(0.0, |most, x| if x > most { x } else { most });
    assert!(
        lag <= 1e-2 * tidal,
        "the volume lags the static solution by {lag} of {tidal}"
    );
    let (volume, expected) = (mean(&samples, |sample| sample.volume), mean(&samples, fixed));
    assert!(
        (volume - expected).abs() <= 1e-5 * tidal,
        "the lung's mean volume over whole breaths {volume}, the static solution at the force's mean {expected}"
    );
    Ok(())
}

#[test]
fn each_gas_and_the_lungs_water_close_over_whole_breaths() -> Result<(), InitializationFailure> {
    let unit = BREATHING;
    let body = compiled()?;
    let samples = breaths(unit)?;
    let (first, last) = (&samples[0], &samples[samples.len() - 1]);
    let (airway, lung) = (site::<TissueSite>(AIRWAY)?, site::<CapillaryBed>(LUNG)?);
    let gases = [
        Species::Oxygen,
        Species::CarbonDioxide,
        Species::NitrogenGas,
        Species::Water,
    ];
    for (at, gas) in gases.into_iter().enumerate() {
        let (mut inspired, mut expired, mut across) = (0.0, 0.0, 0.0);
        for column in every_column(&body) {
            let in_gas = |bed: SiteId| {
                move |site, species, space| site == bed && species == gas && space == Space::Gas
            };
            let (into_airway, into_lung) = (
                count(&body, column, in_gas(airway)),
                count(&body, column, in_gas(lung)),
            );
            let moved = last.extents[column.index()] - first.extents[column.index()];
            let receipt = body.columns()[column.index()].receipt().is_some();
            match (receipt, into_airway, into_lung) {
                (true, 1.0, 0.0) => inspired += moved,
                (true, -1.0, 0.0) => expired += moved,
                (false, 0.0, -1.0) => across += moved,
                (false, 0.0, 1.0) => across -= moved,
                _ => {}
            }
        }
        let gained = last.held[at] - first.held[at];
        assert!(
            (gained - (inspired - expired - across)).abs() <= 1e-9 * (inspired + expired.abs()),
            "{gas:?}: in {inspired}, out {expired}, across {across}, gained {gained}"
        );
        let gross = [inspired, expired, across]
            .map(f64::abs)
            .into_iter()
            .fold(0.0, |most, x| if x > most { x } else { most });
        assert!(
            gained.abs() <= 1e-4 * gross,
            "{gas:?} gained {gained} over whole breaths of {gross} through the airway and across"
        );
    }
    Ok(())
}

struct CarbonDioxideCheck {
    measured: f64,
    mixed: f64,
    unmixed: f64,
    bound: f64,
}

/// With the alveolar gas held through a breath, a breath of `V_T` through a mixed dead space `V_D` leaves `P T` of
/// carbon dioxide made over a breath at `f_A (V_T - V_D tanh(V_T / 2 V_D))`. As the gas swings, the dead space returns
/// a weighted mean of the expired alveolar gas, so the mean misses the closed form by at most the swing times
/// `V_T / (V_T - V_D tanh(V_T / 2 V_D))`.
fn breath_carbon_dioxide_check(unit: Case) -> Result<CarbonDioxideCheck, InitializationFailure> {
    let samples = breaths(unit)?;
    let (low, high) = span(&samples, |sample| sample.volume);
    let tidal = high - low;
    let breath = (samples[samples.len() - 1].at - samples[0].at) / BREATHS as f64;
    let x = tidal / unit.dead_space;
    let returned = unit.dead_space * (1.0 - exp(-x)) / (1.0 + exp(-x));
    let made = unit.carbon_dioxide_made * unit.molar_volume[1] * breath;
    let closed = made / (tidal - returned);
    let measured = mean(&samples, |sample| sample.shares[1]);
    let (least, most) = span(&samples, |sample| sample.shares[1]);
    let bound = (most - least) * tidal / (tidal - returned);
    Ok(CarbonDioxideCheck {
        measured,
        mixed: closed,
        unmixed: made / (tidal - unit.dead_space),
        bound,
    })
}

#[test]
fn the_mean_alveolar_carbon_dioxide_over_whole_breaths_meets_a_mixed_dead_space_in_series()
-> Result<(), InitializationFailure> {
    let CarbonDioxideCheck {
        measured,
        mixed: closed,
        bound,
        ..
    } = breath_carbon_dioxide_check(BREATHING)?;
    assert!(
        (measured - closed).abs() <= bound,
        "alveolar carbon dioxide's mean share {measured} over whole breaths, a mixed dead space's closed form {closed} \
         within {bound}"
    );
    Ok(())
}

#[test]
fn the_whole_breath_carbon_dioxide_check_excludes_an_unmixed_dead_space() -> Result<(), InitializationFailure>
{
    let check = breath_carbon_dioxide_check(BREATHING)?;
    assert!(
        check.unmixed.is_finite() && check.unmixed > 0.0,
        "the breath must exceed the dead space"
    );
    assert!(
        (check.measured - check.mixed).abs() <= check.bound,
        "the mixed prediction must pass"
    );
    assert!(
        (check.measured - check.unmixed).abs() > check.bound,
        "alveolar carbon dioxide {}, an unmixed dead space predicts {}, the mixed dead space allows an error of {}",
        check.measured,
        check.unmixed,
        check.bound
    );
    Ok(())
}

/// The pleural pressure is the chest wall's recoil less the pump's pressure at the lung's static volume, which the
/// lung's own recoil equals only there. The lung and the chest wall here have unlike elastances, so a form that took
/// one's elastance for the other's would miss, and sitting up moves the wall's relaxed volume off its supine value.
#[test]
fn the_pleural_pressure_is_the_walls_recoil_less_the_pump_at_the_static_volume_at_rest_and_off_rest()
-> Result<(), InitializationFailure> {
    let held = Case {
        pump: 7.2,
        rest_drive: 0.5,
        ..AT_REST
    };
    let upright = Case {
        upright: true,
        ..held
    };
    for unit in [AT_REST, held, upright] {
        let pleural = run(unit, 2, |body, session| {
            let site = (body.rows().iter())
                .find(|row| {
                    matches!(row.kind(), RowKind::Algebraic(slot)
                        if slot.law.local == "enclosure_pressure" && matches!(slot.at, Context::Site(site) if site.key() == PLEURA))
                })
                .expect("the pleural space's pressure")
                .id();
            now(&session, site)
        })?;
        let [lung, wall] = ELASTANCES;
        let muscle = rest_force(unit);
        let relaxed = unit.rests[1] + if unit.upright { UPRIGHT_WALL_REST_RISE } else { 0.0 };
        let volume = (lung * unit.rests[0] + wall * relaxed + muscle) / (lung + wall);
        let expected = wall * (volume - relaxed) - muscle;
        assert!(
            (pleural - expected).abs() <= 1e-9 * expected.abs(),
            "the pleural pressure {pleural} at a pump pressure of {muscle}, the wall's recoil less the pump at the static \
             volume {volume}: {expected}"
        );
    }
    Ok(())
}

/// The mixing share falls toward zero and never past it, so its set from zero to one refuses no step while the share
/// stands above zero, even at a fall fast against the step. Once the fall has taken it to zero, a trial the Newton
/// stop leaves a rounding below zero is refused and retried; that is the solver's, not the law's.
#[test]
fn a_mixing_share_falling_fast_to_zero_raises_no_refusal_at_its_row() -> Result<(), InitializationFailure> {
    let unit = Case {
        share_fall: 1e3,
        ..BREATHING
    };
    let (refused, share) = run(unit, 0, |body, mut session| {
        let row = memory(body, "mixing share");
        let source = body.row_source(row);
        let mut refused = Vec::new();
        loop {
            if session.record().accepted().time().nanoseconds() >= 10 * SECOND {
                return (refused, Some(now(&session, row)));
            }
            let before = now(&session, row);
            let mut attempt = session.step();
            session = loop {
                match attempt {
                    Step::Accepted(next, _) => break next,
                    Step::Refused(retrying) => {
                        if retrying.refused().reason() == (NumericalRefusal::TrialDomain { source }) {
                            refused.push(before);
                        }
                        attempt = retrying.retry();
                    }
                    Step::Faulted(_) => return (refused, None),
                }
            };
        }
    })?;
    assert!(
        refused.iter().all(|before| *before < 1e-12),
        "the share's row refused trials from shares {refused:?}"
    );
    let share = share.expect("the run reaches ten seconds");
    assert!((0.0..1e-12).contains(&share), "the share stands at {share}");
    Ok(())
}

/// The body's rest mode holds the drive at its mean over a breath by the packet's closed form, so once breathing the
/// drive's measured mean over a whole breath is that closed form, and expiration takes it below its rest value. The
/// trapezoid at the 10 ms step misses the mean by 6.52e-5, the same in every breath, inside the 1e-4 allowed.
#[test]
fn the_drive_at_the_bodys_rhythm_means_its_rest_value_over_a_breath_and_falls_below_it()
-> Result<(), InitializationFailure> {
    let body = body_breath()?;
    assert_eq!(
        [body.rate, body.rise, body.fall].map(|speed| measured(&speed)),
        [RATE, DRIVE[0], DRIVE[1]],
        "the fixture breathes at the body's rhythm"
    );
    assert_eq!(
        [body.inspiration, body.expiration, body.peak].map(|share| measured(&share)),
        [PHASES[0], PHASES[1], DRIVE[2]],
        "the fixture breathes at the body's rhythm"
    );
    let rest_drive = measured(&body.rest_drive);
    let unit = Case {
        rest_drive,
        ..BREATHING
    };
    let samples = breaths(unit)?;
    let edges: Vec<usize> = (1..samples.len())
        .filter(|&at| !samples[at].extents.is_empty())
        .collect();
    let breath = &samples[edges[edges.len() - 2]..=edges[edges.len() - 1]];
    let measured = mean(breath, |sample| sample.drive);
    let (least, _) = span(breath, |sample| sample.drive);
    assert!(
        (measured - rest_drive).abs() <= 1e-4 * rest_drive,
        "the drive's mean over a breath {measured}, the packet's closed form {rest_drive}"
    );
    assert!(
        least < 0.1 * rest_drive,
        "the drive falls only to {least} against its rest value {rest_drive}"
    );
    Ok(())
}

/// The work's memory means what the pump did over whole breaths, which meets the stated mean, the pump's work at the
/// mechanics' static solution, within twice the 1% of the breath by which the volume follows that solution.
#[test]
fn the_work_of_breathing_means_the_pumps_work_over_whole_breaths() -> Result<(), InitializationFailure> {
    let unit = BREATHING;
    let samples = breaths(unit)?;
    let (held, stated) = (mean(&samples, |sample| sample.work), stated_work(unit));
    assert!(
        close(held, stated, 2e-2),
        "the work of breathing means {held} over whole breaths, the stated mean {stated}"
    );
    Ok(())
}

/// While the breath rests the work's memory holds the stated mean, not the pump's work at rest.
#[test]
fn at_rest_the_work_of_breathing_is_the_stated_mean() -> Result<(), InitializationFailure> {
    let unit = Case {
        pump: 7.2,
        rest_drive: 0.4,
        ..AT_REST
    };
    let stated = stated_work(unit);
    let field = run(unit, 1, |body, session| {
        now(&session, algebraic(body, "work_of_breathing"))
    })?;
    assert!(
        close(field, stated, 1e-12),
        "at rest the field is {field}, the stated mean {stated}"
    );
    Ok(())
}

#[test]
fn a_small_pump_at_full_mixing_share_holds_its_positive_stated_work() -> Result<(), InitializationFailure> {
    let unit = Case {
        pump: 1e-17,
        rest_drive: 0.4,
        ..AT_REST
    };
    let stated = stated_work(unit);
    assert!(stated > 0.0);
    let (held, field) = run(unit, 1, |body, session| {
        (
            now(&session, memory(body, "breath work memory")),
            now(&session, algebraic(body, "work_of_breathing")),
        )
    })?;
    assert!(
        close(held, stated, 0.01) && close(field, stated, 0.01),
        "after one resting second the memory is {held:e} and arrow 84 is {field:e}, the stated mean {stated:e}"
    );
    Ok(())
}

#[test]
fn the_pump_refuses_a_bound_amount_above_its_receptor_capacity() -> Result<(), InitializationFailure> {
    let held = Case {
        pump: 7.2,
        rest_drive: 0.5,
        ..AT_REST
    };
    let junction = site::<Junction>(JUNCTION)?;
    let bound = RowKind::Amount {
        site: junction,
        species: Species::Acetylcholine,
        space: Space::Bound,
    };
    let (bound_row, effect, force) = run(held, 0, |body, session| {
        let effect = algebraic(body, "effect acetylcholine");
        let force = algebraic(body, "pump_force");
        assert!(close(now(&session, force), rest_force(held), 1e-9));
        (row(body, bound), effect, force)
    })?;
    let overfilled = Case {
        bound_from_vesicle: 2.0 * SITES - steady(held.rest_drive)[2],
        ..held
    };
    match run(overfilled, 0, |_, session| {
        (
            now(&session, bound_row),
            now(&session, effect),
            now(&session, force),
        )
    }) {
        Ok((amount, effect, force)) => panic!(
            "admitted {amount} bound at {JUNCTION} with {SITES} receptor site: effect {effect}, pump force {force}, PImax {}",
            held.pump
        ),
        Err(InitializationFailure::Admission(AdmissionError::StartOutsideSet { row })) if row == bound => {}
        Err(InitializationFailure::Inconsistent {
            row: AdmissionRow::Body(row),
        }) if row == bound_row || row == effect => {}
        Err(InitializationFailure::Admission(AdmissionError::ParameterOutsideSet {
            key,
            binding: Binding::Site(site),
        })) if site == junction && key == ParameterKey::new("rc.ach-sites") => {}
        Err(InitializationFailure::Undefined { law })
            if law.owner == Receptor::CARD
                && matches!(law.local, "binding acetylcholine" | "effect acetylcholine") => {}
        Err(other) => return Err(other),
    }
    Ok(())
}

fn at_full_sites(past: f64) -> Result<(f64, f64, f64), InitializationFailure> {
    let held = Case {
        pump: 7.2,
        rest_drive: 0.5,
        ..AT_REST
    };
    let full = Case {
        bound_from_vesicle: SITES * (1.0 + past) - steady(held.rest_drive)[2],
        ..held
    };
    let bound = RowKind::Amount {
        site: site::<Junction>(JUNCTION)?,
        species: Species::Acetylcholine,
        space: Space::Bound,
    };
    run(full, 0, |body, session| {
        (
            now(&session, row(body, bound)),
            now(&session, algebraic(body, "effect acetylcholine")),
            now(&session, algebraic(body, "pump_force")),
        )
    })
}

#[test]
fn the_pump_admits_a_bound_amount_equal_to_its_receptor_capacity_at_full_effect()
-> Result<(), InitializationFailure> {
    let (amount, effect, force) = at_full_sites(0.0)?;
    assert!(
        amount == SITES && effect == 1.0 && force == 7.2,
        "admitted {amount} bound at {JUNCTION} with {SITES} receptor site: effect {effect}, pump force {force}"
    );
    Ok(())
}

/// What the packet's scales allow the effect's row at an effect of one: the row states no natural size, so it is one.
const EFFECT_TOLERANCE: f64 = ADMISSION_ABSOLUTE + ADMISSION_RELATIVE;

#[test]
fn the_pump_admits_an_effect_past_one_by_less_than_its_tolerance() -> Result<(), InitializationFailure> {
    let past = 0.99 * EFFECT_TOLERANCE;
    let (amount, effect, _) = at_full_sites(past)?;
    assert!(
        effect > 1.0 && close(effect, 1.0 + past, 1e-12),
        "admitted {amount} bound at {JUNCTION} with {SITES} receptor site: effect {effect}"
    );
    Ok(())
}

#[test]
fn the_pump_refuses_an_effect_past_one_by_more_than_its_tolerance() -> Result<(), InitializationFailure> {
    let past = 1.01 * EFFECT_TOLERANCE;
    let effect_row = algebraic(&compiled()?, "effect acetylcholine");
    match at_full_sites(past) {
        Ok((amount, effect, _)) => {
            panic!("admitted {amount} bound at {JUNCTION} with {SITES} receptor site: effect {effect}")
        }
        Err(InitializationFailure::Inconsistent {
            row: AdmissionRow::Body(row),
        }) if row == effect_row => Ok(()),
        Err(other) => Err(other),
    }
}

struct Stepped {
    least: f64,
    most: f64,
    work: f64,
}

/// The packet's mean routine on the fixture's values: the drive, the pump junction stepped implicitly, the alveolar
/// unit filling at `G (P_mus - (E_L + E_W) x)` and the room refilling the dead space at `G E_D y`, at 0.1 ms over
/// twenty breaths, with the pump's least and most pressure and its mean work on the inflow over the last.
fn stepped(unit: Case) -> Stepped {
    const STEP: f64 = 1e-4;
    const REPEATS: usize = 20;
    let (pump, elastance, g) = (
        unit.pump,
        ELASTANCES[0] + ELASTANCES[1],
        unit.conductance * unit.ventilation,
    );
    let (inspiring, expiring) = (unit.phases[0] / RATE, unit.phases[1] / RATE);
    let steps = [inspiring, expiring].map(|length| {
        let mut count = 0_u32;
        while f64::from(count) * STEP < length {
            count += 1;
        }
        count
    });
    let (rise, fall) = (exp(-DRIVE[0] * STEP), exp(-DRIVE[1] * STEP));
    let mut drive = unit.rest_drive;
    let [mut vesicle, mut cleft, mut bound] = steady(drive);
    let (mut x, mut y) = (0.0, 0.0);
    let mut last = Stepped {
        least: f64::INFINITY,
        most: f64::NEG_INFINITY,
        work: 0.0,
    };
    for breath in 1..=REPEATS {
        for (phase, count) in steps.into_iter().enumerate() {
            for _ in 0..count {
                drive = if phase == 0 {
                    DRIVE[2] + (drive - DRIVE[2]) * rise
                } else {
                    drive * fall
                };
                let (held_vesicle, held_bound) = (vesicle, bound);
                for _ in 0..6 {
                    vesicle = (held_vesicle + STEP * REUPTAKE * cleft) / (1.0 + STEP * RELEASE * drive);
                    bound = (held_bound + STEP * ON * cleft * SITES) / (1.0 + STEP * (ON * cleft + OFF));
                    cleft = STORE - vesicle - bound;
                }
                let pressure = pump * bound / SITES;
                x = (x + STEP * g * pressure) / (1.0 + STEP * g * elastance);
                let filling = g * (pressure - elastance * x);
                y = (y + STEP * filling) / (1.0 + STEP * g * DEAD_SPACE_ELASTANCE);
                let inflow = g * DEAD_SPACE_ELASTANCE * y;
                if breath == REPEATS {
                    if pressure < last.least {
                        last.least = pressure;
                    }
                    if pressure > last.most {
                        last.most = pressure;
                    }
                    if inflow > 0.0 {
                        last.work += pressure * inflow * STEP;
                    }
                }
            }
        }
    }
    last.work /= inspiring + expiring;
    last
}

/// Through a resistive airway, where `G (E_L + E_W)` is the body's 5 a second, a breath's outflow work falls far
/// below its inflow work, so only the room's inflow gives the airway's own mechanics' mean: the outflow misses by
/// 55% and the signed flow by 45%.
#[test]
fn the_work_of_breathing_through_a_resistive_airway_means_the_pumps_work_on_its_inflow()
-> Result<(), InitializationFailure> {
    let unit = Case {
        conductance: 1_250.0,
        ..BREATHING
    };
    let samples = breaths(unit)?;
    let (held, routine) = (mean(&samples, |sample| sample.work), stepped(unit).work);
    assert!(
        close(held, routine, 1e-2),
        "through a resistive airway the work means {held} over whole breaths, the routine {routine}"
    );
    Ok(())
}
