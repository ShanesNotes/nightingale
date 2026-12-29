mod anatomy;
mod day_run;
mod holds;
mod keep_back;
mod packet;
mod schema;
mod table;

pub use anatomy::body_anatomy;
pub use day_run::{
    DayEnd, DayRun, DayRunError, DayRunSpec, DayStop, Minute, MinuteTrace, TracedRow, body_day_run,
};
pub use keep_back::{FluidRoute, KEEP_BACKS, KeepBack};
pub use packet::{
    BodyBreath, body_breath, body_certificate, body_lens, body_packet, body_packet_at_viscosity_exponent,
    body_packet_breath_at_rest, body_packet_for_thermostat_day, body_packet_with_hormones_and_pressure_held,
    body_packet_with_hormones_held_and_arterial_load, body_packet_with_steady_evaporation,
    body_packet_with_the_drive_scale_held, body_start_guess,
};
pub use schema::body_schema;
pub use table::{DEFERRED_ABSORPTION, HOLD_TABLE, Held, Hold, Release};

use crate::{AssemblyCase, CaseAssembly};
use ng_contract::*;
use schema::{CARBON_LEAK, NITROGEN_LEAK, OXYGEN_LEAK, VASOPRESSIN_LEAK, WATER_LOSS, WATER_PER_VOLUME};

pub struct WholeBody;
impl CaseAssembly for WholeBody {
    fn compiled() -> Result<CompiledBody, AdmissionError> {
        whole_body()
    }
    fn packet(body: &CompiledBody) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
        body_packet(body)
    }
    fn lens(body: &CompiledBody) -> Result<ObservationLens, AdmissionError> {
        body_lens(body)
    }
    fn anchored(at: SimTime) -> Vec<BoundaryEvent> {
        vec![
            body_awake(at),
            body_room(at),
            body_clock(at),
            body_standing_intake(at, STANDING_INTAKE_EXPONENT),
        ]
    }
}
pub type BodyCase = AssemblyCase<WholeBody>;

/// The length is a power of two seconds because a delivery's drive is its amount over its length: over a power of two
/// seconds it is each rate to the bit, and over some other lengths it is not (water's over 60 s is one ulp low).
const STANDING_INTAKE_EXPONENT: u32 = 18;
const _: () = assert!(
    (1_u64 << STANDING_INTAKE_EXPONENT) > 48 * 3_600,
    "the standing intake outlasts a 48-hour run"
);

/// The standing intake from `from` for `1 << exponent` seconds.
pub fn body_standing_intake(from: SimTime, exponent: u32) -> BoundaryEvent {
    let ends = (1_u64.checked_shl(exponent))
        .and_then(|seconds| seconds.checked_mul(1_000_000_000))
        .and_then(|length| from.nanoseconds().checked_add(length))
        .expect("the standing intake ends past the last instant a SimTime holds");
    let seconds = 1_u64 << exponent;
    let span = seconds as f64;
    let ends = SimTime::from_ns(ends);
    let meal = Meal::new(ends)
        .with(measure::<Water>(0.03 * WATER_PER_VOLUME * span))
        .with(measure::<Sodium>(span))
        .with(measure::<Potassium>(0.05 * span))
        .with(measure::<Chloride>(1.05 * span));
    let mut name = b"the standing intake".to_vec();
    name.extend_from_slice(&from.nanoseconds().to_le_bytes());
    name.extend_from_slice(&seconds.to_le_bytes());
    let id = InputId::new(Digest::of_canonical(&name));
    BoundaryEvent::new(id, from, BoundaryInput::Meal(meal))
}

/// The body reads sleep, so every admission of it states sleep at the anchor, or admission refuses it as unstated.
pub fn body_awake(at: SimTime) -> BoundaryEvent {
    let id = InputId::new(Digest::of_canonical(b"awake at the anchor"));
    BoundaryEvent::new(id, at, BoundaryInput::Sleep(Sleep::Awake))
}

/// The skin's losses read the room, so every admission of the body states one: still air at 25 degrees Celsius, half
/// saturated, and light clothing.
pub fn body_room(at: SimTime) -> BoundaryEvent {
    let id = InputId::new(Digest::of_canonical(b"the body's room at the anchor"));
    let room = Room {
        air: measure(298.15),
        radiant: measure(298.15),
        humidity: measure(0.5),
        air_speed: measure(1.0),
        pressure: measure(760.0),
        oxygen: measure(0.21),
        carbon_dioxide: measure(0.0004),
        clothing: measure(0.6),
    };
    BoundaryEvent::new(id, at, BoundaryInput::Room(room))
}

/// The set point's target reads the clock, so every admission of the body states the time of day at the anchor.
pub fn body_clock(at: SimTime) -> BoundaryEvent {
    const DAY: u64 = 24 * 3_600 * 1_000_000_000;
    let id = InputId::new(Digest::of_canonical(b"the clock at the anchor"));
    let since_midnight_ns = at.nanoseconds() % DAY;
    BoundaryEvent::new(id, at, BoundaryInput::Clock(Clock { since_midnight_ns }))
}

