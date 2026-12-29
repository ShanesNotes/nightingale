extern crate alloc;

mod body_common;

use body_common::{
    CEILINGS, Counted, Counts, MILLISECOND, QUARTER, RULE, SECOND, Sits, WIDEST, burned, burns, count,
    error_scale, every_column, finite, holds, lead, over_ceilings, pays_work, structural_counts,
};
use core::f64::consts::FRAC_1_SQRT_2;
use core::fmt::Write;
use core::num::NonZeroU64;
use ng_contract::*;
use ng_validate::*;

const SET_POINT_MEAN: f64 = 310.15;
const SET_POINT_SPEED: f64 = 1e-4;
const SET_POINT_OFFSETS: [f64; 2] = [1.0, -1.0];
const SET_POINT_NOTE: &str = "set point fixture: synthetic";
/// `a_1`, `b_1`, `a_2`, `b_2` and `d` of the set point's target, distinct and none the packet's, so a swapped, dropped
/// or sign-turned term moves the rate far past its tolerance.
const SET_POINT_TERMS: [(&str, f64); 5] = [
    ("ns.target-day-cosine", 0.7),
    ("ns.target-day-sine", -0.6),
    ("ns.target-half-day-cosine", 0.25),
    ("ns.target-half-day-sine", -0.35),
    ("ns.target-sleep-step", -0.9),
];
/// The hours the fixture states the clock at, its sleep state, and the factor on each of `SET_POINT_TERMS` there: `C`,
/// `S`, `C C - S S`, `S C` and `s`.
const SET_POINT_TIMES: [(u64, Sleep, [f64; 5]); 4] = [
    (0, Sleep::Awake, [1.0, 0.0, 1.0, 0.0, 0.0]),
    (3, Sleep::Awake, [FRAC_1_SQRT_2, FRAC_1_SQRT_2, 0.0, 0.5, 0.0]),
    (6, Sleep::Awake, [0.0, 1.0, -1.0, 0.0, 0.0]),
    (3, Sleep::Nrem, [FRAC_1_SQRT_2, FRAC_1_SQRT_2, 0.0, 0.5, 1.0]),
];

/// Past 1e7 come the commands at which the cap written as a smooth minimum passed one (just under 2^49, then just over
/// 1e16) or, from 1e20, gave 2.4876e-3, `-m(0) / (1 - m(0))`, the drive of a capped command of zero.
const SHIVER_COMMANDS: [f64; 16] = [
    0.0,
    1e-3,
    0.05,
    0.3,
    1.0,
    1.7,
    2.0,
    5.0,
    1e3,
    1e6,
    1e7,
    562_949_953_421_311.94,
    10_000_000_000_000_002.0,
    1e20,
    1e100,
    1e150,
];
/// At 1e7 the drive is one.
const SHIVER_UNDER_ONE: f64 = 1e6;
/// The sweep's binades are 2^-20 to 2^511, by their biased binary64 exponents: past 2^512 a command's square is not
/// finite.
const BIAS: u64 = 1023;
const SWEPT_FROM: u64 = BIAS - 20;
const SWEPT_TO: u64 = BIAS + 511;
/// Four commands a binade: its power, the power's neighbours below and above, and one and a half times the power.
const SWEPT: usize = 2_128;
const SHIVER_WIDTH: f64 = 0.1;
const SHIVER_NOTE: &str = "shiver drive fixture: synthetic";

fn set_point_fixture() -> Result<CompiledBody, AdmissionError> {
    let origin = Position::new(Measure::new(0.0)?, Measure::new(0.0)?, Measure::new(0.0)?);
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin);
    let schema = Schema::new(map.finish()?)?;
    assemble(schema, |mut body| {
        let (mut ns, _) = body.nervous()?.parts();
        let set_point = ns.set_point::<Temperature>("thermostat set point", Admissible::finite());
        ng_nervous::thermostat_set_point(&mut ns, &set_point)?;
        body.add(ns.finish());
        body.compile()
    })
}

