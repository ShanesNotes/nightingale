use ng_contract::*;

const WAVE_NS: u64 = 10_000_000;

fn sinusoids<'b>(
    laws: &mut FragmentBuilder<'b, Hepatic>,
    ports: &HepaticPorts<'b>,
) -> Result<(), AdmissionError> {
    let route = ports.sinusoids(laws);
    let pressure = ports.blood_pressure();
    let resistance = laws.edge_parameter::<_, Resistance>(
        ParameterKey::new("hp.sinusoid-resistance"),
        Admissible::positive(),
    );
    let class = RateClass::new(RateBand::Wave, WAVE_NS)?;
    let flow = laws.edge_kernel(|mut k| {
        let (up, down) = (k.upstream(&pressure), k.downstream(&pressure));
        let across = k.subtract(up, down);
        let over = k.edge_parameter(&resistance);
        let quotient = k.divide(across, over);
        let flow = k.as_dimension(quotient);
        k.finish(flow, laws.every_mode(), class)
    });
    laws.transfer_along(&route, flow);
    Ok(())
}

const LIVER_NS: u64 = 1_000_000_000;

type LiverCells = Beds<Liver>;

/// `J_X = P_X (c_X,i - c_X,cell)`, positive into the cells, each fuel on its own `P_X` (research 13, rows "Glucose into
/// and out of the liver's cells" and "Fuels and products across the cell membrane"). A pool that holds none has a
/// concentration of zero, so no fuel crosses out of it.
fn crossing<'b, Q: CellFuel>(
    laws: &mut FragmentBuilder<'b, Hepatic>,
    ports: &HepaticPorts<'b>,
    key: &'static str,
    class: RateClass,
) where
    Product<Rate<Water>, Quotient<Q, Water>>: SameDimension<Rate<Q>>,
{
    let route = ports.fuel_into_cells::<Q>(laws);
    let open = laws.parameter::<Rate<Water>>(ParameterKey::new(key), Admissible::positive());
    let rate = laws.site_kernel(|mut k| {
        let (held, solvent) = (
            k.at_site(&route.from_amount::<Q>()),
            k.at_site(&route.from_amount::<Water>()),
        );
        let outside = k.divide(held, solvent);
        let (held, solvent) = (
            k.at_site(&route.to_amount::<Q>()),
            k.at_site(&route.to_amount::<Water>()),
        );
        let inside = k.divide(held, solvent);
        let difference = k.subtract(outside, inside);
        let open = k.parameter(&open);
        let product = k.multiply(open, difference);
        let rate = k.as_dimension(product);
        k.finish(rate, laws.every_mode(), class)
    });
    laws.transfer_at(&route, rate);
}

/// What every reaction of the liver's cells reads beside its own parameters. The two effects are held values of
/// research 13's `E_ins` and `E_gcg`, each a receptor effect from 0 to 1.
struct Held<'b> {
    insulin: Parameter<'b, Hepatic, Dimensionless>,
    glucagon: Parameter<'b, Hepatic, Dimensionless>,
    oxygen_half: Parameter<'b, Hepatic, Quotient<Oxygen, Water>>,
    class: RateClass,
}
impl<'b> Held<'b> {
    fn declare(laws: &mut FragmentBuilder<'b, Hepatic>, class: RateClass) -> Self {
        let key = ParameterKey::new;
        Self {
            insulin: laws.parameter(key("hp.insulin-effect-held"), Admissible::unit_interval()),
            glucagon: laws.parameter(key("hp.glucagon-effect-held"), Admissible::unit_interval()),
            oxygen_half: laws.parameter(key("hp.oxygen-half"), Admissible::positive()),
            class,
        }
    }
    /// The share of its rate a reaction that burns keeps: `c_O2 / (K_O + c_O2)` on the cells' own oxygen, written
    /// over the cells' water. Research 13 gives the reactions no oxygen term. Each burns part of what it uses with
    /// oxygen in its own counts, and this share is exactly zero in a cell that holds none, so none draws oxygen from
    /// one.
    fn oxygen_share<'k, Q>(
        &self,
        k: &mut Kernel<'b, 'k, Hepatic, LiverCells>,
        reaction: &Reaction<'b, Hepatic, LiverCells, Q>,
    ) -> Expr<'b, 'k, Hepatic, Dimensionless> {
        let (oxygen, water) = (
            k.at_site(&reaction.amount::<Oxygen>()),
            k.at_site(&reaction.amount::<Water>()),
        );
        let half = k.parameter(&self.oxygen_half);
        let half = k.multiply(half, water);
        let half = k.as_dimension::<_, Oxygen>(half);
        let below = k.add(half, oxygen);
        let share = k.divide(oxygen, below);
        k.as_dimension::<_, Dimensionless>(share)
    }
}

