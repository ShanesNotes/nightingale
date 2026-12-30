use ng_contract::catalog::{
    ARROWS, Arrow, Carries, Census, Disposition, EFFECT_READERS, HeldField, HeldRead, Projection,
    SPECIATION_READERS, SpeciationReader, WiredField, WiredRead,
};
use ng_contract::{Class, Sites, Tissue};

const ATRIAL: WiredField = WiredField {
    name: "atrial_wall_stress",
    unit: "Pressure",
    body_ticket: 17,
    projected: None,
};
const ACIDITY: WiredRead = WiredRead {
    quantity: "acidity",
    body_ticket: 11,
};
const HELD: HeldRead = HeldRead {
    quantity: "acidity",
    reason: "a synthetic reason",
};

const fn held(name: &'static str, holder: &'static str) -> HeldField {
    HeldField {
        name,
        unit: "Pressure",
        holder,
        reason: "a synthetic reason",
    }
}

const fn wired(body_ticket: u8) -> WiredField {
    WiredField {
        body_ticket,
        ..ATRIAL
    }
}

const fn wall_stress(carries: Carries) -> Arrow {
    Arrow {
        line: 79,
        from: "CV",
        to: "EN",
        sender_in_slice: true,
        receiver_in_slice: false,
        slice: Disposition::ExternalSink,
        carries,
    }
}

const fn fields_arrow(wired: &'static [WiredField], held: &'static [HeldField]) -> Arrow {
    wall_stress(Carries::Fields { wired, held })
}

const fn reader(
    reader: &'static str,
    wired: &'static [WiredRead],
    held: &'static [HeldRead],
) -> SpeciationReader {
    SpeciationReader {
        reader,
        sites: Sites::Speciated,
        label: "a synthetic reader",
        wired,
        held,
    }
}

#[test]
fn the_census_refuses_a_second_holder_of_one_field() {
    const V_CV: HeldField = held("ventricular_wall_stress", "CV");
    const V_EN: HeldField = held("ventricular_wall_stress", "EN");
    const A_CV: HeldField = held("atrial_wall_stress", "CV");
    assert!(fields_arrow(&[ATRIAL], &[V_CV]).one_holder_per_field());
    assert!(!fields_arrow(&[ATRIAL], &[A_CV]).one_holder_per_field());
    assert!(!fields_arrow(&[], &[V_CV, V_EN]).one_holder_per_field());
}

#[test]
fn the_census_refuses_a_holder_at_neither_end_of_the_arrow() {
    const AT_CV: Arrow = fields_arrow(&[], &[held("ventricular_wall_stress", "CV")]);
    const AT_EN: Arrow = fields_arrow(&[], &[held("ventricular_wall_stress", "EN")]);
    const AT_MT: Arrow = fields_arrow(&[], &[held("ventricular_wall_stress", "MT")]);
    assert!(AT_CV.held_at_its_ends() && AT_EN.held_at_its_ends());
    assert!(!AT_MT.held_at_its_ends());
}

#[test]
fn the_census_refuses_a_wired_field_no_body_ticket_wires() {
    const CASES: &[(&[WiredField], bool)] = &[
        (&[wired(6)], true),
        (&[wired(25)], true),
        (&[wired(5)], false),
        (&[wired(26)], false),
    ];
    for &(wired, ok) in CASES {
        assert_eq!(fields_arrow(wired, &[]).wired_by_body_tickets(), ok);
    }
}

#[test]
fn the_census_refuses_an_arrow_that_carries_nothing() {
    const REL: Arrow = wall_stress(Carries::Relation {
        reason: "a synthetic relation",
    });
    assert!(REL.accounted() && fields_arrow(&[ATRIAL], &[]).accounted());
    assert!(!fields_arrow(&[], &[]).accounted());
}