fn set_point_packet(
    body: &CompiledBody,
    start: f64,
) -> Result<ParameterPacket<SyntheticFixture>, InitializationFailure> {
    let mut packet = ParameterPacket::new();
    for (key, value) in [("ns.thermostat-target", SET_POINT_MEAN)]
        .into_iter()
        .chain(SET_POINT_TERMS)
    {
        let value = Measure::<Temperature>::new(value)?;
        packet.synthetic(ParameterKey::new(key), Binding::Body, value, SET_POINT_NOTE)?;
    }
    let speed = Measure::<Rate<Dimensionless>>::new(SET_POINT_SPEED)?;
    packet.synthetic(
        ParameterKey::new("ns.thermostat-speed"),
        Binding::Body,
        speed,
        SET_POINT_NOTE,
    )?;
    packet.start_rest(
        body,
        |kind| match kind {
            RowKind::Memory(_) => start,
            _ => SET_POINT_MEAN,
        },
        SET_POINT_NOTE,
    )?;
    packet.within(ErrorScales::uniform(Measure::new(1e-12)?, Measure::new(1e-13)?)?);
    Ok(packet)
}

fn set_point_port(hour: u64, sleep: Sleep) -> Result<BoundaryPort, AdmissionError> {
    let (origin, id) = (SimTime::from_ns(0), |name: &[u8]| {
        InputId::new(Digest::of_canonical(name))
    });
    let since_midnight_ns = hour * 3_600 * SECOND;
    BoundaryPort::new(vec![
        BoundaryEvent::new(
            id(b"the fixture's clock"),
            origin,
            BoundaryInput::Clock(Clock { since_midnight_ns }),
        ),
        BoundaryEvent::new(id(b"the fixture's sleep"), origin, BoundaryInput::Sleep(sleep)),
    ])
}

fn shiver_fixture() -> Result<CompiledBody, AdmissionError> {
    let origin = Position::new(Measure::new(0.0)?, Measure::new(0.0)?, Measure::new(0.0)?);
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin);
    let schema = Schema::new(map.finish()?)?;
    assemble(schema, |mut body| {
        let (mut ns, _) = body.nervous()?.parts();
        let class = RateClass::new(RateBand::Reflex, SECOND)?;
        let command = ns.algebraic::<Dimensionless>("shiver command", Admissible::nonnegative());
        let stated = ns.parameter::<Dimensionless>(
            ParameterKey::new("fixture.shiver-command"),
            Admissible::nonnegative(),
        );
        let residual = ns.kernel(|mut k| {
            let (held, value) = (k.algebraic(&command), k.parameter(&stated));
            let residual = k.subtract(held, value);
            k.finish(residual, ns.every_mode(), class)
        });
        ns.residual(&command, residual);
        ng_nervous::shiver_drive(&mut ns, &command)?;
        body.add(ns.finish());
        body.compile()
    })
}

fn swept_commands() -> Vec<f64> {
    let mut commands = Vec::with_capacity(SWEPT);
    for exponent in SWEPT_FROM..=SWEPT_TO {
        let power = exponent << 52;
        commands.extend([power - 1, power, power + 1, power | 1 << 51].map(f64::from_bits));
    }
    commands
}

fn stated_shiver_drives(commands: &[f64]) -> Result<Vec<f64>, InitializationFailure> {
    let body = shiver_fixture()?;
    let drive = (body.rows().iter())
        .find(|row| matches!(row.kind(), RowKind::Algebraic(slot) if slot.law.local == "shiver_drive"))
        .expect("the shiver drive's row")
        .id();
    let mut drives = Vec::with_capacity(commands.len());
    for &command in commands {
        let mut packet = ParameterPacket::new();
        for (key, value) in [
            ("fixture.shiver-command", command),
            ("ns.shiver-cap", 1.0),
            ("ns.shiver-cap-width", SHIVER_WIDTH),
        ] {
            let value = Measure::<Dimensionless>::new(value)?;
            packet.synthetic(ParameterKey::new(key), Binding::Body, value, SHIVER_NOTE)?;
        }
        packet.start_rest(&body, |_| 0.0, SHIVER_NOTE)?;
        packet.within(ErrorScales::uniform(Measure::new(1e-12)?, Measure::new(1e-13)?)?);
        let core = ng_solver::Core::new(SECOND / 1_000);
        let store = MemoryStore::default();
        let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
        let port = BoundaryPort::new(Vec::new())?;
        let session = admit_solved(&body, packet, port, &core, &lens, &store)?.session;
        drives.push(lead(session.record().accepted().value(drive)));
    }
    Ok(drives)
}

