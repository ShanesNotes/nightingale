use ng_contract::*;

type Gi = Gastrointestinal;
/// A time written as one over a rate, so a declared number divided by it is a rate.
type Lag = Quotient<Dimensionless, Rate<Dimensionless>>;

fn class() -> Result<RateClass, AdmissionError> {
    RateClass::new(RateBand::Minutes, 60_000_000_000)
}

struct Reflection<'b> {
    sodium: Parameter<'b, Gi, Dimensionless>,
    potassium: Parameter<'b, Gi, Dimensionless>,
    chloride: Parameter<'b, Gi, Dimensionless>,
    glucose: Parameter<'b, Gi, Dimensionless>,
    amino_acids: Parameter<'b, Gi, Dimensionless>,
    diet_base: Parameter<'b, Gi, Dimensionless>,
    calcium: Parameter<'b, Gi, Dimensionless>,
    phosphate: Parameter<'b, Gi, Dimensionless>,
    magnesium: Parameter<'b, Gi, Dimensionless>,
}

struct Params<'b> {
    reflection: Reflection<'b>,
    reference_water: Parameter<'b, Gi, Water>,
    filtration: Parameter<'b, Gi, Quotient<Rate<Water>, Concentration<Osmoles>>>,
    drag_sodium: Parameter<'b, Gi, Dimensionless>,
    drag_potassium: Parameter<'b, Gi, Dimensionless>,
    sodium_most: Parameter<'b, Gi, Rate<Sodium>>,
    sodium_half: Parameter<'b, Gi, Quotient<Sodium, Water>>,
    sodium_per_glucose: Parameter<'b, Gi, Quotient<Sodium, Glucose>>,
    chloride_clearance: Parameter<'b, Gi, Rate<Water>>,
    glucose_most: Parameter<'b, Gi, Rate<Glucose>>,
    glucose_half: Parameter<'b, Gi, Quotient<Glucose, Water>>,
    amino_most: Parameter<'b, Gi, Rate<AminoAcids>>,
    amino_half: Parameter<'b, Gi, Quotient<AminoAcids, Water>>,
    chyle: Parameter<'b, Gi, Rate<Dimensionless>>,
    emptying_a: Parameter<'b, Gi, Quotient<Lag, Volume>>,
    emptying_b: Parameter<'b, Gi, Quotient<Lag, Volume>>,
    emptying_half: Parameter<'b, Gi, Dimensionless>,
    emptying_volume: Parameter<'b, Gi, Volume>,
    emptying_density: Parameter<'b, Gi, Quotient<Energy, Volume>>,
    energy_glucose: Parameter<'b, Gi, Quotient<Energy, Glucose>>,
    energy_fat: Parameter<'b, Gi, Quotient<Energy, Triglyceride>>,
    energy_amino: Parameter<'b, Gi, Quotient<Energy, AminoAcids>>,
}

