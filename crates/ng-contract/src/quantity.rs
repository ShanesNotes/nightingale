use crate::{
    AdmissionError, Basis, Chloride, EdgeKind, Energy, Potassium, SiteSet, Sodium, Substance, VascularEdge,
    Water,
};
use core::marker::PhantomData;

pub(crate) mod dimensions {
    pub trait Sealed {
        fn name() -> String;
    }
    pub trait Named {
        const NAME: &'static str;
    }
}
pub trait Dimension: dimensions::Sealed {}

mod material {
    pub trait Sealed {}
}
pub trait NonMaterial: material::Sealed + Dimension {}

mod sensed {
    pub trait Sealed {}
}
/// A dimension a guard can sense or a set point can follow.
/// ```compile_fail,E0277
/// use ng_contract::*;
/// fn heart_rate(laws: &mut FragmentBuilder<'_, Nervous>) {
///     laws.set_point::<Rate<Dimensionless>>("heart rate", Admissible::finite());
/// }
/// ```
/// ```
/// use ng_contract::*;
/// assert_eq!(Measure::<Rate<Dimensionless>>::UNIT, CanonicalUnit::PerSecond);
/// fn pressure(laws: &mut FragmentBuilder<'_, Nervous>) {
///     laws.set_point::<Pressure>("pressure", Admissible::finite());
/// }
/// ```
pub trait Sensed: sensed::Sealed + HasUnit {}

/// A dimension whose canonical unit the contract names.
pub trait HasUnit: Dimension {
    const UNIT: CanonicalUnit;
}

pub(crate) mod plain {
    pub trait Sealed {}
}
/// A dimension with no set point and no deviation anywhere inside it. The two algebra rows take only these, so
/// neither carries a set point or a deviation out of its own dimension, however deep it sits.
pub trait Plain: plain::Sealed + Dimension {}

pub enum Dimensionless {}
pub enum Pressure {}
pub enum Volume {}
pub enum Length {}
/// Simulated time, in seconds in a packet.
pub enum Time {}
/// Pressure per volume: a wall's stiffness, never a pressure.
pub enum Elastance {}
/// The sum of every ion's amount by its sign, in the amount unit.
pub enum Charge {}
pub enum Resistance {}
pub enum Inertance {}
pub enum Orifice {}
pub enum Temperature {}
pub enum Phase {}
pub enum Viscosity {}
/// An amount of one element's atoms, in the amount unit: what an element's conserved quantity totals.
pub enum Atoms {}
/// Dissolved particles that pull water: a space's osmolality is their concentration.
pub enum Osmoles {}
pub enum Ammonia {}
pub struct Rate<Q>(PhantomData<Q>);
pub struct Concentration<Q>(PhantomData<Q>);
/// Flow per pressure difference.
pub struct Conductance<Q>(PhantomData<Q>);
pub struct Product<A, B>(PhantomData<(A, B)>);
pub struct Quotient<A, B>(PhantomData<(A, B)>);
/// A set point in the unit of the variable it guards. It is its own dimension, so no law adds,
/// subtracts or relaxes across the two; `Kernel::deviation` is the one operator that takes their difference.
pub struct Reference<U: Sensed>(PhantomData<U>);
/// Volume per amount of a species, as the schema's fixed coefficient. It is no `Dimension`, so no parameter
/// takes it: albumin's partial volume, a parameter a wall's law reads, is a `Quotient<Volume, Albumin>`.
pub struct PartialVolume<Q>(PhantomData<Q>);
/// How far a measured value stands from its set point. It is its own dimension, so a deviation can never be
/// added to the variable it was read from. A law turns it into a dimensionless drive by dividing by a
/// declared width, or into a set point's rate by multiplying by a speed.
pub struct Deviation<U: Sensed>(PhantomData<U>);
/// A second-order binding constant: rate per amount of ligand per amount of free receptor.
pub struct Affinity<Q>(PhantomData<Q>);
pub struct PerSite<C: SiteSet, U>(PhantomData<(C, U)>);
pub struct PerEdge<U, E: EdgeKind = VascularEdge>(PhantomData<(U, E)>);

