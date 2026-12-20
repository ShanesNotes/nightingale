use core::f64::consts::LOG10_E;
use core::num::NonZeroU64;
use ng_contract::catalog::{Defines, PumpForce};
use ng_contract::*;
use ng_record::{Running, Session};
use ng_respiratory::{Plasma, Ventilation, exchange};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const NOTE: &str = "chemoreflex fixture: synthetic";
const LUNG: &str = "lung bed";
const BRAIN: &str = "brain bed";
const AIRWAY: &str = "conducting airway";
const PLEURA: &str = "pleural space";
const JUNCTION: &str = "respiratory pump junction";
const ROOM: f64 = 700.0;
const VAPOUR: f64 = 50.0;
const DRY: f64 = ROOM - VAPOUR;
const INSPIRED: [f64; 3] = [0.21, 0.0, 0.79];
const CONDUCTANCE: f64 = 1e5;
const ELASTANCES: [f64; 2] = [1e-3, 3e-3];
const RESTS: [f64; 2] = [11_000.0, 19_000.0];
const HEAD_WIDTH: f64 = 1e-6;
const DIFFUSING: [f64; 2] = [25.0, 100.0];
const PER_AMOUNT: f64 = 0.1;
const DEAD_SPACE: f64 = 1_200.0;
const DEAD_SPACE_ELASTANCE: f64 = 1e-2;
const WATER_VOLUME: f64 = 10.0;
const HUMIDITY: f64 = 0.5;
const ROOM_VAPOUR: f64 = 20.0;
const AIR: f64 = 300.0;
const VAPOUR_B: f64 = 1.0;
const IST_WATER_SET: f64 = 1_000.0;
const UPRIGHT_RISE: f64 = 2_000.0;
const CAROTID_Z: f64 = 0.3;
const WORK_MEAN: f64 = 1.0;
const USE: f64 = 20.0;
const MADE: f64 = 20.0;
const PUMP: f64 = 364.0;
const RATE: f64 = 0.2;
const PHASES: [f64; 2] = [0.4, 0.6];
const DRIVE: [f64; 3] = [20.0, 20.0, 1.0];
const RELEASE: f64 = 0.05;
const REUPTAKE: f64 = 50.0;
const ON: f64 = 10.0;
const OFF: f64 = 50.0;
const SITES: f64 = 1.0;
const STORE: f64 = 100.0;
const SATURATION: f64 = 0.95;
const ACIDITY: f64 = 7.4;
const BICARBONATE: f64 = 24.0;
const GAINS: [f64; 2] = [2.0 / 0.778, 1.0 / 0.778];
const CENTRAL_WIDTH: f64 = LOG10_E;
const OFFSET: f64 = 40.0;
const SMOOTHING: f64 = 0.5;
const SET_POINT_SPEED: f64 = 1e-6;
const REST: f64 = 1.0;
const WAKE: f64 = 0.15;
const FALL: f64 = 0.4;
const SWITCH: u64 = 3;
const SETTLED: u64 = 900;
const MEANS: usize = 10;

#[derive(Clone, Copy)]
struct Sleeping {
    wake: f64,
    fall: f64,
    asleep_from: Option<u64>,
}
const AWAKE: Sleeping = Sleeping {
    wake: WAKE,
    fall: FALL,
    asleep_from: None,
};
const ASLEEP: Sleeping = Sleeping {
    asleep_from: Some(0),
    ..AWAKE
};
impl Sleeping {
    fn at(self, s: &Sample) -> f64 {
        match self.asleep_from {
            Some(f) if s.at >= f as f64 => 1.0,
            _ => 0.0,
        }
    }
}

#[derive(Clone, Copy)]
struct Steps {
    saturation: f64,
    acidity: f64,
    production: f64,
    held: f64,
}
const STILL: Steps = Steps {
    saturation: 0.0,
    acidity: 0.0,
    production: 0.0,
    held: 0.0,
};

#[derive(Clone, Copy)]
struct Case {
    offset: f64,
    gains: [f64; 2],
    steps: Steps,
    opens: u64,
    shuts: Option<u64>,
    seconds: u64,
    sleep: Sleeping,
}
const SENSED: Case = Case {
    offset: OFFSET,
    gains: GAINS,
    steps: STILL,
    opens: SWITCH,
    shuts: None,
    seconds: 6,
    sleep: AWAKE,
};

fn effect(drive: f64) -> f64 {
    if drive <= 0.0 {
        return 0.0;
    }
    let rho = RELEASE * drive / REUPTAKE;
    let alpha = (1.0 + rho) / rho;
    let (a, b, c) = (alpha * ON, alpha * OFF + (SITES - STORE) * ON, STORE * OFF);
    let cleft = 2.0 * c / (b + (b * b + 4.0 * a * c).sqrt());
    (SITES * ON * cleft / (OFF + ON * cleft)) / SITES
}

fn mixing() -> f64 {
    let tidal = PUMP * effect(DRIVE[2]) / (ELASTANCES[0] + ELASTANCES[1]);
    let x = tidal / DEAD_SPACE;
    2.0 * RATE * (tidal - DEAD_SPACE * (1.0 - exp(-x)) / (1.0 + exp(-x)))
}

fn rest_shares() -> ([f64; 3], [f64; 3]) {
    let each = CONDUCTANCE * HEAD_WIDTH / 2.0 + mixing();
    let up = [USE, -MADE, 0.0];
    let dead = [0, 1, 2].map(|i| (each * INSPIRED[i] - up[i]) / each);
    let alv = [0, 1, 2].map(|i| (each * dead[i] - up[i]) / each);
    (dead, alv)
}

fn rest_plasma() -> [f64; 2] {
    let (_, alv) = rest_shares();
    [
        DRY * alv[0] - USE / DIFFUSING[0],
        DRY * alv[1] + MADE / DIFFUSING[1],
    ]
}

fn peripheral_width() -> f64 {
    (1.0 - SATURATION) * rest_plasma()[1]
}