fn declared<'b>(laws: &mut FragmentBuilder<'b, Gi>) -> Params<'b> {
    let key = ParameterKey::new;
    let share =
        |laws: &mut FragmentBuilder<'b, Gi>, name| laws.parameter(key(name), Admissible::nonnegative());
    let reflection = Reflection {
        sodium: share(laws, "gi.reflection-sodium"),
        potassium: share(laws, "gi.reflection-potassium"),
        chloride: share(laws, "gi.reflection-chloride"),
        glucose: share(laws, "gi.reflection-glucose"),
        amino_acids: share(laws, "gi.reflection-amino-acids"),
        diet_base: share(laws, "gi.reflection-diet-base"),
        calcium: share(laws, "gi.reflection-calcium"),
        phosphate: share(laws, "gi.reflection-phosphate"),
        magnesium: share(laws, "gi.reflection-magnesium"),
    };
    Params {
        reflection,
        reference_water: laws.parameter(key("gi.reference-water"), Admissible::positive()),
        filtration: laws.parameter(key("gi.filtration"), Admissible::positive()),
        drag_sodium: share(laws, "gi.drag-sodium"),
        drag_potassium: share(laws, "gi.drag-potassium"),
        sodium_most: laws.parameter(key("gi.sodium-carrier-most"), Admissible::nonnegative()),
        sodium_half: laws.parameter(key("gi.sodium-carrier-half"), Admissible::positive()),
        sodium_per_glucose: laws.parameter(key("gi.sodium-per-glucose"), Admissible::nonnegative()),
        chloride_clearance: laws.parameter(key("gi.chloride-clearance"), Admissible::nonnegative()),
        glucose_most: laws.parameter(key("gi.glucose-carrier-most"), Admissible::nonnegative()),
        glucose_half: laws.parameter(key("gi.glucose-carrier-half"), Admissible::positive()),
        amino_most: laws.parameter(key("gi.amino-acid-carrier-most"), Admissible::nonnegative()),
        amino_half: laws.parameter(key("gi.amino-acid-carrier-half"), Admissible::positive()),
        chyle: laws.parameter(key("gi.chyle-rate"), Admissible::nonnegative()),
        emptying_a: laws.parameter(key("gi.emptying-a"), Admissible::positive()),
        emptying_b: laws.parameter(key("gi.emptying-b"), Admissible::nonnegative()),
        emptying_half: laws.parameter(key("gi.emptying-half"), Admissible::positive()),
        emptying_volume: laws.parameter(key("gi.emptying-volume"), Admissible::positive()),
        emptying_density: laws.parameter(key("gi.emptying-density"), Admissible::positive()),
        energy_glucose: laws.parameter(key("gi.energy-glucose"), Admissible::nonnegative()),
        energy_fat: laws.parameter(key("gi.energy-triglyceride"), Admissible::nonnegative()),
        energy_amino: laws.parameter(key("gi.energy-amino-acids"), Admissible::nonnegative()),
    }
}

/// Where a kernel reads a lumen: a gut or absorbing edge's upstream end, or a pair's pool.
trait Lumen<'b> {
    type At;
    fn of<'k, R: Substance>(&self, k: &mut Kernel<'b, 'k, Gi, Self::At>) -> Expr<'b, 'k, Gi, R>;
}
impl<'b, Q> Lumen<'b> for EdgeRoute<'b, Gi, Q, AbsorbingEdge> {
    type At = AbsorbingEdge;
    fn of<'k, R: Substance>(&self, k: &mut Kernel<'b, 'k, Gi, AbsorbingEdge>) -> Expr<'b, 'k, Gi, R> {
        k.at_edge(&self.from_amount::<R>())
    }
}
impl<'b, Q> Lumen<'b> for EdgeRoute<'b, Gi, Q, GutEdge> {
    type At = GutEdge;
    fn of<'k, R: Substance>(&self, k: &mut Kernel<'b, 'k, Gi, GutEdge>) -> Expr<'b, 'k, Gi, R> {
        k.at_edge(&self.from_amount::<R>())
    }
}
impl<'b, Q> Lumen<'b> for Pair<'b, Gi, Q> {
    type At = Body;
    fn of<'k, R: Substance>(&self, k: &mut Kernel<'b, 'k, Gi, Body>) -> Expr<'b, 'k, Gi, R> {
        k.read(&self.amount::<R>())
    }
}