/// The five reactions of the liver's cells. Every whole-number count here is synthetic: each reaction balances its
/// elements and burns part of what it uses with oxygen, in the shape record 0010 gives a reaction's proportions and
/// body 01's row FU-23 gives the amino acids' use. No source sets a count.
struct Reactions<'b> {
    made: Reaction<'b, Hepatic, LiverCells, Glucose>,
    broken: Reaction<'b, Hepatic, LiverCells, Glycogen>,
    from_lactate: Reaction<'b, Hepatic, LiverCells, Glucose>,
    from_glycerol: Reaction<'b, Hepatic, LiverCells, Glucose>,
    amino_acids: Reaction<'b, Hepatic, LiverCells, AminoAcids>,
}
impl<'b> Reactions<'b> {
    fn declare(laws: &mut FragmentBuilder<'b, Hepatic>) -> Self {
        let at = Space::Cells;
        Self {
            made: laws.reaction(
                "glycogen made",
                Proportions::<Glucose, 20>::using(at)
                    .uses::<Oxygen, 6>(at)
                    .makes::<Glycogen, 19>(at)
                    .makes::<CarbonDioxide, 6>(at)
                    .makes::<Water, 25>(at)
                    .energy_into(Space::Thermal),
            ),
            broken: laws.reaction(
                "glycogen broken down",
                Proportions::<Glycogen>::using(at)
                    .uses::<Water, 1>(at)
                    .makes::<Glucose, 1>(at)
                    .energy_into(Space::Thermal),
            ),
            from_lactate: laws.reaction(
                "glucose from lactate",
                Proportions::<Glucose>::making(at)
                    .uses::<Lactate, 3>(at)
                    .uses::<Oxygen, 3>(at)
                    .makes::<CarbonDioxide, 3>(at)
                    .makes::<Water, 3>(at)
                    .energy_into(Space::Thermal),
            ),
            from_glycerol: laws.reaction(
                "glucose from glycerol",
                Proportions::<Glucose>::making(at)
                    .uses::<Glycerol, 2>(at)
                    .uses::<Oxygen, 1>(at)
                    .makes::<Water, 2>(at)
                    .energy_into(Space::Thermal),
            ),
            amino_acids: laws.reaction(
                "amino acids into urea and glucose",
                Proportions::<AminoAcids, 8>::using(at)
                    .uses::<Oxygen, 6>(at)
                    .makes::<Urea, 4>(at)
                    .makes::<Glucose, 3>(at)
                    .makes::<CarbonDioxide, 2>(at)
                    .makes::<Water, 2>(at)
                    .energy_into(Space::Thermal),
            ),
        }
    }
}