fn smooth_max(a: f64, b: f64, w: f64) -> f64 {
    0.5 * (a + b + ((a - b) * (a - b) + w * w).sqrt())
}

fn site<C: SiteClass>(key: &'static str) -> Result<SiteId, AdmissionError> {
    let pos = Position::new(Measure::new(0.0)?, Measure::new(0.0)?, Measure::new(0.0)?);
    Ok(AnatomyBuilder::new().site::<C>(key, pos).id())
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
        pl: &ReadPort<'b, Respiratory, PerSite<Beds<Lung>, Oxygen>>,
    ) -> Expr<'b, 'k, Respiratory, Pressure> {
        let (per, h) = (k.parameter(&self.oxygen), k.at_site(pl));
        let p = k.multiply(per, h);
        k.as_dimension(p)
    }
    fn carbon_dioxide<'k>(
        &self,
        k: &mut AtLung<'b, 'k>,
        pl: &ReadPort<'b, Respiratory, PerSite<Beds<Lung>, CarbonDioxide>>,
    ) -> Expr<'b, 'k, Respiratory, Pressure> {
        let (per, h) = (k.parameter(&self.carbon_dioxide), k.at_site(pl));
        let p = k.multiply(per, h);
        k.as_dimension(p)
    }
}

fn stage<'b>(
    laws: &mut FragmentBuilder<'b, BloodChemistry>,
    ports: &BloodChemistryPorts<'b>,
    cls: RateClass,
) {
    let key = ParameterKey::new;
    let st = ports.speciation(laws);
    let (o2, co2) = (ports.blood::<Oxygen>(), ports.blood::<CarbonDioxide>());
    let o2_p = laws
        .parameter::<Quotient<Pressure, Oxygen>>(key("fixture.bc-oxygen-per-amount"), Admissible::positive());
    let co2_p = laws.parameter::<Quotient<Pressure, CarbonDioxide>>(
        key("fixture.bc-carbon-dioxide-per-amount"),
        Admissible::positive(),
    );
    let sat = laws
        .site_parameter::<Speciated, Dimensionless>(key("fixture.saturation"), Admissible::unit_interval());
    let ac = laws.site_parameter::<Speciated, Dimensionless>(key("fixture.acidity"), Admissible::finite());
    let bic = laws.site_parameter::<Speciated, Concentration<CarbonDioxide>>(
        key("fixture.bicarbonate"),
        Admissible::positive(),
    );
    let st_s = [
        laws.parameter::<Dimensionless>(key("fixture.saturation-step"), Admissible::nonnegative()),
        laws.parameter::<Dimensionless>(key("fixture.acidity-step"), Admissible::nonnegative()),
    ];
    let v_o2 = laws.site_kernel(|mut k| {
        let (per, h) = (k.parameter(&o2_p), k.at_site(&o2));
        let p = k.multiply(per, h);
        let v = k.as_dimension(p);
        k.finish(v, laws.every_mode(), cls)
    });
    laws.define_at(&st.oxygen_partial_pressure.0, v_o2);
    for (out, rest, step) in [
        (&st.oxygen_saturation.0, &sat, &st_s[0]),
        (&st.acidity.0, &ac, &st_s[1]),
    ] {
        let f = laws.site_kernel(|mut k| {
            let (r, s, op) = (k.site_parameter(rest), k.parameter(step), k.voiding());
            let mv = k.scale(s, op);
            let v = k.subtract(r, mv);
            k.finish(v, laws.every_mode(), cls)
        });
        laws.define_at(out, f);
    }
    let v_bic = laws.site_kernel(|mut k| {
        let v = k.site_parameter(&bic);
        k.finish(v, laws.every_mode(), cls)
    });
    laws.define_at(&st.bicarbonate.0, v_bic);
    laws.express_at(&st.carbon_dioxide_partial_pressure.0, |mut k| {
        let (per, h) = (k.parameter(&co2_p), k.at_site(&co2));
        let p = k.multiply(per, h);
        let v = k.as_dimension(p);
        k.finish_term(v)
    });
}