/// `sum_s sigma_s n_s`, in osmoles, over the nine osmotic species a lumen holds, each read by `$at!`.
macro_rules! osmoles {
    ($k:ident, $p:ident, $at:ident) => {{
        let mut sum = osmoles!(@one $k, $p.reflection.sodium, $at!(Sodium));
        let term = osmoles!(@one $k, $p.reflection.potassium, $at!(Potassium));
        sum = $k.add(sum, term);
        let term = osmoles!(@one $k, $p.reflection.chloride, $at!(Chloride));
        sum = $k.add(sum, term);
        let term = osmoles!(@one $k, $p.reflection.glucose, $at!(Glucose));
        sum = $k.add(sum, term);
        let term = osmoles!(@one $k, $p.reflection.amino_acids, $at!(AminoAcids));
        sum = $k.add(sum, term);
        let term = osmoles!(@one $k, $p.reflection.diet_base, $at!(DietBase));
        sum = $k.add(sum, term);
        let term = osmoles!(@one $k, $p.reflection.calcium, $at!(Calcium));
        sum = $k.add(sum, term);
        let term = osmoles!(@one $k, $p.reflection.phosphate, $at!(Phosphate));
        sum = $k.add(sum, term);
        let term = osmoles!(@one $k, $p.reflection.magnesium, $at!(Magnesium));
        $k.add(sum, term)
    }};
    (@one $k:ident, $sigma:expr, $amount:expr) => {{
        let amount = $amount;
        let osmoles = $k.as_dimension::<_, Osmoles>(amount);
        let sigma = $k.parameter(&$sigma);
        $k.scale(osmoles, sigma)
    }};
}

/// The effective osmolality of the gut bed's plasma, `sum sigma_s c_s`.
fn plasma_osmolality<'b, 'k, Q>(
    k: &mut Kernel<'b, 'k, Gi, AbsorbingEdge>,
    route: &EdgeRoute<'b, Gi, Q, AbsorbingEdge>,
    p: &Params<'b>,
) -> Expr<'b, 'k, Gi, Concentration<Osmoles>> {
    macro_rules! at {
        ($q:ty) => {
            k.at_edge(&route.to_amount::<$q>())
        };
    }
    let sum = osmoles!(k, p, at);
    let water = at!(Water);
    let volume = k.volume(water);
    let value = k.divide(sum, volume);
    k.as_dimension(value)
}

/// The lumen's water `W`, and `W + W_r`, the water every concentration in the lumen divides by.
struct Shape<'b, 'k> {
    water: Expr<'b, 'k, Gi, Water>,
    reach: Expr<'b, 'k, Gi, Water>,
}
impl<'b, 'k> Shape<'b, 'k> {
    fn of<S, L: Lumen<'b, At = S>>(k: &mut Kernel<'b, 'k, Gi, S>, at: &L, p: &Params<'b>) -> Self {
        let water = at.of::<Water>(k);
        let reference = k.parameter(&p.reference_water);
        let reach = k.add(water, reference);
        Self { water, reach }
    }
    /// `W / (W + W_r)`.
    fn wetted<S>(&self, k: &mut Kernel<'b, 'k, Gi, S>) -> Expr<'b, 'k, Gi, Dimensionless> {
        let share = k.divide(self.water, self.reach);
        k.as_dimension(share)
    }
}

/// The osmotic water row from the lumen into the gut bed's plasma, `L_f (f Phi_p - S / (W + W_r))`, which is `f`
/// times the literal row with `W` cancelled.
fn osmotic<'b, 'k, S, L: Lumen<'b, At = S>>(
    k: &mut Kernel<'b, 'k, Gi, S>,
    at: &L,
    p: &Params<'b>,
    plasma: Expr<'b, 'k, Gi, Concentration<Osmoles>>,
) -> Expr<'b, 'k, Gi, Rate<Water>> {
    let shape = Shape::of(k, at, p);
    let sum = {
        macro_rules! at {
            ($q:ty) => {
                at.of::<$q>(k)
            };
        }
        osmoles!(k, p, at)
    };
    let volume = k.volume(shape.reach);
    let lumen = k.divide(sum, volume);
    let lumen = k.as_dimension::<_, Concentration<Osmoles>>(lumen);
    let filtration = k.parameter(&p.filtration);
    let wetted = shape.wetted(k);
    let pull = k.scale(plasma, wetted);
    let head = k.subtract(pull, lumen);
    let flow = k.multiply(filtration, head);
    k.as_dimension::<_, Rate<Water>>(flow)
}

