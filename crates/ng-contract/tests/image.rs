use core::num::NonZeroU64;
use ng_contract::*;

const SECOND: u64 = 1_000_000_000;
const FORMAT: usize = 27;
const TIME: usize = FORMAT;
const AMOUNTS: usize = TIME + 8;
const FIRST_AMOUNT: usize = AMOUNTS + 8;
const MEMORY: usize = FIRST_AMOUNT + 32;
const ALGEBRAIC: usize = MEMORY + 8;
const MODES: usize = ALGEBRAIC + 8;
const ORDINALS: usize = MODES + 8;
const FIRED: usize = ORDINALS + 8;
const SCHEMA: usize = FIRED + 8;
const COUNTERS: usize = SCHEMA + 32 + 8;
const DENSE: usize = COUNTERS + 8;
const TIMELINE: usize = DENSE + 8 + 8 + 8;
const FIRST_DELIVERY: usize = TIMELINE + 8;
const DELIVERY: usize = 32 + 8 + 8 + 8 + 6 + 8 + 8;
const CURSOR: usize = FIRST_DELIVERY + 2 * DELIVERY;
const ACTIVE: usize = CURSOR + 8;
const FENCE: usize = ACTIVE + 8 + 8;
const MODEL: usize = FENCE + 8;
const VALUES: usize = MODEL + 32 + 32;

fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).unwrap()
}
fn at(s: u64) -> SimTime {
    SimTime::from_ns(s * SECOND)
}
fn origin() -> Result<Position, AdmissionError> {
    Ok(Position::new(measure(0.0), measure(0.0), measure(0.0)))
}
fn put(bytes: &mut [u8], at: usize, v: u64) {
    bytes[at..at + 8].copy_from_slice(&v.to_be_bytes());
}

fn body() -> Result<(CompiledBody, [SiteId; 2]), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let (root, a, b) = (
        map.site::<TissueSite>("body", origin()?),
        map.site::<VesselSegment>("a", origin()?),
        map.site::<VesselSegment>("b", origin()?),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    let mut sc = Schema::new(map.finish()?)?;
    sc.boundary::<Water>("inflow", BoundaryDirection::IntoBody, a.id(), Space::Lumen)?;
    sc.boundary::<Water>("unread", BoundaryDirection::IntoBody, b.id(), Space::Lumen)?;
    sc.partial_volume(measure(1.0))?;
    let body = assemble(sc, |mut b| {
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let e = cv.edge_parameter::<_, Elastance>(ParameterKey::new("cv.e"), Admissible::positive());
        let g =
            cv.edge_parameter::<_, Conductance<Water>>(ParameterKey::new("cv.g"), Admissible::nonnegative());
        let flow = cv.edge_kernel(|mut k| {
            let (up, dn) = (k.at_edge(&route.from_amount()), k.at_edge(&route.to_amount()));
            let (up, dn, el, cond) = (
                k.volume(up),
                k.volume(dn),
                k.edge_parameter(&e),
                k.edge_parameter(&g),
            );
            let diff = k.subtract(up, dn);
            let pr = k.multiply(el, diff);
            let hd = k.as_dimension::<_, Pressure>(pr);
            let f = k.conductance_flow(cond, hd);
            k.finish(f, cv.every_mode(), wave)
        });
        cv.transfer_along(&route, flow);
        b.add(cv.finish());

        let (mut bd, ports) = b.boundary()?.parts();
        let BoundaryRoute { route: pair, drive } = ports.route::<Water>("inflow")?;
        let rate = bd.kernel(|mut k| {
            let v = k.read(&drive);
            k.finish(v, bd.every_mode(), wave)
        });
        bd.transfer(Transfer::new(&pair, rate));
        let BoundaryRoute { route: unread, .. } = ports.route::<Water>("unread")?;
        let z_k = bd.kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, bd.every_mode(), wave)
        });
        bd.transfer(Transfer::new(&unread, z_k));
        b.add(bd.finish());
        b.compile()
    })?;
    Ok((body, [a.id(), b.id()]))
}

fn water(id: &[u8], from: SimTime, to: SimTime) -> BoundaryEvent {
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(id)),
        from,
        BoundaryInput::Water(WaterDelivery {
            boundary: "inflow",
            amount: measure(4.0),
            ends: to,
        }),
    )
}