fn compiled() -> Result<CompiledBody, AdmissionError> {
    let pos = || -> Result<Position, AdmissionError> {
        Ok(Position::new(
            Measure::new(0.0)?,
            Measure::new(0.0)?,
            Measure::new(0.0)?,
        ))
    };
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", pos()?).id();
    let raised = Position::new(Measure::new(CAROTID_Z)?, Measure::new(0.0)?, Measure::new(0.0)?);
    let airway = map.site::<TissueSite>(AIRWAY, raised).id();
    let lung_h = map.site::<CapillaryBed>(LUNG, pos()?);
    let lung = lung_h.id();
    let brain_h = map.site::<CapillaryBed>(BRAIN, pos()?);
    let brain = brain_h.id();
    let vessel = map.site::<VesselSegment>("vessel", pos()?).id();
    map.serves(&lung_h, Tissue::Lung);
    map.serves(&brain_h, Tissue::Brain);
    for s in [airway, lung, brain, vessel] {
        map.contain(root, s);
    }
    for b in [lung, brain] {
        map.connect(Network::Vascular, vessel, b);
        map.connect(Network::Vascular, b, vessel);
    }
    map.connect(Network::Airway, airway, lung);
    map.landmark(Landmark::CarotidSinus, vessel, airway);
    map.landmark(Landmark::CentralChemoreceptor, brain, brain);
    map.landmark(Landmark::PeripheralChemoreceptor, lung, lung);
    let junc = map.site::<Junction>(JUNCTION, pos()?).id();
    map.contain(root, junc);
    map.landmark(Landmark::RespiratoryPump, junc, junc);
    let pleura = map.site::<EnclosedSpace>(PLEURA, pos()?);
    map.contain(root, pleura.id());
    map.enclose(
        &pleura,
        &[lung],
        Compliance::Held {
            card: Respiratory::CARD,
        },
    );

    let mut sc = Schema::new(map.finish()?)?;
    for sp in [Space::Cells, Space::Lumen, Space::Fluid] {
        sc.leave_out(sp, "alveolar + brain plasma");
    }
    sc.carry::<Oxygen, Airway>(Space::Gas);
    sc.carry::<CarbonDioxide, Airway>(Space::Gas);
    sc.carry::<NitrogenGas, Airway>(Space::Gas);
    sc.carry::<Water, Airway>(Space::Gas);
    for b in [lung, brain] {
        sc.pool::<Oxygen>(b, Space::Plasma)?;
        sc.pool::<CarbonDioxide>(b, Space::Plasma)?;
    }
    sc.partial_volume(Measure::new(1.0)?)?;
    for sp in [Space::Vesicle, Space::Cleft, Space::Bound] {
        sc.pool::<Acetylcholine>(junc, sp)?;
    }
    for pr in [
        Schema::process::<Inspired<Oxygen>>,
        Schema::process::<Inspired<CarbonDioxide>>,
        Schema::process::<Inspired<NitrogenGas>>,
        Schema::process::<Expired<Oxygen>>,
        Schema::process::<Expired<CarbonDioxide>>,
        Schema::process::<Expired<NitrogenGas>>,
        Schema::process::<Expired<Water>>,
    ] {
        pr(&mut sc, airway, Space::Gas)?;
    }
    sc.boundary::<Oxygen>("oxygen use", BoundaryDirection::OutOfBody, lung, Space::Plasma)?;
    sc.boundary::<CarbonDioxide>(
        "carbon dioxide made",
        BoundaryDirection::IntoBody,
        lung,
        Space::Plasma,
    )?;
    sc.boundary::<Water>(
        "water held",
        BoundaryDirection::IntoBody,
        lung,
        Space::Interstitium,
    )?;

    assemble(sc, |mut b| {
        let cls = RateClass::new(RateBand::Beat, SECOND)?;
        let key = ParameterKey::new;
        let held = HeldDeclaration::<BloodChemistry>::new(Vec::new(), Vec::new(), NOTE)
            .pool::<Water, CapillaryBed>(Space::Plasma)
            .pool::<Oxygen, Beds<Brain>>(Space::Plasma)
            .pool::<CarbonDioxide, Beds<Brain>>(Space::Plasma)
            .pool::<Water, Beds<Brain>>(Space::Interstitium);
        let held = b.hold(held)?;
        let (mut bc, bc_p) = b.blood_chemistry(Some(held))?.parts();
        stage(&mut bc, &bc_p, cls);
        b.add(bc.finish());

        let (mut bd, bd_p) = b.boundary()?.parts();
        let more = bd.parameter::<Dimensionless>(key("fixture.production-step"), Admissible::nonnegative());
        fn stepped_gas<'b, Q: Substance>(
            bd: &mut FragmentBuilder<'b, Boundary>,
            ports: &BoundaryPorts<'b>,
            r_name: &'static str,
            k_name: &'static str,
            more: &Parameter<'b, Boundary, Dimensionless>,
            cls: RateClass,
        ) -> Result<(), AdmissionError> {
            let route = ports.route::<Q>(r_name)?.route;
            let base = bd.parameter::<Rate<Q>>(ParameterKey::new(k_name), Admissible::nonnegative());
            let rate = bd.kernel(|mut k| {
                let (bs, mr, op) = (k.parameter(&base), k.parameter(more), k.voiding());
                let sh = k.scale(mr, op);
                let add = k.scale(bs, sh);
                let v = k.add(bs, add);
                k.finish(v, bd.every_mode(), cls)
            });
            bd.transfer(Transfer::new(&route, rate));
            Ok(())
        }
        stepped_gas::<Oxygen>(&mut bd, &bd_p, "oxygen use", "fixture.oxygen-use", &more, cls)?;
        stepped_gas::<CarbonDioxide>(
            &mut bd,
            &bd_p,
            "carbon dioxide made",
            "fixture.carbon-dioxide-made",
            &more,
            cls,
        )?;
        let wet = bd_p.route::<Water>("water held")?.route;
        let w_held = wet.amount::<Water>();
        let w_set = bd.parameter::<Water>(key("fixture.water-set"), Admissible::positive());
        let w_sp = bd.parameter::<Rate<Dimensionless>>(key("fixture.water-speed"), Admissible::positive());
        let w_rate = bd.kernel(|mut k| {
            let (s, h, sp) = (k.parameter(&w_set), k.read(&w_held), k.parameter(&w_sp));
            let v = k.relax(s, h, sp);
            k.finish(v, bd.every_mode(), cls)
        });
        bd.transfer(Transfer::new(&wet, w_rate));
        b.add(bd.finish());

        let (mut ns, ns_p) = b.nervous()?.parts();
        let vagal = ns.algebraic::<Dimensionless>("vagal traffic", Admissible::unit_interval());
        let vag_r = ns.kernel(|mut k| {
            let h = k.algebraic(&vagal);
            k.finish(h, ns.every_mode(), cls)
        });
        ns.residual(&vagal, vag_r);
        let scale = ng_nervous::chemoreflex(&mut ns)?;
        ng_nervous::breathing(&mut ns, &ns_p, (&vagal, &scale))?;
        b.add(ns.finish());
        let rc_frag = ng_receptor::declare(b.receptor()?)?;
        b.add(rc_frag);

        let (mut ms, ms_p) = b.musculoskeletal(None)?.parts();
        let eff = ms_p.effect::<Acetylcholine>();
        let most = ms.parameter::<Pressure>(key("ms.pump-pressure"), Admissible::nonnegative());
        let hold = ms.parameter::<Dimensionless>(key("fixture.breath-held"), Admissible::nonnegative());
        let h_sp = ms.parameter::<Rate<Dimensionless>>(key("fixture.hold-speed"), Admissible::positive());
        let p_held = ms.state::<Dimensionless>("pump hold", Admissible::finite());
        let flw = ms.kernel(|mut k| {
            let (hl, op, nw, sp) = (
                k.parameter(&hold),
                k.voiding(),
                k.state(&p_held),
                k.parameter(&h_sp),
            );
            let tgt = k.scale(hl, op);
            let v = k.relax(tgt, nw, sp);
            k.finish(v, ms.every_mode(), cls)
        });
        ms.memory_rate(&p_held, flw);
        let line: PumpForce<Defines<'_, Musculoskeletal>> = ms.emit();
        let frc = ms.kernel(|mut k| {
            let (m, e, sh) = (
                k.parameter(&most),
                k.at_landmark(Landmark::RespiratoryPump, &eff),
                k.state(&p_held),
            );
            let pul = k.scale(m, e);
            let lost = k.scale(pul, sh);
            let v = k.subtract(pul, lost);
            k.finish(v, ms.every_mode(), cls)
        });
        ms.define(&line.pump_force, frc);
        b.add(ms.finish());

        let (mut rs, rs_p) = b.respiratory(None)?.parts();
        let vent = Ventilation::declare(&mut rs, &rs_p)?;
        let pl = Dissolved {
            oxygen: rs.parameter(key("fixture.oxygen-per-amount"), Admissible::positive()),
            carbon_dioxide: rs.parameter(key("fixture.carbon-dioxide-per-amount"), Admissible::positive()),
        };
        exchange(&mut rs, &rs_p, &vent, &pl)?;
        vent.pleural(&mut rs, &rs_p)?;
        vent.work(&mut rs, &rs_p)?;
        vent.water(&mut rs, &rs_p)?;
        b.add(rs.finish());
        b.compile()
    })
}

