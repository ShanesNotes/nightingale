use core::num::NonZeroU64;
use ng_contract::*;

const SECOND: u64 = 1_000_000_000;

fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).unwrap()
}
fn origin() -> Position {
    Position::new(measure(0.0), measure(0.0), measure(0.0))
}
fn at(s: u64) -> SimTime {
    SimTime::from_ns(s * SECOND)
}
fn id(name: &[u8]) -> InputId {
    InputId::new(Digest::of_canonical(name))
}
fn breakfast(ends: SimTime) -> Meal {
    Meal::new(ends)
        .with(measure::<Water>(10.0))
        .with(measure::<Sodium>(20.0))
        .with(measure::<Glucose>(30.0))
        .with(measure::<Iron>(40.0))
}
fn meal(name: &[u8], from: SimTime, m: Meal) -> BoundaryEvent {
    BoundaryEvent::new(id(name), from, BoundaryInput::Meal(m))
}
fn drink(name: &[u8], from: SimTime) -> BoundaryEvent {
    BoundaryEvent::new(
        id(name),
        from,
        BoundaryInput::Water(Delivered {
            boundary: "gut water",
            amount: measure(1.0),
            ends: at(10),
        }),
    )
}

struct Declare<'a>(&'a mut Schema, SiteId, &'static str);
impl Visit for Declare<'_> {
    type Output = Result<(), AdmissionError>;
    fn visit<Q: Substance>(self) -> Self::Output {
        if Q::SPECIES != Species::Water {
            self.0.pool::<Q>(self.1, Space::Lumen)?;
        }
        self.0
            .boundary::<Q>(self.2, BoundaryDirection::IntoBody, self.1, Space::Lumen)
    }
}

struct Deliver<'l, 'b>(
    &'l mut FragmentBuilder<'b, Boundary>,
    &'l BoundaryPorts<'b>,
    &'static str,
);
impl Visit for Deliver<'_, '_> {
    type Output = Result<(), AdmissionError>;
    fn visit<Q: Substance>(self) -> Self::Output {
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let BoundaryRoute { route, drive } = self.1.route::<Q>(self.2)?;
        let laws = &*self.0;
        let rate = laws.kernel(|mut k| {
            let v = k.read(&drive);
            k.finish(v, laws.every_mode(), wave)
        });
        self.0.transfer(Transfer::new(&route, rate));
        Ok(())
    }
}

struct Start<'a>(&'a mut ParameterPacket<SyntheticFixture>, SiteId);
impl Visit for Start<'_> {
    type Output = Result<(), AdmissionError>;
    fn visit<Q: Substance>(self) -> Self::Output {
        let row = RowKind::Amount {
            site: self.1,
            space: Space::Lumen,
            species: Q::SPECIES,
        };
        self.0.start(row, measure::<Q>(1.0), "synthetic")
    }
}

fn gut(species: &[Species]) -> Result<(CompiledBody, SiteId), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let (root, g) = (
        map.site::<TissueSite>("body", origin()),
        map.site::<VesselSegment>("gut", origin()),
    );
    map.contain(root.id(), g.id());
    let (mut sc, site) = (Schema::new(map.finish()?)?, g.id());
    let named = |sp: Species| Meal::BOUNDARIES[Meal::SPECIES.iter().position(|&k| k == sp).unwrap()];
    for &sp in species {
        sp.visit(Declare(&mut sc, site, named(sp)))?;
    }
    let body = assemble(sc, |mut b| {
        let (mut laws, ports) = b.boundary()?.parts();
        for &sp in species {
            sp.visit(Deliver(&mut laws, &ports, named(sp)))?;
        }
        b.add(laws.finish());
        b.compile()
    })?;
    Ok((body, site))
}

fn packet(site: SiteId, species: &[Species]) -> ParameterPacket<SyntheticFixture> {
    let mut pkt = ParameterPacket::new();
    for &sp in species {
        sp.visit(Start(&mut pkt, site)).unwrap();
    }
    pkt
}