/// `J_syn = k_syn E_ins c_glc,cell smooth_max(1 - G_L / G_max, 0, w)`, the glucose used per second (research 13, row
/// "Glycogen made in the liver").
fn glycogen_made<'b>(
    laws: &mut FragmentBuilder<'b, Hepatic>,
    made: &Reaction<'b, Hepatic, LiverCells, Glucose>,
    held: &Held<'b>,
) {
    let key = ParameterKey::new;
    let speed = laws.parameter::<Rate<Water>>(key("hp.glycogen-made-clearance"), Admissible::positive());
    let most = laws.parameter::<Glycogen>(key("hp.glycogen-most"), Admissible::positive());
    let width = laws.parameter::<Dimensionless>(key("hp.glycogen-width"), Admissible::positive());
    let rate = laws.site_kernel(|mut k| {
        let (glucose, water) = (
            k.at_site(&made.amount::<Glucose>()),
            k.at_site(&made.amount::<Water>()),
        );
        let concentration = k.divide(glucose, water);
        let clearance = k.parameter(&speed);
        let product = k.multiply(clearance, concentration);
        let plain = k.as_dimension::<_, Rate<Glucose>>(product);
        let (store, most) = (k.at_site(&made.amount::<Glycogen>()), k.parameter(&most));
        let room = k.subtract(most, store);
        let room = k.divide(room, most);
        let room = k.as_dimension::<_, Dimensionless>(room);
        let (none, width) = (k.zero(), k.parameter(&width));
        let room = k.smooth_max(room, none, width);
        let effect = k.parameter(&held.insulin);
        let driven = k.scale(plain, effect);
        let stored = k.scale(driven, room);
        let share = held.oxygen_share(&mut k, made);
        let value = k.scale(stored, share);
        k.finish(value, laws.every_mode(), held.class)
    });
    laws.react_at(made, rate);
}

/// `J_brk = k_brk (1 - S_I E_ins)(1 + S_G E_gcg) G_L / (K_G + G_L)`, the glycogen used per second (research 13, row
/// "Glycogen broken down in the liver"). The contract takes no literal one, so `1 - S E` is written `x - x S E`. It
/// burns nothing, and a store that holds none gives a rate of exactly zero.
fn glycogen_broken_down<'b>(
    laws: &mut FragmentBuilder<'b, Hepatic>,
    broken: &Reaction<'b, Hepatic, LiverCells, Glycogen>,
    held: &Held<'b>,
) {
    let key = ParameterKey::new;
    let fastest = laws.parameter::<Rate<Glycogen>>(key("hp.glycogen-breakdown-most"), Admissible::positive());
    let half = laws.parameter::<Glycogen>(key("hp.glycogen-breakdown-half"), Admissible::positive());
    let by_insulin =
        laws.parameter::<Dimensionless>(key("hp.breakdown-insulin-gain"), Admissible::unit_interval());
    let by_glucagon =
        laws.parameter::<Dimensionless>(key("hp.breakdown-glucagon-gain"), Admissible::nonnegative());
    let rate = laws.site_kernel(|mut k| {
        let (store, half) = (k.at_site(&broken.amount::<Glycogen>()), k.parameter(&half));
        let reach = k.add(store, half);
        let share = k.divide(store, reach);
        let share = k.as_dimension::<_, Dimensionless>(share);
        let fastest = k.parameter(&fastest);
        let plain = k.scale(fastest, share);
        let (gain, effect) = (k.parameter(&by_insulin), k.parameter(&held.insulin));
        let cut = k.scale(plain, gain);
        let cut = k.scale(cut, effect);
        let kept = k.subtract(plain, cut);
        let (gain, effect) = (k.parameter(&by_glucagon), k.parameter(&held.glucagon));
        let raised = k.scale(kept, gain);
        let raised = k.scale(raised, effect);
        let value = k.add(kept, raised);
        k.finish(value, laws.every_mode(), held.class)
    });
    laws.react_at(broken, rate);
}