fn packet(body: &CompiledBody, unit: Case) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    fn set<U: Dimension>(
        p: &mut ParameterPacket<SyntheticFixture>,
        k: &'static str,
        v: f64,
    ) -> Result<(), AdmissionError> {
        p.synthetic(ParameterKey::new(k), Binding::Body, Measure::<U>::new(v)?, NOTE)
    }
    let mut packet = ParameterPacket::new();
    let p = &mut packet;
    set::<Rate<Oxygen>>(p, "fixture.oxygen-use", USE)?;
    set::<Rate<CarbonDioxide>>(p, "fixture.carbon-dioxide-made", MADE)?;
    for k in ["fixture.oxygen-per-amount", "fixture.bc-oxygen-per-amount"] {
        set::<Quotient<Pressure, Oxygen>>(p, k, PER_AMOUNT)?;
    }
    for k in [
        "fixture.carbon-dioxide-per-amount",
        "fixture.bc-carbon-dioxide-per-amount",
    ] {
        set::<Quotient<Pressure, CarbonDioxide>>(p, k, PER_AMOUNT)?;
    }
    for bed in [site::<CapillaryBed>(LUNG)?, site::<CapillaryBed>(BRAIN)?] {
        let at = Binding::Site(bed);
        p.synthetic(
            ParameterKey::new("fixture.saturation"),
            at,
            Measure::<Dimensionless>::new(SATURATION)?,
            NOTE,
        )?;
        p.synthetic(
            ParameterKey::new("fixture.acidity"),
            at,
            Measure::<Dimensionless>::new(ACIDITY)?,
            NOTE,
        )?;
        p.synthetic(
            ParameterKey::new("fixture.bicarbonate"),
            at,
            Measure::<Concentration<CarbonDioxide>>::new(BICARBONATE)?,
            NOTE,
        )?;
    }
    let m = mixing();
    for (k, v) in [
        ("fixture.saturation-step", unit.steps.saturation),
        ("fixture.acidity-step", unit.steps.acidity),
        ("fixture.production-step", unit.steps.production),
        ("fixture.breath-held", unit.steps.held),
        ("ns.central-gain", unit.gains[0]),
        ("ns.peripheral-gain", unit.gains[1]),
        ("ns.drive-scale-rest", REST),
        ("ns.wake-drive", unit.sleep.wake),
        ("ns.sleep-gain-fall", unit.sleep.fall),
        ("ns.inspiration-length", PHASES[0]),
        ("ns.expiration-length", PHASES[1]),
        ("ns.drive-peak", DRIVE[2]),
        ("ns.rest-drive", 0.0),
        ("ns.rest-share", 1.0),
        ("rs.vapour-a", VAPOUR_B / AIR),
        ("rs.oxygen-inspired", INSPIRED[0]),
        ("rs.carbon-dioxide-inspired", INSPIRED[1]),
    ] {
        set::<Dimensionless>(p, k, v)?;
    }
    for (k, v) in [
        ("ns.peripheral-offset", unit.offset),
        ("ns.peripheral-smoothing", SMOOTHING),
        ("rs.room-pressure", ROOM),
        ("rs.water-vapour-pressure", VAPOUR),
        ("rs.head-width", HEAD_WIDTH),
        ("ms.pump-pressure", PUMP),
        ("rs.vapour-reference", ROOM_VAPOUR),
    ] {
        set::<Pressure>(p, k, v)?;
    }
    for (k, v) in [
        ("ns.chemo-set-point-speed", SET_POINT_SPEED),
        ("fixture.hold-speed", DRIVE[1]),
        ("rs.work-speed", 0.05),
        ("ns.breath-rate", RATE),
        ("ns.drive-rise", DRIVE[0]),
        ("ns.drive-fall", DRIVE[1]),
        ("ns.rest-speed", 1.0),
        ("ns.share-fall", 1.0),
        ("ns.breath-start", 1e3),
        ("rs.lining-speed", 10.0),
        ("fixture.water-speed", 1.0),
    ] {
        set::<Rate<Dimensionless>>(p, k, v)?;
    }
    set::<Deviation<Dimensionless>>(p, "ns.central-width", CENTRAL_WIDTH)?;
    set::<Deviation<Pressure>>(p, "ns.peripheral-width", peripheral_width())?;
    set::<Conductance<Oxygen>>(p, "rs.oxygen-diffusing", DIFFUSING[0])?;
    set::<Conductance<CarbonDioxide>>(p, "rs.carbon-dioxide-diffusing", DIFFUSING[1])?;
    for (k, v) in [
        ("rs.lung-elastance", ELASTANCES[0]),
        ("rs.wall-elastance", ELASTANCES[1]),
        ("rs.dead-space-elastance", DEAD_SPACE_ELASTANCE),
    ] {
        set::<Elastance>(p, k, v)?;
    }
    for (k, v) in [
        ("rs.lung-rest-volume", RESTS[0]),
        ("rs.wall-rest-volume", RESTS[1]),
        ("rs.wall-rest-rise", UPRIGHT_RISE),
        ("rs.dead-space-volume", DEAD_SPACE),
    ] {
        set::<Volume>(p, k, v)?;
    }
    set::<Length>(p, "rs.trunk-length", CAROTID_Z)?;
    set::<Rate<Energy>>(p, "rs.work-mean", WORK_MEAN)?;
    let juncs = Binding::Class(Class::Junction);
    for (k, v) in [
        ("ns.vagal-share", 0.0),
        ("ns.motor-share", 1.0),
        ("rc.ach-efficacy", 1.0),
    ] {
        p.synthetic(
            ParameterKey::new(k),
            juncs,
            Measure::<Dimensionless>::new(v)?,
            NOTE,
        )?;
    }
    for (k, v) in [
        ("ns.release-ach", RELEASE),
        ("ns.reuptake-ach", REUPTAKE),
        ("rc.ach-off", OFF),
    ] {
        p.synthetic(
            ParameterKey::new(k),
            juncs,
            Measure::<Rate<Dimensionless>>::new(v)?,
            NOTE,
        )?;
    }
    p.synthetic(
        ParameterKey::new("rc.ach-sites"),
        juncs,
        Measure::<Acetylcholine>::new(SITES)?,
        NOTE,
    )?;
    p.synthetic(
        ParameterKey::new("rc.ach-on"),
        juncs,
        Measure::<Affinity<Acetylcholine>>::new(ON)?,
        NOTE,
    )?;
    set::<Quotient<Volume, Oxygen>>(p, "rs.oxygen-volume", 1.0)?;
    set::<Quotient<Volume, CarbonDioxide>>(p, "rs.carbon-dioxide-volume", 1.0)?;
    set::<Quotient<Volume, NitrogenGas>>(p, "rs.nitrogen-volume", 1.0)?;
    set::<Conductance<Volume>>(p, "rs.airway-conductance", CONDUCTANCE)?;
    set::<Rate<Volume>>(p, "rs.airway-mixing", m)?;
    set::<Quotient<Volume, Water>>(p, "rs.water-volume", WATER_VOLUME)?;
    set::<Rate<Volume>>(p, "rs.alveolar-ventilation", m / 2.0)?;
    set::<Temperature>(p, "rs.vapour-b", VAPOUR_B)?;
    set::<Temperature>(p, "rs.vapour-c", 0.0)?;
    set::<Water>(p, "fixture.water-set", IST_WATER_SET)?;

    let (dead, alv) = rest_shares();
    let [o2, co2] = rest_plasma();
    let above = smooth_max(PER_AMOUNT * (co2 / PER_AMOUNT) - unit.offset, 0.0, SMOOTHING);
    let meas = above - above * SATURATION;
    let lung_v = (ELASTANCES[0] * RESTS[0] + ELASTANCES[1] * RESTS[1]) / (ELASTANCES[0] + ELASTANCES[1]);
    let guess = |row: RowKind| match row {
        RowKind::Amount { site, species, space } => {
            let (sh, vol) = if site.key() == AIRWAY {
                (dead, DEAD_SPACE)
            } else {
                (alv, lung_v)
            };
            match (species, space) {
                (Species::Acetylcholine, Space::Vesicle) => STORE,
                (Species::Acetylcholine, _) => 0.0,
                (Species::Oxygen, Space::Gas) => sh[0] * vol,
                (Species::CarbonDioxide, Space::Gas) => sh[1] * vol,
                (Species::NitrogenGas, Space::Gas) => sh[2] * vol,
                (Species::Water, Space::Gas) => VAPOUR / DRY * vol / WATER_VOLUME,
                (Species::Water, Space::Interstitium) => IST_WATER_SET,
                (Species::Oxygen, Space::Plasma) => o2 / PER_AMOUNT,
                (Species::CarbonDioxide, Space::Plasma) => co2 / PER_AMOUNT,
                _ => 100.0,
            }
        }
        RowKind::Algebraic(Slot { law, .. }) if law.owner == BloodChemistry::CARD => match law.local {
            "oxygen partial pressure" => o2,
            "oxygen saturation" => SATURATION,
            "bicarbonate" => BICARBONATE,
            _ => ACIDITY,
        },
        RowKind::Memory(sl) if sl.law.local == "central set point" => ACIDITY,
        RowKind::Memory(sl) if sl.law.local == "peripheral set point" => meas,
        RowKind::Memory(sl) if sl.law.local == "mixing share" => 1.0,
        RowKind::Memory(sl) if sl.law.local == "breath work memory" => WORK_MEAN,
        RowKind::Algebraic(sl) if sl.law.local == "chest wall rest volume" => RESTS[1],
        RowKind::Algebraic(sl) if sl.law.local == "mixing_share" => 1.0,
        RowKind::Algebraic(sl) if sl.law.local == "work_of_breathing" => WORK_MEAN,
        RowKind::Algebraic(sl) if sl.law.local == "drive scale" => 1.0,
        RowKind::Memory(_) | RowKind::Algebraic(_) => 0.0,
    };
    packet.start_mode(
        LawName {
            owner: Nervous::CARD,
            local: "breath",
        },
        "rest",
        NOTE,
    )?;
    packet.start_rest(body, guess, NOTE)?;
    packet.within(ErrorScales::uniform(Measure::new(1e-9)?, Measure::new(1e-10)?)?);
    Ok(packet)
}