/// A saturable carrier written in amounts, `f most n / (half (W + W_r) + n)`.
fn carrier<'b, 'k, S, Q: Substance, L: Lumen<'b, At = S>>(
    k: &mut Kernel<'b, 'k, Gi, S>,
    at: &L,
    p: &Params<'b>,
    most: &Parameter<'b, Gi, Rate<Q>>,
    half: &Parameter<'b, Gi, Quotient<Q, Water>>,
) -> Expr<'b, 'k, Gi, Rate<Q>>
where
    Product<Quotient<Q, Water>, Water>: SameDimension<Q>,
    Quotient<Q, Q>: SameDimension<Dimensionless>,
{
    let shape = Shape::of(k, at, p);
    let amount = at.of::<Q>(k);
    let half = k.parameter(half);
    let reach = k.multiply(half, shape.reach);
    let reach = k.as_dimension::<_, Q>(reach);
    let below = k.add(reach, amount);
    let share = k.divide(amount, below);
    let share = k.as_dimension::<_, Dimensionless>(share);
    let most = k.parameter(most);
    let value = k.scale(most, share);
    let wetted = shape.wetted(k);
    k.scale(value, wetted)
}

/// Solvent drag, `share J_w n / (W + W_r)`, with `J_w` the osmotic row.
fn drag<'b, 'k, S, Q: Substance, L: Lumen<'b, At = S>>(
    k: &mut Kernel<'b, 'k, Gi, S>,
    at: &L,
    p: &Params<'b>,
    flow: Expr<'b, 'k, Gi, Rate<Water>>,
    share: &Parameter<'b, Gi, Dimensionless>,
) -> Expr<'b, 'k, Gi, Rate<Q>>
where
    Product<Rate<Water>, Quotient<Q, Water>>: SameDimension<Rate<Q>>,
{
    let shape = Shape::of(k, at, p);
    let amount = at.of::<Q>(k);
    let concentration = k.divide(amount, shape.reach);
    let carried = k.multiply(flow, concentration);
    let carried = k.as_dimension::<_, Rate<Q>>(carried);
    let share = k.parameter(share);
    k.scale(carried, share)
}

fn glucose_rate<'b, 'k, S, L: Lumen<'b, At = S>>(
    k: &mut Kernel<'b, 'k, Gi, S>,
    at: &L,
    p: &Params<'b>,
) -> Expr<'b, 'k, Gi, Rate<Glucose>> {
    carrier(k, at, p, &p.glucose_most, &p.glucose_half)
}

fn sodium_rate<'b, 'k, S, L: Lumen<'b, At = S>>(
    k: &mut Kernel<'b, 'k, Gi, S>,
    at: &L,
    p: &Params<'b>,
    flow: Expr<'b, 'k, Gi, Rate<Water>>,
    glucose: Expr<'b, 'k, Gi, Rate<Glucose>>,
) -> Expr<'b, 'k, Gi, Rate<Sodium>> {
    let dragged = drag::<_, Sodium, _>(k, at, p, flow, &p.drag_sodium);
    let per = k.parameter(&p.sodium_per_glucose);
    let coupled = k.multiply(glucose, per);
    let coupled = k.as_dimension::<_, Rate<Sodium>>(coupled);
    let carried = carrier(k, at, p, &p.sodium_most, &p.sodium_half);
    let value = k.add(dragged, coupled);
    k.add(value, carried)
}

/// `k_Cl n / (W + W_r)` for one species, the chloride row's clearance of its amount.
fn cleared<'b, 'k, S, Q: Substance, L: Lumen<'b, At = S>>(
    k: &mut Kernel<'b, 'k, Gi, S>,
    at: &L,
    p: &Params<'b>,
) -> Expr<'b, 'k, Gi, Rate<Q>>
where
    Product<Rate<Water>, Quotient<Q, Water>>: SameDimension<Rate<Q>>,
{
    let shape = Shape::of(k, at, p);
    let amount = at.of::<Q>(k);
    let concentration = k.divide(amount, shape.reach);
    let clearance = k.parameter(&p.chloride_clearance);
    let linear = k.multiply(clearance, concentration);
    k.as_dimension::<_, Rate<Q>>(linear)
}