fn image_with(body: &CompiledBody, sites: [SiteId; 2], more: Vec<BoundaryEvent>) -> ImageParts {
    let mut pkt = ParameterPacket::new();
    let edges = Binding::Network(Network::Vascular);
    pkt.synthetic(ParameterKey::new("cv.e"), edges, measure::<Elastance>(1.0), "s")
        .unwrap();
    pkt.synthetic(
        ParameterKey::new("cv.g"),
        edges,
        measure::<Conductance<Water>>(0.5),
        "s",
    )
    .unwrap();
    for site in sites {
        let row = RowKind::Amount {
            site,
            space: Space::Lumen,
            species: Species::Water,
        };
        pkt.start(row, measure::<Water>(3.0), "s").unwrap();
    }
    let mut evs = vec![water(b"running", at(0), at(2)), water(b"waiting", at(5), at(9))];
    evs.extend(more);
    let sys = body
        .initialization(
            body.bind(pkt).unwrap(),
            BoundaryPort::new(evs).unwrap(),
            InitializationRequest::at(at(0)),
        )
        .unwrap();
    let dg = Digest::of_canonical(b"an image test");
    let ws = sys.workspace();
    let mut parts = sys
        .admit(ws, MethodHistory::new(dg, at(0), Vec::new()))
        .unwrap()
        .into_parts();
    let view = AcceptedStateView::new(parts.time, &parts.state, &parts.continuation, &parts.dense);
    let res = DeclaredResolution::new(
        dg,
        NonZeroU64::MIN,
        4,
        ArithmeticProfile::contract_v1(),
        StageScheme::forward_euler(),
        ErrorScales::uniform(measure(1.0), measure(0.0)).unwrap(),
    );
    let id = RunIdentity::new(
        body.model_hash(),
        parts.parameters().packet_hash(),
        Seed::new([1, 2, 3, 4]),
        res,
    );
    let prob = CoupledProblem::new(body, parts.parameters(), &id, view, dg);
    let mut issued = None;
    let _ = parts
        .pending
        .attempt(&prob, Attempt::First { span_ns: SECOND }, |t| {
            issued = Some(t.clone());
            Err::<(VerifiedStep, ()), _>(t.mismatch().into())
        });
    let app = parts.pending.after(&issued.unwrap());
    parts.pending.advance(app);
    parts.time = at(1);
    parts
}

fn image(body: &CompiledBody, sites: [SiteId; 2]) -> ImageParts {
    image_with(body, sites, Vec::new())
}

fn lasting_image(body: &CompiledBody, sites: [SiteId; 2]) -> ImageParts {
    let room = Room {
        air: measure(309.0),
        radiant: measure(310.0),
        humidity: measure(0.25),
        air_speed: measure(7.0),
        pressure: measure(735.0),
        oxygen: measure(0.35),
        carbon_dioxide: measure(0.08),
        clothing: measure(0.3),
    };
    let ls = |id: &[u8], f, p| BoundaryEvent::new(InputId::new(Digest::of_canonical(id)), f, p);
    image_with(
        body,
        sites,
        vec![
            ls(
                b"clock",
                at(0),
                BoundaryInput::Clock(Clock {
                    since_midnight_ns: 7 * 3600 * SECOND,
                }),
            ),
            ls(b"sleep", at(5), BoundaryInput::Sleep(Sleep::Nrem)),
            ls(b"room", at(5), BoundaryInput::Room(room)),
            ls(b"void", at(6), BoundaryInput::Void(Gate::Open)),
        ],
    )
}

fn with_segment(bytes: &mut Vec<u8>, from: u64, to: u64) {
    put(bytes, DENSE, 1);
    let mut seg = from.to_be_bytes().to_vec();
    seg.extend_from_slice(&to.to_be_bytes());
    for _ in 0..2 {
        seg.extend_from_slice(&2_u64.to_be_bytes());
        seg.extend_from_slice(&[0; 32]);
    }
    bytes.splice(DENSE + 8..DENSE + 24, seg);
}

fn named(bytes: &[u8], name: &str) -> (usize, usize) {
    let mut text = (name.len() as u64).to_be_bytes().to_vec();
    text.extend_from_slice(name.as_bytes());
    let found: Vec<usize> = (0..bytes.len() - text.len())
        .filter(|&i| bytes[i..i + text.len()] == text[..])
        .collect();
    assert_eq!(found.len(), 1);
    (found[0] - 8, found[0] + text.len() + 16)
}