struct Bench {
    body: CompiledBody,
    site: SiteId,
    parts: ImageParts,
    identity: RunIdentity,
}
impl Bench {
    fn admitted(species: &[Species], events: Vec<BoundaryEvent>) -> Result<Self, InitializationFailure> {
        let (body, site) = gut(species)?;
        let sys = body.initialization(
            body.bind(packet(site, species))?,
            BoundaryPort::new(events)?,
            InitializationRequest::at(at(0)),
        )?;
        let ws = sys.workspace();
        let rev = sys.admit(
            ws,
            MethodHistory::new(Digest::of_canonical(b"meal test"), at(0), Vec::new()),
        )?;
        let res = DeclaredResolution::new(
            Digest::of_canonical(b"meal test"),
            NonZeroU64::MIN,
            4,
            ArithmeticProfile::contract_v1(),
            StageScheme::backward_euler_doubled(),
            ErrorScales::uniform(measure(1.0), measure(0.0)).unwrap(),
        );
        let identity = RunIdentity::new(body.model_hash(), rev.packet_hash(), Seed::new([1, 2, 3, 4]), res);
        Ok(Self {
            parts: rev.into_parts(),
            body,
            site,
            identity,
        })
    }
    fn rates(&self) -> Vec<(Species, f64)> {
        let p = &self.parts;
        let acc = AcceptedStateView::new(p.time, &p.state, &p.continuation, &p.dense);
        let prob = CoupledProblem::new(
            &self.body,
            p.parameters(),
            &self.identity,
            acc,
            Digest::of_canonical(b"base"),
        );
        let mut issued = None;
        let _ = p.pending.attempt(&prob, Attempt::First { span_ns: SECOND }, |t| {
            issued = Some(t.clone());
            Err::<(VerifiedStep, ()), _>(t.mismatch().into())
        });
        let mut ws = prob.workspace();
        ws.derivative_mut().fill(0.0);
        let stg = prob.evaluate(&ws.point(issued.unwrap().at(0).unwrap())).unwrap();
        self.body
            .rows()
            .iter()
            .zip(stg.residuals().iter().map(|r| 0.0 - r))
            .filter_map(|(r, rate)| match r.kind() {
                RowKind::Amount { site, species, .. } if site == self.site => Some((species, rate)),
                _ => None,
            })
            .collect()
    }
}

fn tag_of(bytes: &[u8], name: &str) -> u64 {
    let mut text = (name.len() as u64).to_be_bytes().to_vec();
    text.extend_from_slice(name.as_bytes());
    let found: Vec<usize> = (0..bytes.len() - text.len())
        .filter(|&i| bytes[i..i + text.len()] == text[..])
        .collect();
    assert_eq!(found.len(), 1);
    u64::from_be_bytes(*bytes[found[0] - 8..].first_chunk().unwrap())
}

#[test]
fn meal_species_order_rates_conflicts_and_missing_boundaries() -> Result<(), InitializationFailure> {
    assert_eq!(
        Meal::SPECIES,
        [
            Species::Water,
            Species::Sodium,
            Species::Potassium,
            Species::Chloride,
            Species::Glucose,
            Species::Triglyceride,
            Species::AminoAcids,
            Species::DietBase,
            Species::Calcium,
            Species::Phosphate,
            Species::Magnesium,
            Species::Iron,
        ]
    );
    assert_eq!(
        Meal::BOUNDARIES,
        [
            "gut water",
            "gut sodium",
            "gut potassium",
            "gut chloride",
            "gut glucose",
            "gut triglyceride",
            "gut amino acids",
            "gut diet base",
            "gut calcium",
            "gut phosphate",
            "gut magnesium",
            "gut iron",
        ]
    );

    let b1 = Bench::admitted(&Meal::SPECIES, vec![meal(b"breakfast", at(0), breakfast(at(10)))])?;
    let rates = b1.rates();
    let fed = [
        (Species::Water, 1.0),
        (Species::Sodium, 2.0),
        (Species::Glucose, 3.0),
        (Species::Iron, 4.0),
    ];
    assert_eq!(rates.len(), Meal::SPECIES.len());
    for (sp, r) in rates {
        assert_eq!(r, fed.iter().find(|f| f.0 == sp).map_or(0.0, |f| f.1));
    }

    let less = Meal::new(at(10))
        .with(measure::<Water>(10.0))
        .with(measure::<Sodium>(20.0))
        .with(measure::<Glucose>(30.0));
    let conflict_b = Some(AdmissionError::InputConflict { id: id(b"breakfast") });
    for oth in [
        less,
        breakfast(at(10)).with(measure::<Calcium>(1.0)),
        breakfast(at(11)),
    ] {
        assert_eq!(
            BoundaryPort::new(vec![
                meal(b"breakfast", at(0), breakfast(at(10))),
                meal(b"breakfast", at(0), oth)
            ])
            .err(),
            conflict_b
        );
    }

    assert_eq!(
        Bench::admitted(
            &Meal::SPECIES[..11],
            vec![meal(b"breakfast", at(0), breakfast(at(10)))]
        )
        .err(),
        Some(AdmissionError::UnknownBoundary { name: "gut iron" }.into())
    );

    let conflict_x = Some(AdmissionError::InputConflict { id: id(b"x") });
    let w_only = || meal(b"x", at(0), Meal::new(at(10)).with::<Water>(measure(1.0)));
    let slp = || BoundaryEvent::new(id(b"x"), at(0), BoundaryInput::Sleep(Sleep::Nrem));
    assert_eq!(BoundaryPort::new(vec![w_only(), slp()]).err(), conflict_x);
    assert_eq!(BoundaryPort::new(vec![slp(), w_only()]).err(), conflict_x);

    for (wt, lt) in [
        (meal(b"x", at(5), breakfast(at(10))), drink(b"x", at(5))),
        (drink(b"x", at(5)), meal(b"x", at(5), breakfast(at(10)))),
    ] {
        let mut bx = Bench::admitted(&Meal::SPECIES, vec![wt])?;
        let (hd, b4) = (bx.parts.time, bx.parts.pending.waiting_digest());
        assert_eq!(
            bx.parts.pending.admit(&bx.body, hd, lt),
            Err(AdmissionError::InputConflict { id: id(b"x") })
        );
        assert_eq!(bx.parts.pending.waiting_digest(), b4);
    }
    Ok(())
}