fn switched(unit: Case) -> Vec<BoundaryEvent> {
    let ev = |id: &[u8], s: u64, inp: BoundaryInput| {
        BoundaryEvent::new(
            InputId::new(Digest::of_canonical(id)),
            SimTime::from_ns(s * SECOND),
            inp,
        )
    };
    fn fin<U>(v: f64) -> Measure<U> {
        Measure::new(v).unwrap()
    }
    let room = Room {
        air: fin(AIR),
        radiant: fin(AIR),
        humidity: fin(HUMIDITY),
        air_speed: fin(1.0),
        pressure: fin(ROOM),
        oxygen: fin(INSPIRED[0]),
        carbon_dioxide: fin(INSPIRED[1]),
        clothing: fin(0.0),
    };
    let mut out = vec![
        ev(b"the room", 0, BoundaryInput::Room(room)),
        ev(b"shut", 0, BoundaryInput::Void(Gate::Shut)),
        ev(b"open", unit.opens, BoundaryInput::Void(Gate::Open)),
    ];
    if let Some(sh) = unit.shuts {
        out.push(ev(b"shut again", sh, BoundaryInput::Void(Gate::Shut)));
    }
    match unit.sleep.asleep_from {
        Some(0) => out.push(ev(b"asleep", 0, BoundaryInput::Sleep(Sleep::Nrem))),
        Some(f) => out.extend([
            ev(b"awake", 0, BoundaryInput::Sleep(Sleep::Awake)),
            ev(b"asleep", f, BoundaryInput::Sleep(Sleep::Nrem)),
        ]),
        None => out.push(ev(b"awake", 0, BoundaryInput::Sleep(Sleep::Awake))),
    }
    out
}