fn exactly(figure: f64) -> [u64; 2] {
    Compensated::of(&Measure::<Dimensionless>::new(figure).expect("finite")).bits()
}

fn assert_body_rule(body: &CompiledBody, policy: &CertificatePolicy) {
    let (windows, rates) = policy.edges().expect("windows between breath edges");
    assert_eq!(windows.widest_ns() as f64, WIDEST.1 * SECOND as f64);
    assert_eq!(
        (windows.settling_ns(), windows.length_ns().get()),
        (20 * SECOND, 10 * SECOND),
        "the settling time and the window's length"
    );
    let mut held = [0; RULE.len()];
    for quantity in body.conserved_basis().ids() {
        let rate = rates.iter().find(|rate| rate.quantity() == quantity);
        let row =
            (RULE.iter().enumerate()).find(|(_, (book, sits, _))| holds(body, (*book, *sits), quantity));
        let Some((index, &(book, _, [(_, drift), (_, settled), (_, settling)]))) = row else {
            assert!(
                rate.is_none(),
                "{quantity:?} is rated and no row of RULE holds it"
            );
            continue;
        };
        held[index] += 1;
        let rate = rate.unwrap_or_else(|| panic!("{quantity:?} of {book:?} is not rated"));
        assert_eq!(
            (
                policy.drift(quantity).map(|bound| bound.bits()),
                rate.settled().bits(),
                rate.settling().map(|bound| bound.bits())
            ),
            (Some(exactly(drift)), exactly(settled), Some(exactly(settling))),
            "{quantity:?} of {book:?}"
        );
    }
    assert!(held.iter().all(|&count| count > 0), "{held:?}");
}

fn the_bodys_policy_with_its_times_moved(late_ns: u64, longer_ns: u64) -> (CompiledBody, CertificatePolicy) {
    struct Fixed;
    fn bound(book: Book, sits: Sits) -> Option<f64> {
        let (_, _, [(_, fixed), ..]) = RULE.iter().find(|(of, at, _)| (*of, *at) == (book, sits))?;
        Some(*fixed)
    }
    fn species_book(species: Species) -> Book {
        if species == Species::Energy {
            Book::Energy
        } else {
            Book::Of(species)
        }
    }
    impl DriftTable for Fixed {
        fn names(&self, species: Species) -> bool {
            bound(species_book(species), Sits::Anywhere).is_some()
        }
        fn drift<Q: Substance>(&self) -> Result<Measure<Q>, AdmissionError> {
            Measure::new(bound(species_book(Q::SPECIES), Sits::Anywhere).expect("a named row"))
        }
        fn element(
            &self,
            element: Element,
            _sites: &[SiteId],
        ) -> Result<Option<Measure<Atoms>>, AdmissionError> {
            bound(Book::Element(element), Sits::Anywhere)
                .map(Measure::new)
                .transpose()
        }
    }

    let body = whole_body().expect("compiled");
    let window = NonZeroU64::new(10 * SECOND).expect("a window");
    let sliding = SlidingWindows::new(window, 60 * SECOND).expect("windows");
    let stated = body_certificate(&body, sliding).expect("a policy");
    let (edges, rates) = stated.edges().expect("windows between breath edges");
    let build = |settling, length| {
        let times = EdgeWindows::new(edges.clock(), settling, length, edges.widest_ns());
        certificate_with(&body, sliding, &Fixed)
            .expect("the fixed bounds")
            .between_edges(times, rates.to_vec())
            .expect("the body's rated rows")
    };
    let (settling, length) = (edges.settling_ns(), edges.length_ns());
    assert_eq!(build(settling, length).digest(), stated.digest());
    let moved = build(settling + late_ns, length.saturating_add(longer_ns));
    assert_ne!(moved.digest(), stated.digest());
    (body, moved)
}