macro_rules! elements {
    ($($name:ident),*) => {
        /// An element whose atoms a reaction moves from one species to another, so where a reaction joins species its
        /// atoms, not each species, are what stays conserved.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Element {
            $($name),*
        }
        impl Element {
            pub(crate) const ALL: [Element; [$(Element::$name),*].len()] = [$(Element::$name),*];
        }
    };
}
elements!(Carbon, Hydrogen, Oxygen, Nitrogen);

/// What one unit of a species is made of, which a reaction's counts must balance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Makeup {
    /// No reaction may use or make it: it only moves from pool to pool, holding the fixed charge it states.
    Carried { charge: i64 },
    /// Whole counts of each element's atoms, and no fixed charge. A fuel holds energy, whose content per unit the
    /// schema states; the rest hold none, measured against carbon dioxide, water and nitrogen gas.
    Atoms {
        elements: &'static [(Element, i64)],
        fuel: bool,
    },
    /// One unit of energy.
    Energy,
}

macro_rules! named {
    (@rate $name:literal) => { concat!("rate(", $name, ")") };
    ($($dimension:ident = $name:literal),* $(,)?) => {$(
        impl dimensions::Named for $dimension {
            const NAME: &'static str = $name;
        }
        impl dimensions::Named for $crate::Rate<$dimension> {
            const NAME: &'static str = named!(@rate $name);
        }
        impl dimensions::Sealed for $dimension {
            fn name() -> String {
                String::from(<Self as dimensions::Named>::NAME)
            }
        }
        impl Dimension for $dimension {}
        impl plain::Sealed for $dimension {}
        impl Plain for $dimension {}
    )*};
}
pub(crate) use named;
named!(
    Dimensionless = "dimensionless",
    Pressure = "pressure",
    Volume = "volume",
    Length = "length",
    Time = "time",
    Elastance = "elastance",
    Charge = "charge",
    Resistance = "resistance",
    Inertance = "inertance",
    Orifice = "orifice",
    Temperature = "temperature",
    Phase = "phase",
    Viscosity = "viscosity",
    Atoms = "atoms",
    Osmoles = "osmoles",
    Ammonia = "ammonia",
);
impl<Q: Dimension> dimensions::Sealed for Rate<Q> {
    fn name() -> String {
        format!(named!(@rate "{}"), Q::name())
    }
}
impl<Q: Dimension> Dimension for Rate<Q> {}
impl<Q: Dimension> dimensions::Sealed for Concentration<Q> {
    fn name() -> String {
        format!("concentration({})", Q::name())
    }
}
impl<Q: Dimension> Dimension for Concentration<Q> {}
impl<Q: Dimension> dimensions::Sealed for Conductance<Q> {
    fn name() -> String {
        format!("conductance({})", Q::name())
    }
}
impl<Q: Dimension> Dimension for Conductance<Q> {}
impl<A: Dimension, B: Dimension> dimensions::Sealed for Product<A, B> {
    fn name() -> String {
        format!("product({},{})", A::name(), B::name())
    }
}
impl<A: Dimension, B: Dimension> Dimension for Product<A, B> {}
impl<A: Dimension, B: Dimension> dimensions::Sealed for Quotient<A, B> {
    fn name() -> String {
        format!("quotient({},{})", A::name(), B::name())
    }
}
impl<A: Dimension, B: Dimension> Dimension for Quotient<A, B> {}
impl<U: Sensed> dimensions::Sealed for Reference<U> {
    fn name() -> String {
        format!("reference({})", U::name())
    }
}
impl<U: Sensed> Dimension for Reference<U> {}
impl<U: Sensed> dimensions::Sealed for Deviation<U> {
    fn name() -> String {
        format!("deviation({})", U::name())
    }
}
impl<U: Sensed> Dimension for Deviation<U> {}
impl<Q: Dimension> dimensions::Sealed for Affinity<Q> {
    fn name() -> String {
        format!("affinity({})", Q::name())
    }
}
impl<Q: Dimension> Dimension for Affinity<Q> {}