#[test]
fn a_meal_sent_twice_lands_once_and_two_meals_at_one_instant_both_land() -> Result<(), InitializationFailure>
{
    let m0 = || meal(b"breakfast", at(0), breakfast(at(10)));
    assert_eq!(
        BoundaryPort::new(vec![m0(), m0()])?.digest(),
        BoundaryPort::new(vec![m0()])?.digest()
    );
    let bx = Bench::admitted(
        &Meal::SPECIES,
        vec![m0(), meal(b"second helping", at(0), breakfast(at(10)))],
    )?;
    assert_eq!(
        bx.rates().into_iter().find(|r| r.0 == Species::Water),
        Some((Species::Water, 2.0))
    );
    Ok(())
}

#[test]
fn a_meal_any_part_of_which_would_be_refused_is_refused_whole() {
    let bid = id(b"breakfast");
    for (refused, err) in [
        (
            breakfast(at(10)).with(measure::<Calcium>(-1.0)),
            AdmissionError::NegativeDelivery { id: bid },
        ),
        (Meal::new(at(10)), AdmissionError::EmptyDelivery { id: bid }),
        (breakfast(at(0)), AdmissionError::EmptyDelivery { id: bid }),
        (
            breakfast(SimTime::from_ns(1)).with(measure::<Calcium>(f64::MAX)),
            AdmissionError::UnboundedDelivery { id: bid },
        ),
    ] {
        assert_eq!(
            BoundaryPort::new(vec![meal(b"breakfast", at(0), refused)]).err(),
            Some(err)
        );
    }
}

#[test]
fn a_late_meal_lands_whole_or_not_at_all_and_once() -> Result<(), InitializationFailure> {
    let mut bx = Bench::admitted(&Meal::SPECIES[..11], Vec::new())?;
    let (hd, b4) = (bx.parts.time, bx.parts.pending.waiting_digest());
    let late = |n: &[u8], m: Meal| BoundaryEvent::new(id(n), at(5), BoundaryInput::Meal(m));
    assert_eq!(
        bx.parts
            .pending
            .admit(&bx.body, hd, late(b"breakfast", breakfast(at(10)))),
        Err(AdmissionError::UnknownBoundary { name: "gut iron" })
    );
    assert_eq!(bx.parts.pending.waiting_digest(), b4);
    let lunch = || {
        Meal::new(at(10))
            .with(measure::<Water>(10.0))
            .with(measure::<Glucose>(5.0))
    };
    let first = bx.parts.pending.admit(&bx.body, hd, late(b"lunch", lunch()));
    let waiting = bx.parts.pending.waiting_digest();
    assert!(first.is_ok() && waiting != b4);
    assert_eq!(
        bx.parts.pending.admit(&bx.body, hd, late(b"lunch", lunch())),
        first
    );
    assert_eq!(bx.parts.pending.waiting_digest(), waiting);
    assert_eq!(
        bx.parts
            .pending
            .admit(&bx.body, hd, late(b"lunch", lunch().with(measure::<Iron>(0.0)))),
        first
    );
    assert_eq!(
        bx.parts
            .pending
            .admit(&bx.body, hd, late(b"lunch", lunch().with(measure::<Sodium>(1.0)))),
        Err(AdmissionError::InputConflict { id: id(b"lunch") })
    );
    let fence = bx.parts.pending.earliest_stamp(hd);
    assert_eq!(
        bx.parts.pending.admit(
            &bx.body,
            hd,
            BoundaryEvent::new(id(b"snack"), hd, BoundaryInput::Meal(lunch()))
        ),
        Err(AdmissionError::EventBeforeFence {
            id: id(b"snack"),
            fence
        })
    );
    Ok(())
}