#[test]
fn a_count_over_its_ceiling_fails_and_names_that_count() {
    let ceilings = Counts {
        rows: 10,
        jacobian_nonzeros: 20,
        steps: 30,
        solves: 40,
    };
    assert_eq!(over_ceilings(ceilings, ceilings), Vec::<&str>::new());
    let cases = [
        ("rows", Counts { rows: 11, ..ceilings }),
        (
            "jacobian_nonzeros",
            Counts {
                jacobian_nonzeros: 21,
                ..ceilings
            },
        ),
        (
            "steps",
            Counts {
                steps: 31,
                ..ceilings
            },
        ),
        (
            "solves",
            Counts {
                solves: 41,
                ..ceilings
            },
        ),
    ];
    for (name, counts) in cases {
        assert_eq!(over_ceilings(counts, ceilings), [name]);
    }
}

#[test]
fn counted_core_counts_solves_and_structural_counts_read_jacobian_nonzeros()
-> Result<(), InitializationFailure> {
    let fixture = set_point_fixture()?;
    let packet = set_point_packet(&fixture, SET_POINT_MEAN + 1.0)?;
    let core = Counted::new(SECOND / 1_000);
    let store = MemoryStore::default();
    let lens = fixture.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let port = set_point_port(0, Sleep::Awake)?;
    let session = admit_solved(&fixture, packet, port, &core, &lens, &store)?.session;
    if let Err(stopped) = run_until(session, SimTime::from_ns(10 * MILLISECOND)) {
        panic!("{:?}", stopped.fault());
    }
    assert!(core.solves.get() > 0, "the counted core recorded no solve");

    let body = whole_body()?;
    let (rows, nonzeros) = structural_counts(&body);
    assert_eq!(rows, body.rows().len());
    assert_eq!(nonzeros, body.sparsity().unknowns().len());
    assert!(nonzeros > rows);
    assert!(rows < CEILINGS.rows && nonzeros < CEILINGS.jacobian_nonzeros);
    Ok(())
}

#[test]
fn each_figure_of_rule_is_the_bodys_policy_bit_for_bit() {
    let body = whole_body().expect("compiled");
    let window = NonZeroU64::new(10 * SECOND).expect("a window");
    let policy = body_certificate(&body, SlidingWindows::new(window, 60 * SECOND).expect("windows"))
        .expect("a policy");
    assert_body_rule(&body, &policy);
}

#[test]
#[should_panic(expected = "the settling time and the window's length")]
fn rule_refuses_the_bodys_policy_with_a_settling_time_one_nanosecond_late() {
    let (body, policy) = the_bodys_policy_with_its_times_moved(1, 0);
    assert_body_rule(&body, &policy);
}

#[test]
#[should_panic(expected = "the settling time and the window's length")]
fn rule_refuses_the_bodys_policy_with_windows_one_nanosecond_longer() {
    let (body, policy) = the_bodys_policy_with_its_times_moved(0, 1);
    assert_body_rule(&body, &policy);
}

#[test]
fn the_held_packet_moves_with_the_breath_rate_it_is_given() {
    let body = whole_body().expect("compiled");
    let held = |rate: Measure<Rate<Dimensionless>>| {
        let packet = body_packet_with_the_drive_scale_held(&body, rate).expect("a packet");
        body.bind(packet).expect("bound").packet_hash().digest()
    };
    let rhythm = body_breath().expect("the breath").rate;
    assert_ne!(held(finite(QUARTER)), held(rhythm));
}

#[test]
fn the_heat_report_credits_each_column_only_what_it_puts_in_the_core() {
    let body = whole_body().expect("compiles");
    let columns = every_column(&body);
    let core = body_common::site::<TissueSite>("body");
    let (mut works, mut transfers) = (0, 0);
    for column in &columns {
        let from = vec![0.0; columns.len()];
        let mut to = from.clone();
        to[column.index()] = 1.0;
        let credited = burned(&body, &columns, &from, &to).to_core;
        let into_core = count(&body, *column, |site, species, space| {
            site == core && species == Species::Energy && space == Space::Thermal
        });
        let from_beds = count(&body, *column, |site, species, space| {
            site.key().ends_with(" bed") && species == Species::Energy && space == Space::Thermal
        });
        if pays_work(&body, *column) {
            assert_eq!(credited, 0.0, "a work column is credited {credited} at the core");
            works += 1;
        } else if !burns(&body, *column) && from_beds < 0.0 {
            assert_eq!(
                credited, into_core,
                "a bed's heat column is credited {credited} for {into_core}"
            );
            transfers += 1;
        }
    }
    assert_eq!(works, 22);
    assert!(
        transfers >= 11,
        "{transfers} columns move a bed's heat to the core"
    );
}