fn measure<U>(value: f64) -> Measure<U> {
    Measure::new(value).unwrap_or_else(|_| unreachable!("a finite room"))
}

#[derive(Clone, Copy)]
enum Added {
    Nothing,
    Leaks,
    WaterLoss,
}

fn exits(body: &mut Assembly<'_>, added: Added) -> Result<(), AdmissionError> {
    let (mut laws, ports) = body.boundary()?.parts();
    let urine = ports.route::<Water>("urine")?.route;
    let rest = laws.parameter::<Water>(ParameterKey::new("bd.bladder-rest"), Admissible::nonnegative());
    let voiding =
        laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.bladder-speed"), Admissible::positive());
    let width = laws.parameter::<Rate<Water>>(ParameterKey::new("bd.bladder-width"), Admissible::positive());
    let class = RateClass::new(RateBand::Hours, 3_600_000_000_000)?;
    let rate = laws.kernel(|mut k| {
        let (held, floor, pace) = (
            k.read(&urine.amount::<Water>()),
            k.parameter(&rest),
            k.parameter(&voiding),
        );
        let draining = k.relax(held, floor, pace);
        let (zero, soft) = (k.zero(), k.parameter(&width));
        let rate = k.smooth_max(draining, zero, soft);
        k.finish(rate, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(&urine, rate));
    deliver::<Water>(&mut laws, &ports, "gut water", class)?;
    deliver::<Sodium>(&mut laws, &ports, "gut sodium", class)?;
    deliver::<Potassium>(&mut laws, &ports, "gut potassium", class)?;
    deliver::<Chloride>(&mut laws, &ports, "gut chloride", class)?;
    deliver::<Glucose>(&mut laws, &ports, "gut glucose", class)?;
    deliver::<Triglyceride>(&mut laws, &ports, "gut triglyceride", class)?;
    deliver::<AminoAcids>(&mut laws, &ports, "gut amino acids", class)?;
    deliver::<DietBase>(&mut laws, &ports, "gut diet base", class)?;
    deliver::<Calcium>(&mut laws, &ports, "gut calcium", class)?;
    deliver::<Phosphate>(&mut laws, &ports, "gut phosphate", class)?;
    deliver::<Magnesium>(&mut laws, &ports, "gut magnesium", class)?;
    deliver::<Iron>(&mut laws, &ports, "gut iron", class)?;
    match added {
        Added::Nothing => {}
        Added::Leaks => {
            leak::<Oxygen>(&mut laws, &ports, (OXYGEN_LEAK, "bd.oxygen-leak"), class)?;
            leak::<CarbonDioxide>(&mut laws, &ports, (CARBON_LEAK, "bd.carbon-dioxide-leak"), class)?;
            leak::<NitrogenGas>(&mut laws, &ports, (NITROGEN_LEAK, "bd.nitrogen-gas-leak"), class)?;
            leak::<Vasopressin>(
                &mut laws,
                &ports,
                (VASOPRESSIN_LEAK, "bd.vasopressin-leak"),
                class,
            )?;
        }
        Added::WaterLoss => leak::<Water>(&mut laws, &ports, (WATER_LOSS, "bd.water-loss"), class)?,
    }
    body.add(laws.finish());
    Ok(())
}

fn deliver<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    name: &'static str,
    class: RateClass,
) -> Result<(), AdmissionError> {
    let BoundaryRoute { route, drive } = ports.route::<Q>(name)?;
    let rate = laws.kernel(|mut k| {
        let meal = k.read(&drive);
        k.finish(meal, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(&route, rate));
    Ok(())
}

fn leak<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    (route, key): (&'static str, &'static str),
    class: RateClass,
) -> Result<(), AdmissionError> {
    let route = ports.route::<Q>(route)?.route;
    let rate = laws.parameter::<Rate<Q>>(ParameterKey::new(key), Admissible::finite());
    let kernel = laws.kernel(|mut k| {
        let (rate, open) = (k.parameter(&rate), k.voiding());
        let value = k.scale(rate, open);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(&route, kernel));
    Ok(())
}

/// The composition root of the whole body: the slice's systems, and every other card held.
pub fn whole_body() -> Result<CompiledBody, AdmissionError> {
    assembled(body_schema()?, Added::Nothing)
}

/// The whole body with four steady leaks for its certificate's tests, each into the body at the signed rate its
/// parameter states times the void gate, so a shut gate shuts them and an open one opens them: `bd.oxygen-leak` and
/// `bd.carbon-dioxide-leak` into the arteries' blood, `bd.nitrogen-gas-leak` into the pulmonary bed's gas, and
/// `bd.vasopressin-leak` into the central veins. Nothing else reads the gate.
pub fn whole_body_leaking() -> Result<CompiledBody, AdmissionError> {
    let mut schema = body_schema()?;
    schema::leaks(&mut schema)?;
    assembled(schema, Added::Leaks)
}

/// The whole body with one synthetic route for the liver bed's fast: water out of the central veins' blood at the
/// rate `bd.water-loss` states times the void gate, so the blood loses in a minute what a fast takes from it in hours.
/// No body loses water this way.
pub fn whole_body_losing_water() -> Result<CompiledBody, AdmissionError> {
    let mut schema = body_schema()?;
    schema::water_loss(&mut schema)?;
    assembled(schema, Added::WaterLoss)
}

fn assembled(schema: Schema, added: Added) -> Result<CompiledBody, AdmissionError> {
    assemble(schema, |mut body| {
        holds::hold_every_card(&mut body)?;
        exits(&mut body, added)?;
        let fragment = ng_cardiovascular::declare_in_the_whole_body(body.cardiovascular()?)?;
        body.add(fragment);
        let fragment = ng_fluids::declare_in_the_whole_body_with_cells(body.fluids()?)?;
        body.add(fragment);
        let fragment = ng_renal::declare_in_the_whole_body(body.renal()?)?;
        body.add(fragment);
        let fragment = ng_nervous::declare_in_the_whole_body(body.nervous()?)?;
        body.add(fragment);
        let held_en = holds::en::endocrine(&mut body)?;
        let (mut laws, ports) = body.endocrine(Some(held_en))?.parts();
        ng_endocrine::declare(&mut laws, &ports)?;
        body.add(laws.finish());
        let fragment = ng_receptor::declare_in_the_whole_body(body.receptor()?)?;
        body.add(fragment);
        body.compile()
    })
}

#[cfg(test)]
mod placement {
    use super::*;

    type Moved = (&'static str, Species, Space, i64);

    fn placed(body: &CompiledBody, card: &str, laws: &[&str]) -> Vec<(&'static str, Vec<Moved>)> {
        let mut placed: Vec<(&str, Vec<Moved>)> = (body.columns().iter())
            .filter(|column| column.origin().owner == card && laws.contains(&column.origin().local))
            .map(|column| {
                let terms = (column.terms().iter())
                    .filter_map(|&(row, sign)| match body.rows()[row.index()].kind() {
                        RowKind::Amount { site, space, species } => Some((site.key(), species, space, sign)),
                        RowKind::Memory(_) | RowKind::Algebraic(_) => None,
                    })
                    .collect();
                (column.origin().local, terms)
            })
            .collect();
        placed.sort();
        placed
    }

    #[test]
    fn the_airway_heat_leaves_the_airway_store_beside_the_water_it_follows() -> Result<(), AdmissionError> {
        let body = whole_body()?;
        let thermal = ("conducting airway", Species::Energy, Space::Thermal, -1);
        let gas = ("conducting airway", Species::Water, Space::Gas, -1);
        assert_eq!(
            placed(&body, Respiratory::CARD, &["airway heat", "expired water"]),
            [("airway heat", vec![thermal]), ("expired water", vec![gas])]
        );
        let declarations = body.conserved_basis().coverage().declarations();
        let respiratory = (declarations.iter())
            .find(|card| card.card() == Respiratory::CARD)
            .expect("the respiratory card's declaration for the pleural fluid");
        assert!(respiratory.routes().is_empty() && respiratory.species().is_empty());
        assert!(respiratory.spaces().is_empty());
        Ok(())
    }

    /// Ticket 12's placement.
    #[test]
    fn each_heat_law_moves_the_stores_ticket_12_places_it_on() -> Result<(), AdmissionError> {
        let body = whole_body()?;
        let laws = [
            "conduction",
            "dry heat loss",
            "skin evaporation",
            "skin evaporative heat",
            "sweat chloride",
            "sweat sodium",
            "sweat water",
        ];
        let thermal = |site, sign| (site, Species::Energy, Space::Thermal, sign);
        let skin_bed = |species| ("skin bed", species, Space::Interstitium, -1);
        assert_eq!(
            placed(&body, Metabolism::CARD, &laws),
            [
                (
                    "conduction",
                    vec![thermal("body", -1), thermal("conducting airway", 1)]
                ),
                (
                    "conduction",
                    vec![thermal("body", -1), thermal("skin heat site", 1)]
                ),
                ("dry heat loss", vec![thermal("skin heat site", -1)]),
                ("skin evaporation", vec![skin_bed(Species::Water)]),
                ("skin evaporative heat", vec![thermal("skin heat site", -1)]),
                ("sweat chloride", vec![skin_bed(Species::Chloride)]),
                ("sweat sodium", vec![skin_bed(Species::Sodium)]),
                ("sweat water", vec![skin_bed(Species::Water)]),
            ]
        );
        assert_eq!(
            placed(&body, Cardiovascular::CARD, &["heat carried by blood"]),
            [(
                "heat carried by blood",
                vec![thermal("body", -1), thermal("skin heat site", 1)]
            )]
        );
        Ok(())
    }
}