impl material::Sealed for Dimensionless {}
impl NonMaterial for Dimensionless {}
impl material::Sealed for Phase {}
impl NonMaterial for Phase {}
impl<U: Sensed> material::Sealed for Reference<U> {}
impl<U: Sensed> NonMaterial for Reference<U> {}
/// A valve's flow is memory: a rate of an amount, never an amount, and no column reads it but its own edge's.
impl material::Sealed for Rate<Water> {}
impl NonMaterial for Rate<Water> {}
/// The heart's work is memory as a rate of energy, the average a reader of it needs, and energy itself never is:
/// ```compile_fail,E0277
/// use ng_contract::*;
/// fn shadow<'b>(scope: &mut FragmentBuilder<'b, Cardiovascular>, domain: Admissible<Energy>) {
///     scope.state::<Energy>("shadow-energy", domain);
/// }
/// ```
/// ```
/// use ng_contract::*;
/// fn work<'b>(scope: &mut FragmentBuilder<'b, Cardiovascular>, domain: Admissible<Rate<Energy>>) {
///     scope.state::<Rate<Energy>>("work", domain);
/// }
/// ```
impl material::Sealed for Rate<Energy> {}
impl NonMaterial for Rate<Energy> {}

macro_rules! sensed {
    ($($dimension:ty),*) => {$(
        impl sensed::Sealed for $dimension {}
        impl Sensed for $dimension {}
    )*};
}
sensed!(Dimensionless, Pressure, Volume, Temperature, Length, Rate<Water>);

/// The unit in which a measure or channel expresses a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CanonicalUnit {
    One,
    MillimetreOfMercury,
    Millilitre,
    Kelvin,
    Metre,
    MolePerSecond,
    Mole,
    PerSecond,
}
impl CanonicalUnit {
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::One => "1",
            Self::MillimetreOfMercury => "mmHg",
            Self::Millilitre => "mL",
            Self::Kelvin => "K",
            Self::Metre => "m",
            Self::MolePerSecond => "mol/s",
            Self::Mole => "mol",
            Self::PerSecond => "1/s",
        }
    }
}