/// Research 12's set point row, `dT_set/dt = k_set deviation(T_target, T_set)` with
/// `T_target = M + a_1 C + b_1 S + a_2 (C C - S S) + b_2 S C + d s`, on a fixture that starts the set point a stated
/// offset above and below the set point's target at three clock times awake and at one of them asleep: the whole body
/// admits its set point on the set point's target, where the rate is zero.
#[test]
fn the_thermostats_set_point_moves_toward_its_target_at_its_speed_from_above_and_below()
-> Result<(), InitializationFailure> {
    let body = set_point_fixture()?;
    let row = (body.rows().iter())
        .find(|row| matches!(row.kind(), RowKind::Memory(slot) if slot.law.local == "thermostat set point"))
        .expect("the set point's row")
        .id();
    let mut report = String::new();
    for (hour, sleep, factors) in SET_POINT_TIMES {
        let target = (SET_POINT_TERMS.iter().zip(factors))
            .fold(SET_POINT_MEAN, |sum, (&(_, term), factor)| sum + term * factor);
        for offset in SET_POINT_OFFSETS {
            let packet = set_point_packet(&body, target + offset)?;
            let core = ng_solver::Core::new(SECOND / 1_000);
            let store = MemoryStore::default();
            let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
            let port = set_point_port(hour, sleep)?;
            let session = admit_solved(&body, packet, port, &core, &lens, &store)?.session;
            let from = session.record().accepted().value(row);
            let session = match run_until(session, SimTime::from_ns(SECOND)) {
                Ok(reached) => reached,
                Err(stopped) => panic!("{:?}", stopped.fault()),
            };
            let view = session.record().accepted();
            let (to, over) = (view.value(row), view.time().nanoseconds() as f64 / SECOND as f64);
            let moved = lead(to.minus(from)) / over;
            let [first, last] = [from, to].map(|value| SET_POINT_SPEED * (target - lead(value)));
            let (low, high) = if first < last {
                (first, last)
            } else {
                (last, first)
            };
            let slack = SET_POINT_SPEED * error_scale(target);
            assert!(
                low - slack <= moved && moved <= high + slack,
                "at {hour:02}:00 {sleep:?}, started {offset} K from the set point's target, the set point moves \
                 {moved:e} a second, its form {first:e} to {last:e}"
            );
            writeln!(
                report,
                "at {hour:02}:00 {sleep:?}, started {offset:+.1} K from the set point's target {target:.6} at {:.6}: \
                 moves {moved:.9e} a second over the first second",
                lead(from)
            )
            .expect("a string takes it");
        }
    }
    expect_test::expect![[r#"
        at 00:00 Awake, started +1.0 K from the set point's target 311.100000 at 312.100000: moves -9.999499764e-5 a second over the first second
        at 00:00 Awake, started -1.0 K from the set point's target 311.100000 at 310.100000: moves 9.999499764e-5 a second over the first second
        at 03:00 Awake, started +1.0 K from the set point's target 310.045711 at 311.045711: moves -9.999499764e-5 a second over the first second
        at 03:00 Awake, started -1.0 K from the set point's target 310.045711 at 309.045711: moves 9.999499764e-5 a second over the first second
        at 06:00 Awake, started +1.0 K from the set point's target 309.300000 at 310.300000: moves -9.999499764e-5 a second over the first second
        at 06:00 Awake, started -1.0 K from the set point's target 309.300000 at 308.300000: moves 9.999499764e-5 a second over the first second
        at 03:00 Nrem, started +1.0 K from the set point's target 309.145711 at 310.145711: moves -9.999499764e-5 a second over the first second
        at 03:00 Nrem, started -1.0 K from the set point's target 309.145711 at 308.145711: moves 9.999499764e-5 a second over the first second
    "#]]
    .assert_eq(&report);
    Ok(())
}

/// Ticket 12's ruling on the shiver drive, a model default that departs from research 12's `smooth_min(u, 1, w)`:
/// `(m(u) - m(0)) / (1 - m(0))` with `m(u) = 1 - smooth_max(1 - u, 0, w)`.
#[test]
fn the_shiver_drive_is_zero_at_a_zero_command_rises_under_one_between_listed_commands_to_1e6_and_stays_within_zero_and_one_to_1e154()
-> Result<(), InitializationFailure> {
    const ZERO: &str = "zero at a zero command";
    const BOUND: &str = "from zero to at most one for every nonnegative command whose square is finite";
    const RISE: &str = "between the shiver fixture's listed commands it rises under one to a command of 1e6";
    let drives = stated_shiver_drives(&SHIVER_COMMANDS)?;
    assert!(
        drives[0] == 0.0,
        "shiver_drive's doc comment: \"{ZERO}\", but the drive is {:e}",
        drives[0]
    );
    for (command, &drive) in SHIVER_COMMANDS.into_iter().zip(&drives) {
        assert!(
            (0.0..=1.0).contains(&drive),
            "shiver_drive's doc comment: \"{BOUND}\", but at a command of {command:e} the drive is {drive:e}"
        );
    }
    let rising = SHIVER_COMMANDS
        .into_iter()
        .filter(|&command| command <= SHIVER_UNDER_ONE);
    for ((below, above), pair) in rising.clone().zip(rising.skip(1)).zip(drives.windows(2)) {
        assert!(
            pair[1] > pair[0] && pair[1] < 1.0,
            "shiver_drive's doc comment: \"{RISE}\", but from a command of {below:e} to {above:e} the drive goes \
             from {:e} to {:e}",
            pair[0],
            pair[1]
        );
    }
    let at_one = (SHIVER_COMMANDS.iter())
        .position(|&command| command == SHIVER_UNDER_ONE)
        .expect("a listed command");
    let [(below, under), (above, next)] = [at_one, at_one + 1].map(|at| (SHIVER_COMMANDS[at], drives[at]));
    assert!(
        next >= under,
        "the shiver drive falls from {under:e} at a command of {below:e} to {next:e} at the next listed command, \
         {above:e}"
    );
    let swept = swept_commands();
    assert_eq!(swept.len(), SWEPT, "four commands a binade from 2^-20 to 2^511");
    for (command, drive) in swept.iter().zip(stated_shiver_drives(&swept)?) {
        assert!(
            (0.0..=1.0).contains(&drive),
            "shiver_drive's doc comment: \"{BOUND}\", but at a command of {command:e} the drive is {drive:e}"
        );
    }
    Ok(())
}

#[test]
fn element_edge_rates_pass_combination_sites_to_drift_table() -> Result<(), AdmissionError> {
    struct SiteSensitive(EdgeWindows);
    impl DriftTable for SiteSensitive {
        fn names(&self, _: Species) -> bool {
            false
        }
        fn drift<Q: Substance>(&self) -> Result<Measure<Q>, AdmissionError> {
            Measure::new(1.0)
        }
        fn edges(&self) -> Option<EdgeWindows> {
            Some(self.0)
        }
        fn element_rate(
            &self,
            _: Element,
            at: &[SiteId],
        ) -> Result<Option<[Measure<Rate<Atoms>>; 2]>, AdmissionError> {
            let value = if at.is_empty() { 10.0 } else { 20.0 };
            Ok(Some([Measure::new(value)?, Measure::new(value)?]))
        }
    }

    let body = whole_body()?;
    let window = NonZeroU64::new(10 * SECOND).expect("a window");
    let sliding = SlidingWindows::new(window, 60 * SECOND)?;
    let stated = body_certificate(&body, sliding)?;
    let (edges, _) = stated.edges().expect("windows between breath edges");
    let policy = certificate_with(&body, sliding, &SiteSensitive(edges))?;
    let (_, rates) = policy.edges().expect("edge rates");
    let element_rates: Vec<_> = rates
        .iter()
        .filter(|rate| matches!(rate.quantity().book(), Book::Element(_)))
        .collect();
    assert!(!element_rates.is_empty(), "whole body has element combinations");
    for rate in element_rates {
        assert_eq!(lead(rate.settled()), 20.0, "{:?}", rate.quantity());
        assert_eq!(
            lead(rate.settling().expect("settling rate")),
            20.0,
            "{:?}",
            rate.quantity()
        );
    }
    Ok(())
}