#[test]
fn image_roundtrip_prefix_timeline_segment_byte_reader_and_lasting_tags() {
    let (body, sites) = body().unwrap();
    let parts = image(&body, sites);
    let bytes = parts.canonical();
    assert_eq!(u64::from_be_bytes(*bytes[TIME..].first_chunk().unwrap()), SECOND);
    assert_eq!(bytes[VALUES..VALUES + 8], 2_u64.to_be_bytes());
    let read = ImageParts::parse(&body, &bytes).unwrap();
    assert_eq!(read.canonical(), bytes);
    assert_eq!(read.pending.applied().digest(), parts.pending.applied().digest());
    assert_eq!(read.pending.waiting_digest(), parts.pending.waiting_digest());
    assert_eq!(read.state.digest(), parts.state.digest());
    assert_eq!(read.parameters().packet_hash(), parts.parameters().packet_hash());

    for len in 0..bytes.len() {
        assert!(ImageParts::parse(&body, &bytes[..len]).is_err());
    }
    let mut long = bytes.clone();
    long.push(0);
    assert!(ImageParts::parse(&body, &long).is_err());

    let (first, second) = (FIRST_DELIVERY, FIRST_DELIVERY + DELIVERY);
    let mut swapped = bytes.clone();
    let (hd, tl) = swapped.split_at_mut(second);
    hd[first..second].swap_with_slice(&mut tl[..DELIVERY]);
    put(&mut swapped, TIME, 6 * SECOND);
    put(&mut swapped, CURSOR, 2);
    assert_eq!(ImageParts::parse(&body, &swapped).err(), Some(Malformed));
    let mut twice = bytes.clone();
    twice.copy_within(first..first + 32, second);
    assert_eq!(ImageParts::parse(&body, &twice).err(), Some(Malformed));

    let mut seg_b = bytes;
    with_segment(&mut seg_b, 0, SECOND);
    assert_eq!(ImageParts::parse(&body, &seg_b).unwrap().canonical(), seg_b);

    let mut rd = ByteReader::new(&[0, 0, 0, 0, 0, 0, 0, 1, 9]);
    assert_eq!(
        (rd.number(), rd.number(), rd.take(2)),
        (Ok(1), Err(Malformed), Err(Malformed))
    );
    assert_eq!((rd.take(1), rd.finish()), (Ok(&[9][..]), Ok(())));
    assert_eq!(ByteReader::new(&[1]).finish(), Err(Malformed));
    assert_eq!(ByteReader::new(&[0xFF; 8]).count(16), Err(Malformed));
    assert_eq!(
        ByteReader::new(&[0, 0, 0, 0, 0, 0, 0, 2, 0]).count(1),
        Err(Malformed)
    );
    assert_eq!(ByteReader::new(&[0, 0, 0, 0, 0, 0, 0, 1, 0]).count(1), Ok(1));
    assert_eq!(ByteReader::new(&[0; 31]).digest(), Err(Malformed));
    assert_eq!(
        ByteReader::new(&[7; 32]).digest().map(|d| *d.as_bytes()),
        Ok([7; 32])
    );

    let lp = lasting_image(&body, sites);
    let lb = lp.canonical();
    let lr = ImageParts::parse(&body, &lb).unwrap();
    assert_eq!(lr.canonical(), lb);
    assert_eq!(lr.pending.applied().digest(), lp.pending.applied().digest());
    assert_eq!(lr.pending.waiting_digest(), lp.pending.waiting_digest());
    for (n, tag) in [("clock", 13), ("sleep", 14), ("room", 15), ("void", 16)] {
        let (at, _) = named(&lb, n);
        assert_eq!(lb[at..at + 8], u64::to_be_bytes(tag));
    }
    let (_, clk) = named(&lb, "clock");
    assert_eq!(lb[clk..clk + 8], u64::to_be_bytes(7 * 3600 * SECOND));
}