#[test]
fn the_census_refuses_an_empty_reason() {
    const OK: Arrow = fields_arrow(&[], &[held("ventricular_wall_stress", "CV")]);
    const BAD_HELD: Arrow = fields_arrow(
        &[],
        &[HeldField {
            reason: "",
            ..held("ventricular_wall_stress", "CV")
        }],
    );
    const BAD_REL: Arrow = wall_stress(Carries::Relation { reason: "" });
    const BAD_SLICE: Arrow = Arrow {
        slice: Disposition::OutsideSlice { reason: "" },
        ..OK
    };
    assert!(OK.every_reason_given());
    for bad in [BAD_HELD, BAD_REL, BAD_SLICE] {
        assert!(!bad.every_reason_given());
    }
}

#[test]
fn every_arrow_of_the_catalog_keeps_the_census_rules() {
    for a in &ARROWS {
        assert!(
            a.accounted() && a.held_at_its_ends() && a.wired_by_body_tickets(),
            "line {}",
            a.line
        );
        assert!(
            a.one_holder_per_field() && a.every_reason_given(),
            "line {}",
            a.line
        );
    }
}

#[test]
fn the_readers_table_refuses_a_reader_that_reads_nothing() {
    assert!(reader("NS", &[ACIDITY], &[]).accounted() && !reader("NS", &[], &[]).accounted());
}

#[test]
fn the_readers_table_refuses_blood_chemistry_as_a_reader() {
    assert!(reader("NS", &[ACIDITY], &[]).read_by_another_card());
    assert!(!reader("BC", &[ACIDITY], &[]).read_by_another_card());
}

#[test]
fn the_readers_table_refuses_one_quantity_twice_in_a_row() {
    assert!(reader("NS", &[ACIDITY], &[]).each_quantity_once());
    assert!(!reader("NS", &[ACIDITY], &[HELD]).each_quantity_once());
    assert!(!reader("NS", &[ACIDITY, ACIDITY], &[]).each_quantity_once());
}

#[test]
fn the_readers_table_refuses_a_wired_read_no_body_ticket_wires() {
    const EARLY: WiredRead = WiredRead {
        body_ticket: 5,
        ..ACIDITY
    };
    const LATE: WiredRead = WiredRead {
        body_ticket: 26,
        ..ACIDITY
    };
    assert!(reader("NS", &[ACIDITY], &[]).wired_by_body_tickets());
    assert!(!reader("NS", &[EARLY], &[]).wired_by_body_tickets());
    assert!(!reader("NS", &[LATE], &[]).wired_by_body_tickets());
}

#[test]
fn the_readers_table_refuses_an_empty_reason() {
    const UNREASONED: HeldRead = HeldRead { reason: "", ..HELD };
    assert!(reader("NS", &[], &[HELD]).every_reason_given());
    assert!(!reader("NS", &[], &[UNREASONED]).every_reason_given());
}

#[test]
fn the_readers_table_refuses_two_rows_for_one_reader_and_set() {
    let brain = SpeciationReader {
        sites: Sites::Tissue(Tissue::Brain),
        ..reader("NS", &[], &[HELD])
    };
    assert!(SpeciationReader::one_row_per_reader_and_set(&[
        reader("NS", &[ACIDITY], &[]),
        brain,
        reader("RN", &[], &[HELD]),
    ]));
    assert!(!SpeciationReader::one_row_per_reader_and_set(&[
        reader("NS", &[ACIDITY], &[]),
        reader("NS", &[], &[HELD]),
    ]));
}

#[test]
fn the_readers_table_takes_the_collapsible_beds_beside_every_other_set_and_refuses_them_twice() {
    let at = |sites| SpeciationReader {
        sites,
        ..reader("NS", &[], &[HELD])
    };
    let classes = [
        Class::CapillaryBed,
        Class::VesselSegment,
        Class::Junction,
        Class::EnclosedSpace,
        Class::TissueSite,
        Class::NerveSegment,
    ];
    let tissues = [
        Tissue::Lung,
        Tissue::Gut,
        Tissue::Muscle,
        Tissue::Glomerulus,
        Tissue::Tubule,
        Tissue::Brain,
        Tissue::Heart,
        Tissue::Liver,
        Tissue::Fat,
        Tissue::Skin,
        Tissue::Bone,
    ];
    let named = [
        Sites::Blood,
        Sites::Urinary,
        Sites::Alimentary,
        Sites::Airway,
        Sites::Veins,
        Sites::Speciated,
        Sites::Contracting,
    ];
    let others = named
        .into_iter()
        .chain(classes.map(Sites::Class))
        .chain(tissues.map(Sites::Tissue))
        .chain(tissues.map(Sites::Besides));
    let beds = at(Sites::CollapsibleBeds);
    for other in others {
        assert!(
            SpeciationReader::one_row_per_reader_and_set(&[beds, at(other)]),
            "{other:?}"
        );
        assert!(
            SpeciationReader::one_row_per_reader_and_set(&[at(other), beds]),
            "{other:?}"
        );
    }
    assert!(!SpeciationReader::one_row_per_reader_and_set(&[beds, beds]));
}