/// `J_Cl = J_Na + J_K + k_Cl (n_Cl - n_Na - n_K) / (W + W_r)`: chloride follows the cations it pairs, and the linear
/// term reads only the lumen's unpaired chloride, so the lumen's charge relaxes to none.
fn chloride_rate<'b, 'k, S, L: Lumen<'b, At = S>>(
    k: &mut Kernel<'b, 'k, Gi, S>,
    at: &L,
    p: &Params<'b>,
    flow: Expr<'b, 'k, Gi, Rate<Water>>,
    glucose: Expr<'b, 'k, Gi, Rate<Glucose>>,
) -> Expr<'b, 'k, Gi, Rate<Chloride>> {
    let sodium = sodium_rate(k, at, p, flow, glucose);
    let potassium = drag::<_, Potassium, _>(k, at, p, flow, &p.drag_potassium);
    let sodium: Expr<'_, '_, Gi, Rate<Chloride>> = k.as_dimension(sodium);
    let potassium: Expr<'_, '_, Gi, Rate<Chloride>> = k.as_dimension(potassium);
    let paired = k.add(sodium, potassium);
    let linear = cleared::<_, Chloride, _>(k, at, p);
    let sodium = cleared::<_, Sodium, _>(k, at, p);
    let sodium: Expr<'_, '_, Gi, Rate<Chloride>> = k.as_dimension(sodium);
    let potassium = cleared::<_, Potassium, _>(k, at, p);
    let potassium: Expr<'_, '_, Gi, Rate<Chloride>> = k.as_dimension(potassium);
    let linear = k.subtract(linear, sodium);
    let linear = k.subtract(linear, potassium);
    k.add(paired, linear)
}

fn amino_rate<'b, 'k, S, L: Lumen<'b, At = S>>(
    k: &mut Kernel<'b, 'k, Gi, S>,
    at: &L,
    p: &Params<'b>,
) -> Expr<'b, 'k, Gi, Rate<AminoAcids>> {
    carrier(k, at, p, &p.amino_most, &p.amino_half)
}

fn fat_rate<'b, 'k, S, L: Lumen<'b, At = S>>(
    k: &mut Kernel<'b, 'k, Gi, S>,
    at: &L,
    p: &Params<'b>,
) -> Expr<'b, 'k, Gi, Rate<Triglyceride>> {
    let fat = at.of::<Triglyceride>(k);
    let (none, pace) = (k.zero(), k.parameter(&p.chyle));
    k.relax(fat, none, pace)
}

/// `J_i = q(K) n_i / (V_h + V)` with `q = 1 / (2 (a - b exp(-K)))` and `K = E / (V_h + V)` over a declared density,
/// read from the stomach at `at`: the gut edge's upstream end, or the stomach's intake pair.
fn emptied<'b, 'k, S, Q: Substance, L: Lumen<'b, At = S>>(
    k: &mut Kernel<'b, 'k, Gi, S>,
    at: &L,
    p: &Params<'b>,
) -> Expr<'b, 'k, Gi, Rate<Q>> {
    let amount = at.of::<Q>(k);
    let water = at.of::<Water>(k);
    let volume = k.volume(water);
    let reference = k.parameter(&p.emptying_volume);
    let held = k.add(reference, volume);
    let glucose = at.of::<Glucose>(k);
    let content = k.parameter(&p.energy_glucose);
    let glucose = k.multiply(content, glucose);
    let mut energy = k.as_dimension::<_, Energy>(glucose);
    let fat = at.of::<Triglyceride>(k);
    let content = k.parameter(&p.energy_fat);
    let fat = k.multiply(content, fat);
    let fat = k.as_dimension::<_, Energy>(fat);
    energy = k.add(energy, fat);
    let amino = at.of::<AminoAcids>(k);
    let content = k.parameter(&p.energy_amino);
    let amino = k.multiply(content, amino);
    let amino = k.as_dimension::<_, Energy>(amino);
    energy = k.add(energy, amino);
    let density = k.parameter(&p.emptying_density);
    let scale = k.multiply(density, held);
    let scale = k.as_dimension::<_, Energy>(scale);
    let dense = k.divide(energy, scale);
    let dense = k.as_dimension::<_, Dimensionless>(dense);
    let zero = k.zero();
    let falling = k.subtract(zero, dense);
    let fall = k.exp(falling);
    let (a, b) = (k.parameter(&p.emptying_a), k.parameter(&p.emptying_b));
    let b = k.scale(b, fall);
    let per = k.subtract(a, b);
    let lag = k.multiply(per, held);
    let lag = k.as_dimension::<_, Lag>(lag);
    let half = k.parameter(&p.emptying_half);
    let pace = k.divide(half, lag);
    let pace = k.as_dimension::<_, Rate<Dimensionless>>(pace);
    let none = k.zero();
    k.relax(amount, none, pace)
}