#[derive(Clone, Copy)]
struct Sample {
    at: f64,
    scale: f64,
    phase: f64,
    pressure: f64,
    saturation: f64,
    acidity: f64,
    set_points: [f64; 2],
}

fn trace(
    body: &CompiledBody,
    unit: Case,
    core: &dyn CoupledSolver,
) -> Result<Vec<Sample>, InitializationFailure> {
    let store = MemoryStore::default();
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let mut s = admit_solved(
        body,
        packet(body, unit)?,
        BoundaryPort::new(switched(unit))?,
        core,
        &lens,
        &store,
    )?
    .session;
    let find_r = |k: RowKind| body.rows().iter().find(|r| r.kind() == k).unwrap().id();
    let mem_r = |loc| {
        body.rows()
            .iter()
            .find(|r| matches!(r.kind(), RowKind::Memory(sl) if sl.law.local == loc))
            .unwrap()
            .id()
    };
    let alg_r = |loc| {
        body.rows()
            .iter()
            .find(|r| matches!(r.kind(), RowKind::Algebraic(sl) if sl.law.local == loc))
            .unwrap()
            .id()
    };
    let spec_r = |loc, key| -> Result<RowId, AdmissionError> {
        Ok(find_r(RowKind::Algebraic(Slot {
            law: LawName {
                owner: BloodChemistry::CARD,
                local: loc,
            },
            at: Context::Site(site::<CapillaryBed>(key)?),
        })))
    };
    let lung = site::<CapillaryBed>(LUNG)?;
    let (r_sc, r_ph, r_co2, r_sat, r_ac, r_sp) = (
        alg_r("drive scale"),
        mem_r("breath phase"),
        find_r(RowKind::Amount {
            site: lung,
            species: Species::CarbonDioxide,
            space: Space::Plasma,
        }),
        spec_r("oxygen saturation", LUNG)?,
        spec_r("acidity", BRAIN)?,
        [mem_r("central set point"), mem_r("peripheral set point")],
    );
    let sample = |sess: &Session<'_, Running>| {
        let now = |id| f64::from_bits(sess.record().accepted().value(id).bits()[0]);
        Sample {
            at: sess.record().accepted().time().nanoseconds() as f64 / SECOND as f64,
            scale: now(r_sc),
            phase: now(r_ph),
            pressure: PER_AMOUNT * now(r_co2),
            saturation: now(r_sat),
            acidity: now(r_ac),
            set_points: r_sp.map(now),
        }
    };
    let mut out = vec![sample(&s)];
    while s.record().accepted().time().nanoseconds() < unit.seconds * SECOND {
        let t = s.record().accepted().time().nanoseconds();
        s = run_until(s, SimTime::from_ns(t + 1)).unwrap_or_else(|st| panic!("{:?}", st.fault()));
        out.push(sample(&s));
    }
    Ok(out)
}

fn peripheral(unit: Case, s: &Sample) -> f64 {
    (1.0 - s.saturation) * smooth_max(s.pressure - unit.offset, 0.0, SMOOTHING)
}

fn form(unit: Case, s: &Sample, asleep: f64) -> f64 {
    let rising = unit.gains[1] * (peripheral(unit, s) - s.set_points[1]) / peripheral_width();
    let falling = unit.gains[0] * (s.acidity - s.set_points[0]) / CENTRAL_WIDTH;
    REST - unit.sleep.wake * asleep + (1.0 - unit.sleep.fall * asleep) * (rising - falling)
}

fn scale_form(unit: Case, s: &Sample) -> f64 {
    form(unit, s, unit.sleep.at(s))
}

fn edges(samples: &[Sample]) -> Vec<usize> {
    (1..samples.len())
        .filter(|&i| samples[i].phase < samples[i - 1].phase)
        .collect()
}

fn last_breaths(samples: &[Sample], by: f64) -> &[Sample] {
    let ends: Vec<usize> = edges(samples)
        .into_iter()
        .filter(|&i| samples[i].at <= by)
        .collect();
    &samples[ends[ends.len() - 1 - MEANS]..=ends[ends.len() - 1]]
}