#[test]
fn catalog_counts_projections_and_reader_rows_hold() {
    let counts = |a: &Arrow| (a.carries.wired().len(), a.carries.held().len());
    let wired_n: usize = ARROWS.iter().map(|a| counts(a).0).sum();
    let held_n: usize = ARROWS.iter().map(|a| counts(a).1).sum();
    let mixed: Vec<u16> = ARROWS
        .iter()
        .filter(|a| counts(a).0 > 0 && counts(a).1 > 0)
        .map(|a| a.line)
        .collect();
    assert_eq!((ARROWS.len(), wired_n, held_n), (38, 19, 32));
    assert_eq!(mixed, [78, 79, 87, 89, 95, 114]);
    let (whole, slice) = (Census::WholeBody.count(), Census::Slice.count());
    assert_eq!(
        (
            (whole.live, whole.relation, whole.held),
            (slice.mapped(), slice.unmapped())
        ),
        ((14, 6, 18), (27, 11))
    );
    for line in [90, 91] {
        assert_eq!(
            Census::Slice.row(&ARROWS[line - 77]).disposition,
            Disposition::ExternalInput
        );
        assert!(ARROWS[line - 77].carries.held().is_empty());
    }
    let wired_of = |line: usize| -> Vec<(&str, u8, Option<Projection>)> {
        ARROWS[line - 77]
            .carries
            .wired()
            .iter()
            .map(|f| (f.name, f.body_ticket, f.projected))
            .collect()
    };
    assert_eq!(
        wired_of(90),
        [
            ("oxygen_debt_per_bed", 9, None),
            ("temperature", 12, Some(Projection::CarriageEnds))
        ]
    );
    assert_eq!(
        wired_of(91),
        [
            ("core_temperature", 12, None),
            ("skin_temperature", 12, Some(Projection::SkinThermoreceptor))
        ]
    );
    assert_eq!(wired_of(78), [("myocardial_work", 9, None)]);
    let held_78: Vec<_> = ARROWS[78 - 77]
        .carries
        .held()
        .iter()
        .map(|f| (f.name, f.holder, f.reason))
        .collect();
    let reason = "MT's oxygen supply arrives by plasma transport. CV reads its own inflow for carriage.";
    assert_eq!(held_78, [("flow_per_bed", "CV", reason)]);
    assert_eq!(
        ARROWS
            .iter()
            .flat_map(|a| a.carries.wired())
            .filter(|f| f.projected.is_some())
            .count(),
        2
    );

    assert_eq!(EFFECT_READERS.len(), 1);
    let eff = EFFECT_READERS[0];
    assert_eq!(
        (eff.reader, eff.sites, eff.quantity, eff.body_ticket),
        ("MT", Sites::Tissue(Tissue::Skin), "effect acetylcholine", 12)
    );
    for a in ARROWS {
        if let Carries::Fields { wired, held } = a.carries {
            for n in wired.iter().map(|f| f.name).chain(held.iter().map(|f| f.name)) {
                assert_ne!(n, eff.quantity);
            }
        }
    }
    assert!(SpeciationReader::one_row_per_reader_and_set(&SPECIATION_READERS));
    for r in &SPECIATION_READERS {
        assert!(
            r.accounted() && r.read_by_another_card() && r.each_quantity_once(),
            "{}",
            r.label
        );
        assert!(r.wired_by_body_tickets() && r.every_reason_given(), "{}", r.label);
    }
}