#[test]
fn each_field_a_run_never_writes_is_malformed() {
    let (body, sites) = body().unwrap();
    let bytes = image(&body, sites).canonical();
    let breaks: [fn(&mut Vec<u8>); 29] = [
        |b| b[8] ^= 1,
        |b| put(b, TIMELINE, u64::MAX),
        |b| put(b, COUNTERS, 1 << 40),
        |b| put(b, AMOUNTS, 1),
        |b| put(b, MEMORY, 1),
        |b| {
            put(b, FIRST_AMOUNT, 1.0_f64.to_bits());
            put(b, FIRST_AMOUNT + 8, (-2.0_f64).to_bits());
        },
        |b| put(b, FIRST_AMOUNT, (-1.0_f64).to_bits()),
        |b| {
            put(b, DENSE, 2);
            b.drain(DENSE + 8..DENSE + 24);
        },
        |b| {
            put(b, DENSE, 1);
            b.splice(DENSE + 8..DENSE + 8, [0; 16]);
        },
        |b| with_segment(b, 0, 3 * SECOND),
        |b| {
            put(b, DENSE, 1);
            let mut iv = 0_u64.to_be_bytes().to_vec();
            iv.extend_from_slice(&SECOND.to_be_bytes());
            b.splice(DENSE + 8..DENSE + 8, iv);
        },
        |b| put(b, FIRST_DELIVERY + 40, 1),
        |b| b[FIRST_DELIVERY + 56] = b'x',
        |b| b[FIRST_DELIVERY + 56..FIRST_DELIVERY + 62].copy_from_slice(b"unread"),
        |b| b[FIRST_DELIVERY + 56] = 0xFF,
        |b| {
            put(b, FIRST_DELIVERY + 70, 0);
            put(b, FIRST_DELIVERY + 32, SECOND);
        },
        |b| put(b, TIME, 0),
        |b| put(b, CURSOR, 3),
        |b| {
            put(b, CURSOR, 0);
            put(b, ACTIVE, 0);
            b.drain(ACTIVE + 8..ACTIVE + 16);
        },
        |b| put(b, ACTIVE + 8, 1),
        |b| put(b, TIME, 3 * SECOND),
        |b| {
            put(b, ACTIVE, 2);
            b.splice(ACTIVE + 8..ACTIVE + 8, 0_u64.to_be_bytes());
        },
        |b| put(b, MODES, 1),
        |b| put(b, ORDINALS, 1),
        |b| put(b, FIRED, 2),
        |b| b[MODEL] ^= 1,
        |b| put(b, VALUES, 3),
        |b| put(b, VALUES + 16, (-1.0_f64).to_bits()),
        |b| put(b, VALUES + 32, (-1.0_f64).to_bits()),
    ];
    for dmg in breaks {
        let mut br = bytes.clone();
        dmg(&mut br);
        assert_eq!(ImageParts::parse(&body, &br).err(), Some(Malformed));
    }
}

#[test]
fn the_applied_digest_covers_the_fence_and_an_input_no_list_still_holds() {
    let (body, sites) = body().unwrap();
    let bytes = image(&body, sites).canonical();
    let app = |b: &[u8]| ImageParts::parse(&body, b).unwrap().pending.applied().digest();
    let mut fenced = bytes.clone();
    put(&mut fenced, FENCE, 2 * SECOND);
    assert_ne!(app(&fenced), app(&bytes));
    let ended = |amt: f64| {
        let mut e = bytes.clone();
        put(&mut e, FIRST_DELIVERY + 62, amt.to_bits());
        put(&mut e, ACTIVE, 0);
        e.drain(ACTIVE + 8..ACTIVE + 16);
        e
    };
    assert_ne!(app(&ended(4.0)), app(&ended(5.0)));
}

#[test]
fn a_lasting_value_no_payload_can_carry_is_malformed() {
    let (body, sites) = body().unwrap();
    let bytes = lasting_image(&body, sites).canonical();
    let val = |n: &str, off: usize, v: u64| {
        let mut br = bytes.clone();
        put(&mut br, named(&bytes, n).1 + off, v);
        br
    };
    let tagged = |n: &str, tag: u64| {
        let mut br = bytes.clone();
        put(&mut br, named(&bytes, n).0, tag);
        br
    };
    for br in [
        val("clock", 0, 24 * 3600 * SECOND),
        val("sleep", 0, 0.5_f64.to_bits()),
        val("sleep", 0, 2.0_f64.to_bits()),
        val("void", 0, 0.5_f64.to_bits()),
        val("void", 0, (-1.0_f64).to_bits()),
        val("room", 0, 0.0_f64.to_bits()),
        val("room", 16, 1.5_f64.to_bits()),
        val("room", 40, 1.5_f64.to_bits()),
        tagged("void", 17),
        tagged("void", 5),
    ] {
        assert_eq!(ImageParts::parse(&body, &br).err(), Some(Malformed));
    }
    assert!(ImageParts::parse(&body, &val("void", 0, 0.0_f64.to_bits())).is_ok());
}