/// `J_X = k_X c_X,cell (1 + S_G,X E_gcg)`, the glucose made per second from the substrate `X` (research 13, row
/// "Glucose made from lactate and glycerol").
fn glucose_from<'b, X: Reactant>(
    laws: &mut FragmentBuilder<'b, Hepatic>,
    reaction: &Reaction<'b, Hepatic, LiverCells, Glucose>,
    held: &Held<'b>,
    speed: &'static str,
    gain: &'static str,
) where
    Product<Quotient<Rate<Glucose>, Quotient<X, Water>>, Quotient<X, Water>>: SameDimension<Rate<Glucose>>,
{
    let speed = laws.parameter::<Quotient<Rate<Glucose>, Quotient<X, Water>>>(
        ParameterKey::new(speed),
        Admissible::nonnegative(),
    );
    let gain = laws.parameter::<Dimensionless>(ParameterKey::new(gain), Admissible::nonnegative());
    let rate = laws.site_kernel(|mut k| {
        let (substrate, water) = (
            k.at_site(&reaction.amount::<X>()),
            k.at_site(&reaction.amount::<Water>()),
        );
        let concentration = k.divide(substrate, water);
        let speed = k.parameter(&speed);
        let product = k.multiply(speed, concentration);
        let plain = k.as_dimension::<_, Rate<Glucose>>(product);
        let (gain, effect) = (k.parameter(&gain), k.parameter(&held.glucagon));
        let raised = k.scale(plain, gain);
        let raised = k.scale(raised, effect);
        let made = k.add(plain, raised);
        let share = held.oxygen_share(&mut k, reaction);
        let value = k.scale(made, share);
        k.finish(value, laws.every_mode(), held.class)
    });
    laws.react_at(reaction, rate);
}

/// `J_aa = k_aa c_aa,cell`, the amino acids used per second (research 13, row "Amino acids into urea and glucose").
fn amino_acids_used<'b>(
    laws: &mut FragmentBuilder<'b, Hepatic>,
    used: &Reaction<'b, Hepatic, LiverCells, AminoAcids>,
    held: &Held<'b>,
) {
    let speed = laws.parameter::<Rate<Water>>(
        ParameterKey::new("hp.amino-acid-clearance"),
        Admissible::nonnegative(),
    );
    let rate = laws.site_kernel(|mut k| {
        let (amino_acids, water) = (
            k.at_site(&used.amount::<AminoAcids>()),
            k.at_site(&used.amount::<Water>()),
        );
        let concentration = k.divide(amino_acids, water);
        let clearance = k.parameter(&speed);
        let product = k.multiply(clearance, concentration);
        let plain = k.as_dimension::<_, Rate<AminoAcids>>(product);
        let share = held.oxygen_share(&mut k, used);
        let value = k.scale(plain, share);
        k.finish(value, laws.every_mode(), held.class)
    });
    laws.react_at(used, rate);
}

/// The liver's laws: flow through its sinusoids, each fuel's crossing between its bed's interstitium and its cells,
/// and the five reactions of its cells.
pub fn declare<'b>(
    laws: &mut FragmentBuilder<'b, Hepatic>,
    ports: &HepaticPorts<'b>,
) -> Result<(), AdmissionError> {
    sinusoids(laws, ports)?;
    let class = RateClass::new(RateBand::Reflex, LIVER_NS)?;
    crossing::<Glucose>(laws, ports, "hp.glucose-crossing", class);
    crossing::<Lactate>(laws, ports, "hp.lactate-crossing", class);
    crossing::<Glycerol>(laws, ports, "hp.glycerol-crossing", class);
    crossing::<AminoAcids>(laws, ports, "hp.amino-acid-crossing", class);
    let (held, reactions) = (Held::declare(laws, class), Reactions::declare(laws));
    glycogen_made(laws, &reactions.made, &held);
    glycogen_broken_down(laws, &reactions.broken, &held);
    glucose_from::<Lactate>(
        laws,
        &reactions.from_lactate,
        &held,
        "hp.glucose-from-lactate",
        "hp.lactate-glucagon-gain",
    );
    glucose_from::<Glycerol>(
        laws,
        &reactions.from_glycerol,
        &held,
        "hp.glucose-from-glycerol",
        "hp.glycerol-glucagon-gain",
    );
    amino_acids_used(laws, &reactions.amino_acids, &held);
    Ok(())
}