fn mean(breaths: &[Sample], of: impl Fn(&Sample) -> f64) -> f64 {
    let area: f64 = breaths
        .windows(2)
        .map(|p| 0.5 * (of(&p[0]) + of(&p[1])) * (p[1].at - p[0].at))
        .sum();
    area / (breaths[breaths.len() - 1].at - breaths[0].at)
}

fn either_side(samples: &[Sample], at_s: u64) -> (Sample, Sample) {
    let t = at_s as f64;
    (
        *samples.iter().rev().find(|s| s.at < t).unwrap(),
        *samples.iter().find(|s| s.at > t).unwrap(),
    )
}

fn on_its_form(body: &CompiledBody, sleep: Sleeping) -> Result<(), InitializationFailure> {
    let central = Case {
        steps: Steps {
            acidity: 0.01,
            ..STILL
        },
        sleep,
        ..SENSED
    };
    let sat = Case {
        steps: Steps {
            saturation: 0.01,
            ..STILL
        },
        ..central
    };
    let swept = Case {
        offset: rest_plasma()[1] + 3.0 * SMOOTHING,
        steps: Steps {
            saturation: 0.01,
            acidity: 0.01,
            held: 1.0,
            ..STILL
        },
        shuts: Some(SWITCH + 12),
        seconds: 20,
        ..central
    };
    let ref_c = ReferenceIntegrator::new(SECOND / 1_000)
        .with_floor(NonZeroU64::MIN.saturating_add(SECOND / 100_000 - 1));
    let mut classes = [0_usize; 3];
    for unit in [central, sat, swept] {
        let samples = trace(body, unit, &ref_c)?;
        let adm = samples[0];
        let meas = peripheral(unit, &adm);
        let rest = REST - sleep.wake * sleep.at(&adm);
        assert!(
            (adm.set_points[0] - adm.acidity).abs() <= 1e-12 * adm.acidity.abs()
                && (adm.set_points[1] - meas).abs() <= 1e-12 * meas
                && (adm.scale - rest).abs() <= 1e-12
        );
        for s in &samples {
            assert!((s.scale - scale_form(unit, s)).abs() <= 1e-12);
        }
        let (b, a) = either_side(&samples, unit.opens);
        assert!(a.scale > b.scale);
        for s in samples.iter().filter(|s| s.at > unit.opens as f64) {
            let ab = (s.pressure - unit.offset) / SMOOTHING;
            if ab < -2.0 {
                classes[0] += 1;
            } else if ab.abs() <= 1.0 {
                classes[1] += 1;
            } else if ab > 2.0 {
                classes[2] += 1;
            }
        }
    }
    assert!(classes.iter().all(|&c| c >= 10));
    Ok(())
}

#[test]
fn each_sensor_moves_the_drive_scale_by_its_form_above_near_and_below_the_peripheral_offset()
-> Result<(), InitializationFailure> {
    let body = compiled()?;
    on_its_form(&body, AWAKE)?;

    // Awake steady admission + exact zero-bit sleep terms + zero gains holding drive scale at 1.0.
    let core = ng_solver::Core::new(SECOND / 100);
    let adm = trace(&body, Case { seconds: 0, ..SENSED }, &core)?[0];
    assert!(adm.set_points[0].to_bits() == adm.acidity.to_bits() && adm.scale.to_bits() == REST.to_bits());

    let stated = Case {
        steps: Steps {
            saturation: 0.01,
            acidity: 0.01,
            ..STILL
        },
        ..SENSED
    };
    let unstated = Case {
        sleep: Sleeping {
            wake: 0.0,
            fall: 0.0,
            asleep_from: None,
        },
        ..stated
    };
    let bits = |u| -> Result<Vec<[u64; 2]>, InitializationFailure> {
        Ok(trace(&body, u, &core)?
            .iter()
            .map(|s| [s.at.to_bits(), s.scale.to_bits()])
            .collect())
    };
    let (b_st, b_un) = (bits(stated)?, bits(unstated)?);
    assert!(b_st == b_un && b_st.iter().filter(|[_, sc]| *sc != REST.to_bits()).count() >= 10);

    let zero_g = Case {
        gains: [0.0, 0.0],
        steps: Steps {
            saturation: 0.01,
            acidity: 0.01,
            production: 0.1,
            held: 0.0,
        },
        opens: 10,
        seconds: 60,
        ..SENSED
    };
    let zs = trace(&body, zero_g, &core)?;
    assert!(zs.iter().all(|s| s.scale.to_bits() == 1.0_f64.to_bits()));
    let last = zs[zs.len() - 1];
    assert!(
        last.acidity - last.set_points[0] < -1e-3
            && peripheral(zero_g, &last) - last.set_points[1] > 1e-3 * last.set_points[1]
    );
    let period = (PHASES[0] + PHASES[1]) / RATE;
    let ends: Vec<f64> = edges(&zs).into_iter().map(|i| zs[i].at).collect();
    let miss = ends
        .windows(2)
        .map(|p| (p[1] - p[0] - period).abs())
        .fold(0.0_f64, |a, b| if b > a { b } else { a });
    assert!(ends.len() >= 10 && miss <= 1e-4);
    Ok(())
}

#[test]
fn asleep_each_sensor_moves_the_drive_scale_by_its_form_less_the_wake_drive_and_the_gains_fall()
-> Result<(), InitializationFailure> {
    let body = compiled()?;
    on_its_form(&body, ASLEEP)
}

#[test]
fn asleep_with_its_sensors_steady_the_drive_scale_admits_at_its_rest_less_the_wake_drive()
-> Result<(), InitializationFailure> {
    let body = compiled()?;
    let core = ng_solver::Core::new(SECOND / 100);
    let adm = trace(
        &body,
        Case {
            seconds: 0,
            sleep: ASLEEP,
            ..SENSED
        },
        &core,
    )?[0];
    assert_eq!(adm.scale.to_bits(), (REST - WAKE).to_bits());
    Ok(())
}