/// Emptying: each species leaves the stomach for the small intestine as the same share of its amount a second
/// (`emptied`).
fn emptying<'b, Q: Ingested>(
    laws: &mut FragmentBuilder<'b, Gi>,
    ports: &GastrointestinalPorts<'b>,
    p: &Params<'b>,
) -> Result<(), AdmissionError> {
    let route = ports.transit::<Q>(laws);
    let class = class()?;
    let rate = laws.edge_kernel(|mut k| {
        let value = emptied::<_, Q, _>(&mut k, &route, p);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer_along(&route, rate);
    Ok(())
}

fn absorption<'b>(
    laws: &mut FragmentBuilder<'b, Gi>,
    ports: &GastrointestinalPorts<'b>,
    p: &Params<'b>,
) -> Result<(), AdmissionError> {
    let class = class()?;
    let route = ports.absorption::<Water>(laws);
    let rate = laws.edge_kernel(|mut k| {
        let plasma = plasma_osmolality(&mut k, &route, p);
        let value = osmotic(&mut k, &route, p, plasma);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer_along(&route, rate);

    let route = ports.absorption::<Sodium>(laws);
    let rate = laws.edge_kernel(|mut k| {
        let plasma = plasma_osmolality(&mut k, &route, p);
        let flow = osmotic(&mut k, &route, p, plasma);
        let glucose = glucose_rate(&mut k, &route, p);
        let value = sodium_rate(&mut k, &route, p, flow, glucose);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer_along(&route, rate);

    let route = ports.absorption::<Potassium>(laws);
    let rate = laws.edge_kernel(|mut k| {
        let plasma = plasma_osmolality(&mut k, &route, p);
        let flow = osmotic(&mut k, &route, p, plasma);
        let value = drag::<_, Potassium, _>(&mut k, &route, p, flow, &p.drag_potassium);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer_along(&route, rate);

    let route = ports.absorption::<Chloride>(laws);
    let rate = laws.edge_kernel(|mut k| {
        // No law reads another law's flow, so chloride's kernel computes the cations' rows again.
        let plasma = plasma_osmolality(&mut k, &route, p);
        let flow = osmotic(&mut k, &route, p, plasma);
        let glucose = glucose_rate(&mut k, &route, p);
        let value = chloride_rate(&mut k, &route, p, flow, glucose);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer_along(&route, rate);

    let route = ports.absorption::<Glucose>(laws);
    let rate = laws.edge_kernel(|mut k| {
        let value = glucose_rate(&mut k, &route, p);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer_along(&route, rate);

    let route = ports.absorption::<AminoAcids>(laws);
    let rate = laws.edge_kernel(|mut k| {
        let value = amino_rate(&mut k, &route, p);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer_along(&route, rate);

    let route = ports.chyle(laws);
    let rate = laws.edge_kernel(|mut k| {
        let value = fat_rate(&mut k, &route, p);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer_along(&route, rate);
    Ok(())
}

/// One fecal exit: a declared share of what the stomach empties of `Q`, read through the stomach's intake pair.
fn share_exit<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Gi>,
    pair: &Pair<'b, Gi, Q>,
    stomach: &Pair<'b, Gi, Water>,
    share: &Parameter<'b, Gi, Dimensionless>,
    p: &Params<'b>,
) -> Result<(), AdmissionError> {
    let class = class()?;
    let rate = laws.kernel(|mut k| {
        let emptied = emptied::<_, Q, _>(&mut k, stomach, p);
        let share = k.parameter(share);
        let value = k.scale(emptied, share);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(pair, rate));
    Ok(())
}

/// The fecal exits of water, sodium and potassium at their declared shares of what the stomach empties, each leaving
/// the small intestine, and chloride's as sodium's plus potassium's.
fn fecal_exits<'b>(
    laws: &mut FragmentBuilder<'b, Gi>,
    ports: &GastrointestinalPorts<'b>,
    p: &Params<'b>,
    stomach: &Pair<'b, Gi, Water>,
) -> Result<(), AdmissionError> {
    let class = class()?;
    let share = |laws: &mut FragmentBuilder<'b, Gi>, name| {
        laws.parameter::<Dimensionless>(ParameterKey::new(name), Admissible::nonnegative())
    };
    let water_share = share(laws, "gi.unabsorbed-water");
    let sodium_share = share(laws, "gi.unabsorbed-sodium");
    let potassium_share = share(laws, "gi.unabsorbed-potassium");
    let water = ports.boundary::<Feces<Water>>()?.route;
    share_exit(laws, &water, stomach, &water_share, p)?;
    let sodium = ports.boundary::<Feces<Sodium>>()?.route;
    share_exit(laws, &sodium, stomach, &sodium_share, p)?;
    let potassium = ports.boundary::<Feces<Potassium>>()?.route;
    share_exit(laws, &potassium, stomach, &potassium_share, p)?;
    // Chloride leaves with the cations, one for one, so the exit moves no charge.
    let pair = ports.boundary::<Feces<Chloride>>()?.route;
    let rate = laws.kernel(|mut k| {
        let with_sodium = emptied::<_, Sodium, _>(&mut k, stomach, p);
        let r = k.parameter(&sodium_share);
        let with_sodium = k.scale(with_sodium, r);
        let with_potassium = emptied::<_, Potassium, _>(&mut k, stomach, p);
        let r = k.parameter(&potassium_share);
        let with_potassium = k.scale(with_potassium, r);
        let with_sodium: Expr<'_, '_, Gi, Rate<Chloride>> = k.as_dimension(with_sodium);
        let with_potassium: Expr<'_, '_, Gi, Rate<Chloride>> = k.as_dimension(with_potassium);
        let value = k.add(with_sodium, with_potassium);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(&pair, rate));
    Ok(())
}

/// The gut's laws: emptying of all twelve ingested species, absorption of water, sodium, potassium, chloride, glucose
/// and amino acids, fat by the lymph route, and the fecal exits of water and its salts. `stomach` is the stomach's
/// intake pair, whose pool is the stomach's lumen.
pub fn declare<'b>(
    laws: &mut FragmentBuilder<'b, Gi>,
    ports: &GastrointestinalPorts<'b>,
    stomach: &Pair<'b, Gi, Water>,
) -> Result<(), AdmissionError> {
    let p = declared(laws);
    emptying::<Water>(laws, ports, &p)?;
    emptying::<Sodium>(laws, ports, &p)?;
    emptying::<Potassium>(laws, ports, &p)?;
    emptying::<Chloride>(laws, ports, &p)?;
    emptying::<Glucose>(laws, ports, &p)?;
    emptying::<Triglyceride>(laws, ports, &p)?;
    emptying::<AminoAcids>(laws, ports, &p)?;
    emptying::<DietBase>(laws, ports, &p)?;
    emptying::<Calcium>(laws, ports, &p)?;
    emptying::<Phosphate>(laws, ports, &p)?;
    emptying::<Magnesium>(laws, ports, &p)?;
    emptying::<Iron>(laws, ports, &p)?;
    absorption(laws, ports, &p)?;
    fecal_exits(laws, ports, &p, stomach)
}