#[test]
fn every_meal_species_reads_back_under_its_own_tag() -> Result<(), InitializationFailure> {
    let full = Meal::new(at(10))
        .with(measure::<Water>(1.0))
        .with(measure::<Sodium>(1.0))
        .with(measure::<Potassium>(1.0))
        .with(measure::<Chloride>(1.0))
        .with(measure::<Glucose>(1.0))
        .with(measure::<Triglyceride>(1.0))
        .with(measure::<AminoAcids>(1.0))
        .with(measure::<DietBase>(1.0))
        .with(measure::<Calcium>(1.0))
        .with(measure::<Phosphate>(1.0))
        .with(measure::<Magnesium>(1.0))
        .with(measure::<Iron>(1.0));
    let bx = Bench::admitted(&Meal::SPECIES, vec![meal(b"feast", at(0), full)])?;
    let bytes = bx.parts.canonical();
    let read = ImageParts::parse(&bx.body, &bytes).unwrap();
    assert_eq!(read.canonical(), bytes);
    assert_eq!(read.pending.waiting_digest(), bx.parts.pending.waiting_digest());
    let tags: Vec<u64> = Meal::BOUNDARIES.iter().map(|n| tag_of(&bytes, n)).collect();
    assert_eq!(tags, [0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12]);
    Ok(())
}

#[test]
fn a_day_delivery_across_the_anchor_moment_is_refused_and_one_that_ended_is_dropped()
-> Result<(), AdmissionError> {
    let sp = [Species::Water];
    let (body, site) = gut(&sp)?;
    let adm = |ev: BoundaryEvent| -> Result<(), AdmissionError> {
        let mut pkt = packet(site, &sp);
        pkt.day(Day::new(vec![ev])?)?;
        body.initialization(
            body.bind(pkt)?,
            BoundaryPort::new(Vec::new())?,
            InitializationRequest::at(at(60)),
        )?;
        Ok(())
    };
    let dr = |ends| {
        BoundaryEvent::new(
            id(b"drink"),
            at(0),
            BoundaryInput::Water(Delivered {
                boundary: "gut water",
                amount: measure(1.0),
                ends: at(ends),
            }),
        )
    };
    assert_eq!(adm(dr(60)), Ok(()));
    assert_eq!(
        adm(dr(61)),
        Err(AdmissionError::DeliveryAcrossAdmission { id: id(b"drink") })
    );
    let ml = BoundaryEvent::new(
        id(b"lunch"),
        at(30),
        BoundaryInput::Meal(Meal::new(at(90)).with(measure::<Water>(5.0))),
    );
    assert_eq!(
        adm(ml),
        Err(AdmissionError::DeliveryAcrossAdmission { id: id(b"lunch") })
    );
    Ok(())
}

#[test]
fn one_id_names_one_event_so_a_meal_and_a_drink_under_it_conflict_in_either_order() {
    let conflict = Some(AdmissionError::InputConflict { id: id(b"x") });
    let mf = || vec![meal(b"x", at(0), breakfast(at(10))), drink(b"x", at(0))];
    let df = || vec![drink(b"x", at(0)), meal(b"x", at(0), breakfast(at(10)))];
    assert_eq!(
        (BoundaryPort::new(mf()).err(), BoundaryPort::new(df()).err()),
        (conflict, conflict)
    );
    assert_eq!((Day::new(mf()).err(), Day::new(df()).err()), (conflict, conflict));
}