#[test]
fn awake_the_drive_scale_adds_the_peripheral_arm_to_its_rest_before_it_takes_the_central_arm_away()
-> Result<(), InitializationFailure> {
    let body = compiled()?;
    let unit = Case {
        steps: Steps {
            acidity: 0.01,
            ..STILL
        },
        ..SENSED
    };
    let ref_c = ReferenceIntegrator::new(SECOND / 1_000)
        .with_floor(NonZeroU64::MIN.saturating_add(SECOND / 100_000 - 1));
    let samples = trace(&body, unit, &ref_c)?;
    let pinned = samples
        .iter()
        .find(|s| s.at.to_bits() == 3.002_f64.to_bits())
        .unwrap();
    assert_eq!(pinned.scale.to_bits(), 0x3ff0_2a0e_1d33_0da6);
    Ok(())
}

#[test]
fn a_tenth_more_carbon_dioxide_made_raises_its_pressure_by_a_tenth_over_one_and_the_loops_gain()
-> Result<(), InitializationFailure> {
    let body = compiled()?;
    let core = ng_solver::Core::new(SECOND / 100);
    let stepped = Case {
        steps: Steps {
            production: 0.1,
            ..STILL
        },
        opens: SETTLED,
        seconds: 2 * SETTLED,
        ..SENSED
    };
    let samples = trace(&body, stepped, &core)?;
    let [first, last] = [SETTLED, stepped.seconds].map(|by| last_breaths(&samples, by as f64));
    let [before, after] = [first, last].map(|br| mean(br, |s| s.pressure));
    let [long, short] = [first, last].map(|br| (br[br.len() - 1].at - br[0].at) / MEANS as f64);
    let sc_at = |br: &[Sample], p: f64| {
        scale_form(
            stepped,
            &Sample {
                pressure: p,
                saturation: SATURATION,
                acidity: ACIDITY,
                ..br[br.len() - 1]
            },
        )
    };
    let head = MADE / DIFFUSING[1];
    let ab = before - stepped.offset;
    let slope = 0.5 * (1.0 + ab / (ab * ab + SMOOTHING * SMOOTHING).sqrt());
    let rising = stepped.gains[1] * (1.0 - SATURATION) * slope / peripheral_width();
    let gain = (before - head) * rising / sc_at(first, before);
    let st = stepped.steps.production;
    let linear = st / (1.0 + gain);
    let (mut lo, mut hi) = (before, (1.0 + st) * before);
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if mid < (1.0 + st) * ((before - head) * sc_at(first, before) / sc_at(last, mid) + head) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let (nonlin, meas) = (0.5 * (lo + hi) / before - 1.0, after / before - 1.0);
    assert!((meas - linear).abs() <= 3e-2 * linear && (meas - nonlin).abs() <= 2e-3 * nonlin);
    assert!(((long / short) / (sc_at(last, after) / sc_at(first, before)) - 1.0).abs() <= 1e-5);

    // Sleep steady CO2 pressure rise + held breath CO2 return.
    let sleeps = Case {
        seconds: 2 * SETTLED,
        sleep: Sleeping {
            asleep_from: Some(SETTLED),
            ..AWAKE
        },
        ..SENSED
    };
    let sl_s = trace(&body, sleeps, &core)?;
    let [sf1, sl1] = [SETTLED, sleeps.seconds].map(|by| last_breaths(&sl_s, by as f64));
    let [sb, sa] = [sf1, sl1].map(|br| mean(br, |s| s.pressure));
    let sc_sl = |br: &[Sample], p: f64, asl: f64| {
        form(
            sleeps,
            &Sample {
                pressure: p,
                saturation: SATURATION,
                acidity: ACIDITY,
                ..br[br.len() - 1]
            },
            asl,
        )
    };
    let (awake, fall) = (sc_sl(sf1, sb, 0.0), 1.0 - FALL);
    let ab_s = sb - sleeps.offset;
    let slp_s = 0.5 * (1.0 + ab_s / (ab_s * ab_s + SMOOTHING * SMOOTHING).sqrt());
    let ris_s = sleeps.gains[1] * (1.0 - SATURATION) * slp_s / peripheral_width();
    let gain_s = (sb - head) * ris_s / awake;
    let low_d = REST - WAKE + fall * gain_s;
    let lin_s = (sb - head) * WAKE / low_d;
    let sec_s = fall * ris_s * lin_s * lin_s / low_d;
    let st_fn = |p: f64| head + (sb - head) * awake / sc_sl(sl1, p, 1.0);
    let (mut lo_s, mut hi_s) = (sb, st_fn(sb));
    for _ in 0..200 {
        let mid = 0.5 * (lo_s + hi_s);
        if mid < st_fn(mid) { lo_s = mid } else { hi_s = mid }
    }
    let (whole_s, meas_s) = (0.5 * (lo_s + hi_s) - sb, sa - sb);
    assert!((meas_s - whole_s).abs() <= 2e-3 * whole_s && (meas_s - lin_s).abs() <= 1.25 * sec_s);

    let held_c = Case {
        steps: Steps { held: 1.0, ..STILL },
        opens: SETTLED,
        shuts: Some(SETTLED + 10),
        seconds: 2 * SETTLED,
        ..SENSED
    };
    let hs = trace(&body, held_c, &core)?;
    let [hf, hl] = [SETTLED, held_c.seconds].map(|by| last_breaths(&hs, by as f64));
    let [hb, ha] = [hf, hl].map(|br| mean(br, |s| s.pressure));
    let lung_v = (ELASTANCES[0] * RESTS[0] + ELASTANCES[1] * RESTS[1]) / (ELASTANCES[0] + ELASTANCES[1]);
    let closed = MADE * 10.0 / (lung_v / DRY + 1.0 / PER_AMOUNT);
    let [(h_st, _), (h_end, _)] = [held_c.opens, SETTLED + 10].map(|t| either_side(&hs, t));
    assert!(((h_end.pressure - h_st.pressure) - closed).abs() <= 1e-2 * closed);
    assert!((ha - hb).abs() <= 1e-5 * hb);
    Ok(())
}