macro_rules! canonical_units {
    ($($(#[$attr:meta])* $dimension:ty => $unit:ident),+ $(,)?) => {
        $($(#[$attr])*
        impl HasUnit for $dimension {
            const UNIT: CanonicalUnit = CanonicalUnit::$unit;
        })+

        impl CanonicalUnit {
            pub(crate) fn for_dimension(name: &str) -> Option<Self> {
                match name {
                    $($(#[$attr])* <$dimension as dimensions::Named>::NAME => Some(<$dimension>::UNIT),)+
                    _ => None,
                }
            }
        }
    };
}
canonical_units!(
    Dimensionless => One,
    Pressure => MillimetreOfMercury,
    Volume => Millilitre,
    Temperature => Kelvin,
    Length => Metre,
    Rate<Water> => MolePerSecond,
    Water => Mole,
    Rate<Dimensionless> => PerSecond,
    #[cfg(test)]
    tests::Fraction => One,
    #[cfg(test)]
    tests::PressureDifference => MillimetreOfMercury,
);

impl<Q: Plain> plain::Sealed for Rate<Q> {}
impl<Q: Plain> Plain for Rate<Q> {}
impl<Q: Plain> plain::Sealed for Concentration<Q> {}
impl<Q: Plain> Plain for Concentration<Q> {}
impl<Q: Plain> plain::Sealed for Conductance<Q> {}
impl<Q: Plain> Plain for Conductance<Q> {}
impl<Q: Plain> plain::Sealed for Affinity<Q> {}
impl<Q: Plain> Plain for Affinity<Q> {}
impl<A: Plain, B: Plain> plain::Sealed for Product<A, B> {}
impl<A: Plain, B: Plain> Plain for Product<A, B> {}
impl<A: Plain, B: Plain> plain::Sealed for Quotient<A, B> {}
impl<A: Plain, B: Plain> Plain for Quotient<A, B> {}

pub(crate) mod identities {
    pub trait Sealed<U> {}
}
/// The pinned table `Kernel::as_dimension` reads. Sealed: a new identity is a contract version, never
/// a cast.
pub trait SameDimension<U>: identities::Sealed<U> {}
macro_rules! same_dimension {
    ($($from:ty => $to:ty;)*) => {$(
        impl identities::Sealed<$to> for $from {}
        impl SameDimension<$to> for $from {}
    )*};
}
same_dimension! {
    Product<Elastance, Volume> => Pressure;
    Quotient<Pressure, Elastance> => Volume;
    Quotient<Pressure, Pressure> => Dimensionless;
    Quotient<Viscosity, Viscosity> => Dimensionless;
    Quotient<Volume, Volume> => Dimensionless;
    Quotient<Pressure, Resistance> => Rate<Water>;
    Product<Resistance, Rate<Water>> => Pressure;
    Quotient<Pressure, Inertance> => Rate<Rate<Water>>;
    Product<Orifice, Product<Rate<Water>, Rate<Water>>> => Pressure;
    Product<Rate<Water>, Dimensionless> => Rate<Water>;
    Product<Pressure, Quotient<Dimensionless, Pressure>> => Dimensionless;
    Product<Pressure, Volume> => Energy;
    Product<Energy, Rate<Dimensionless>> => Rate<Energy>;
    Product<Pressure, Rate<Volume>> => Rate<Energy>;
    Rate<Sodium> => Rate<Chloride>;
    Rate<Potassium> => Rate<Chloride>;
    Quotient<Length, Length> => Dimensionless;
    Quotient<Temperature, Temperature> => Dimensionless;
    Quotient<Rate<Water>, Rate<Water>> => Dimensionless;
    Quotient<Charge, Charge> => Dimensionless;
    Quotient<Concentration<Charge>, Concentration<Charge>> => Dimensionless;
    Quotient<Concentration<Osmoles>, Concentration<Osmoles>> => Dimensionless;
    Quotient<Charge, Volume> => Concentration<Charge>;
    Quotient<Osmoles, Volume> => Concentration<Osmoles>;
}
impl<U: Plain, V: Plain> identities::Sealed<U> for Product<Quotient<U, V>, V> {}
impl<U: Plain, V: Plain> SameDimension<U> for Product<Quotient<U, V>, V> {}
impl<U: Plain, V: Plain> identities::Sealed<V> for Quotient<U, Quotient<U, V>> {}
impl<U: Plain, V: Plain> SameDimension<V> for Quotient<U, Quotient<U, V>> {}
impl<U: Dimension> identities::Sealed<U> for Quotient<U, Dimensionless> {}
impl<U: Dimension> SameDimension<U> for Quotient<U, Dimensionless> {}
impl<Q: Substance> identities::Sealed<Dimensionless> for Quotient<Concentration<Q>, Concentration<Q>> {}
impl<Q: Substance> SameDimension<Dimensionless> for Quotient<Concentration<Q>, Concentration<Q>> {}
impl<Q: Substance> identities::Sealed<Dimensionless> for Quotient<Q, Q> {}
impl<Q: Substance> SameDimension<Dimensionless> for Quotient<Q, Q> {}
impl<Q: Substance> identities::Sealed<Concentration<Q>> for Quotient<Q, Volume> {}
impl<Q: Substance> SameDimension<Concentration<Q>> for Quotient<Q, Volume> {}
impl<P: Substance, Q: Substance> identities::Sealed<Rate<Q>> for Product<Rate<P>, Quotient<Q, P>> {}
impl<P: Substance, Q: Substance> SameDimension<Rate<Q>> for Product<Rate<P>, Quotient<Q, P>> {}
impl<Q: Substance> identities::Sealed<Rate<Q>> for Quotient<Rate<Volume>, Quotient<Volume, Q>> {}
impl<Q: Substance> SameDimension<Rate<Q>> for Quotient<Rate<Volume>, Quotient<Volume, Q>> {}
impl<Q: Substance> identities::Sealed<Rate<Q>> for Product<Affinity<Q>, Product<Q, Q>> {}
impl<Q: Substance> SameDimension<Rate<Q>> for Product<Affinity<Q>, Product<Q, Q>> {}
impl<Q: Substance> identities::Sealed<Rate<Q>>
    for Product<Affinity<Concentration<Q>>, Product<Concentration<Q>, Q>>
{
}
impl<Q: Substance> SameDimension<Rate<Q>>
    for Product<Affinity<Concentration<Q>>, Product<Concentration<Q>, Q>>
{
}
impl<U: Sensed> identities::Sealed<Dimensionless> for Quotient<Deviation<U>, Deviation<U>> {}
impl<U: Sensed> SameDimension<Dimensionless> for Quotient<Deviation<U>, Deviation<U>> {}
impl<U: Sensed> identities::Sealed<Rate<Reference<U>>> for Product<Deviation<U>, Rate<Dimensionless>> {}
impl<U: Sensed> SameDimension<Rate<Reference<U>>> for Product<Deviation<U>, Rate<Dimensionless>> {}

pub(crate) fn dimension<U: Dimension>() -> String {
    U::name()
}

/// A finite value of dimension `U` in its canonical unit.
/// Sensed values use 1 for dimensionless quantities, mmHg for pressure, mL for volume, K for absolute
/// temperature, m for length and mol/s for the rate of water. Water amounts use mol and dimensionless
/// rates, including heart rate, use 1/s.
pub struct Measure<U> {
    value: f64,
    unit: PhantomData<U>,
}
impl<U: HasUnit> Measure<U> {
    /// The unit shared by a typed measure and a channel that reads its dimension.
    /// ```compile_fail,E0599
    /// use ng_contract::{Measure, Rate, Sodium};
    /// let _ = Measure::<Rate<Sodium>>::UNIT;
    /// ```
    /// ```
    /// use ng_contract::{CanonicalUnit, Measure, Pressure};
    /// assert_eq!(Measure::<Pressure>::UNIT, CanonicalUnit::MillimetreOfMercury);
    /// ```
    pub const UNIT: CanonicalUnit = U::UNIT;
}
impl<U> Measure<U> {
    pub fn new(canonical: f64) -> Result<Self, AdmissionError> {
        if !canonical.is_finite() {
            return Err(AdmissionError::NonFinite);
        }
        // Adding +0.0 turns -0.0 into +0.0, so equal values have equal bits in a digest.
        Ok(Self {
            value: canonical + 0.0,
            unit: PhantomData,
        })
    }
    pub(crate) fn bits(&self) -> u64 {
        self.value.to_bits()
    }
    pub(crate) fn value(&self) -> f64 {
        self.value
    }
}

/// The relative part of the certificate's closure floor: a window's balance may miss by this share of the gross it
/// exchanges. Admission holds charge's net flow over the cycle to the same share.
pub const CLOSURE_RELATIVE: Measure<Dimensionless> = Measure {
    value: 1e-12,
    unit: PhantomData,
};

/// Where a value is mathematically admissible. A trial that leaves it is refused, while a
/// `ValidityRange`, where a law is trusted, only reports.
pub struct Admissible<U> {
    set: AdmissibleSet,
    unit: PhantomData<U>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AdmissibleSet {
    Finite,
    Nonnegative,
    Positive,
    UnitInterval,
}
impl<U> Admissible<U> {
    fn of(set: AdmissibleSet) -> Self {
        Self {
            set,
            unit: PhantomData,
        }
    }
    pub fn finite() -> Self {
        Self::of(AdmissibleSet::Finite)
    }
    pub fn nonnegative() -> Self {
        Self::of(AdmissibleSet::Nonnegative)
    }
    pub fn positive() -> Self {
        Self::of(AdmissibleSet::Positive)
    }
    pub fn unit_interval() -> Self {
        Self::of(AdmissibleSet::UnitInterval)
    }
    pub(crate) fn set(&self) -> AdmissibleSet {
        self.set
    }
}

/// Where a law's form is trusted, with its basis. A state outside it still publishes, and the step
/// records the excursion.
pub struct ValidityRange<U> {
    lower: Measure<U>,
    upper: Measure<U>,
    basis: Basis,
}
impl<U> ValidityRange<U> {
    /// Refuses a lower bound above the upper bound.
    pub fn new(lower: Measure<U>, upper: Measure<U>, basis: Basis) -> Result<Self, AdmissionError> {
        if lower.value() > upper.value() {
            return Err(AdmissionError::ReversedValidityRange);
        }
        Ok(Self { lower, upper, basis })
    }
    pub(crate) fn parts(&self) -> (u64, u64, Basis) {
        (self.lower.bits(), self.upper.bits(), self.basis)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AnatomyBuilder, ChannelSpec, Position, RateBand, RateClass, Schema, TissueSite, assemble};
    use core::num::NonZeroU64;

    pub(super) enum Fraction {}
    pub(super) enum PressureDifference {}
    named!(
        Fraction = "synthetic fraction",
        PressureDifference = "synthetic pressure difference"
    );

    #[test]
    fn distinct_dimensions_can_share_one_unit() {
        assert_eq!(Measure::<Fraction>::UNIT, Measure::<Dimensionless>::UNIT);
        let name = dimension::<Fraction>();
        assert_ne!(name, dimension::<Dimensionless>());
        assert_eq!(CanonicalUnit::for_dimension(&name), Some(CanonicalUnit::One));
    }

    #[test]
    fn a_shared_unit_does_not_make_another_dimensions_error_admissible() -> Result<(), AdmissionError> {
        let zero = || Measure::new(0.0);
        let mut anatomy = AnatomyBuilder::new();
        anatomy.site::<TissueSite>("body", Position::new(zero()?, zero()?, zero()?));
        let body = assemble(Schema::new(anatomy.finish()?)?, |mut assembly| {
            let (mut laws, _) = assembly.nervous()?.parts();
            let slot = laws.algebraic::<PressureDifference>("difference", Admissible::finite());
            let class = RateClass::new(RateBand::Reflex, 1)?;
            let residual = laws.kernel(|mut k| {
                let difference = k.algebraic(&slot);
                k.finish(difference, laws.every_mode(), class)
            });
            laws.residual(&slot, residual);
            assembly.add(laws.finish());
            assembly.compile()
        })?;
        let [row] = body.rows() else {
            panic!("one pressure difference")
        };
        let spec = || ChannelSpec::new("synthetic gauge", row.kind());
        let lens = body.lens(
            vec![spec().erring(Measure::<PressureDifference>::new(2.0)?)],
            NonZeroU64::MIN,
        )?;
        assert_eq!(lens.channels()[0].unit(), Some(Measure::<Pressure>::UNIT));
        let wrong = spec().erring(Measure::<Pressure>::new(2.0)?);
        assert_eq!(
            body.lens(vec![wrong], NonZeroU64::MIN).err(),
            Some(AdmissionError::ChannelDimension { row: row.kind() })
        );
        Ok(())
    }
}
