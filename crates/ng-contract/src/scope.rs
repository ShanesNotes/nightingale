use crate::anatomy::Class;
use crate::compile::compile;
use crate::identity::{Canonical, Seal};
use crate::law::{Brand, Family, FragmentData, Over, SiteField};
use crate::{
    AdmissionError, Anatomy, Blood, BloodChemistry, Boundary, BoundaryRoute, CapillaryBed, Cardiovascular,
    CompiledBody, Dimensionless, EdgeRoute, EnclosedSpace, Endocrine, Energy, FilterEdge, Fluids, Fragment,
    FragmentBuilder, Gastrointestinal, HeatRoute, Hematology, Hepatic, Immune, Junction, LawName, LymphEdge,
    Makeup, Measure, Metabolism, Musculoskeletal, Nervous, Output, OutsideSlice, Owner, Pair, PartialVolume,
    Passage, PerSite, Pressure, PureKernel, Quotient, Rate, ReadPort, Receptor, ReclaimEdge, Renal,
    Respiratory, SiteId, SiteRoute, SiteSet, Sites, Species, Substance, TubuleEdge, Urinary, ValveEdge, Wall,
    Water,
};
use core::marker::PhantomData;

mod blood_chemistry;
mod cargo;
mod endocrine;
mod gastrointestinal;
mod hematology;
mod hepatic;
mod immune;
mod metabolism;
mod musculoskeletal;
mod outside;
mod processes;
mod respiratory;
pub use blood_chemistry::{
    Acidity, Bicarbonate, BloodChemistryPorts, CarbonDioxidePartialPressure, OxygenPartialPressure,
    OxygenSaturation, Speciation, SpeciationOutputs,
};
pub use cargo::*;
pub use endocrine::EndocrinePorts;
pub use gastrointestinal::GastrointestinalPorts;
pub use hematology::HematologyPorts;
pub use hepatic::HepaticPorts;
pub use immune::ImmunePorts;
pub use metabolism::{BedPumpWork, MetabolismPorts, SkinSweatEffect, StoreTemperatures, TissueTemperatures};
pub use musculoskeletal::MusculoskeletalPorts;
pub use processes::*;
pub use respiratory::RespiratoryPorts;

pub(crate) const ENCLOSURE_PRESSURE: &str = "enclosure_pressure";
pub(crate) const CORE_TEMPERATURE: &str = "core_temperature";
/// Every other tissue heat store's temperature, MT's own row at the store's site.
pub(crate) const TISSUE_TEMPERATURE: &str = "tissue_temperature";
pub(crate) const BLOOD_PRESSURE: &str = "blood pressure";
pub(crate) const PAID_PUMP_WORK: &str = "paid pump work";
pub(crate) const BINARY64_EXACT: i64 = 1 << 53;

/// The anatomy and the composition data laws never see: which species live in which spaces, where a route crosses
/// the boundary, the partial-volume coefficient, each fuel's energy content, the bed that pays each named work and the
/// spaces this body leaves out.
pub struct Schema {
    pub(crate) anatomy: Anatomy,
    pub(crate) carried: Vec<(Sites, Space, Species)>,
    pub(crate) placed: Vec<PoolRef>,
    pub(crate) boundaries: Vec<RouteBoundary>,
    pub(crate) partial_volume: Option<Measure<PartialVolume<Water>>>,
    pub(crate) left_out: Vec<(Space, &'static str)>,
    pub(crate) energy: Vec<(Species, i64)>,
    pub(crate) payers: Vec<(Work, SiteId)>,
    pub(crate) pumps_paid: bool,
}

/// Work into an elastic or heat store that a bed's heat pays once the schema names that payment, and the receipt
/// `chemical energy` pays otherwise for the heart and the walls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Work {
    Stroke,
    Walls,
    Pumps,
}
#[derive(Clone, Copy)]
pub(crate) struct RouteBoundary {
    pub(crate) name: &'static str,
    pub(crate) direction: BoundaryDirection,
    pub(crate) pool: PoolRef,
    pub(crate) drains: bool,
    pub(crate) owner: Option<&'static str>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundaryDirection {
    IntoBody,
    OutOfBody,
}
impl Schema {
    /// Water lives in every watery space of every site; anything else lives where `carry` or `pool` puts it.
    pub fn new(anatomy: Anatomy) -> Result<Self, AdmissionError> {
        Ok(Self {
            anatomy,
            carried: Vec::new(),
            placed: Vec::new(),
            boundaries: Vec::new(),
            partial_volume: None,
            left_out: Vec::new(),
            energy: Vec::new(),
            payers: Vec::new(),
            pumps_paid: false,
        })
    }

    /// Names the capillary bed whose heat pays `work`. Refuses `Work::Pumps` (each bed pays its own pumps through
    /// `pay_pumps`), a site the map does not hold, a site that is no bed, and a work already paid, by this bed or
    /// another.
    pub fn pay_work(&mut self, work: Work, bed: SiteId) -> Result<(), AdmissionError> {
        if work == Work::Pumps {
            return Err(AdmissionError::PerBedWorkTakesNoBed { work });
        }
        if !self.anatomy.sites().any(|known| known == bed) {
            return Err(AdmissionError::SiteOffTheMap { site: bed });
        }
        if bed.class() != Class::CapillaryBed {
            return Err(AdmissionError::PayerNotABed { site: bed });
        }
        match self.payers.binary_search_by_key(&work, |known| known.0) {
            Ok(_) => Err(AdmissionError::WorkPaidTwice { work }),
            Err(at) => {
                self.payers.insert(at, (work, bed));
                Ok(())
            }
        }
    }

    /// Declares that each capillary bed's heat pays its own cells' pumps into the core thermal store. Refuses a second
    /// call.
    pub fn pay_pumps(&mut self) -> Result<(), AdmissionError> {
        if self.pumps_paid {
            return Err(AdmissionError::WorkPaidTwice { work: Work::Pumps });
        }
        self.pumps_paid = true;
        Ok(())
    }

    /// `Q` lives in this space of every site of a set, so blood and urine can hold different things in a lumen.
    pub fn carry<Q: Substance, C: SiteSet>(&mut self, space: Space) {
        self.carried.push((C::SET, space, Q::SPECIES));
    }

    /// `Q` lives in this space of one site, the composition data that says which junction holds which receptor.
    /// Refuses a site the map does not hold and a space the site's class does not have.
    pub fn pool<Q: Substance>(&mut self, site: SiteId, space: Space) -> Result<(), AdmissionError> {
        if !self.anatomy.sites().any(|known| known == site) {
            return Err(AdmissionError::SiteOffTheMap { site });
        }
        if !Space::of(site.class()).contains(&space) {
            return Err(AdmissionError::SpaceOfAnotherClass { site, space });
        }
        self.placed.push(PoolRef {
            site,
            space,
            species: Q::SPECIES,
        });
        Ok(())
    }

    fn named(&mut self, boundary: RouteBoundary) -> Result<(), AdmissionError> {
        let name = boundary.name;
        match self.boundaries.binary_search_by_key(&name, |known| known.name) {
            Ok(_) => Err(AdmissionError::BoundaryNamedTwice { name }),
            Err(at) => {
                self.boundaries.insert(at, boundary);
                Ok(())
            }
        }
    }

    /// Names where `Q` crosses the boundary: composition data may name a site, a law never does. Its law is owed
    /// whether or not a boundary scope is issued. Refuses a name declared twice.
    pub fn boundary<Q: Substance>(
        &mut self,
        name: &'static str,
        direction: BoundaryDirection,
        site: SiteId,
        space: Space,
    ) -> Result<(), AdmissionError> {
        let species = Q::SPECIES;
        let pool = PoolRef { site, space, species };
        let drains = false;
        self.named(RouteBoundary {
            name,
            direction,
            pool,
            drains,
            owner: None,
        })
    }

    /// Names a way out of the body for a space's water and everything in it, such as the urine. Its law sets the water
    /// rate, a row, and it carries every species the pool holds, so no list of them exists to keep in step.
    pub fn drain(&mut self, name: &'static str, site: SiteId, space: Space) -> Result<(), AdmissionError> {
        let species = Species::Water;
        let pool = PoolRef { site, space, species };
        self.named(RouteBoundary {
            name,
            direction: BoundaryDirection::OutOfBody,
            pool,
            drains: true,
            owner: None,
        })
    }

    /// Places one card's boundary process at a pool. Refuses a name declared twice.
    pub fn process<P: BoundaryProcess>(&mut self, site: SiteId, space: Space) -> Result<(), AdmissionError> {
        let species = <P::Quantity as Substance>::SPECIES;
        self.named(RouteBoundary {
            name: P::NAME,
            direction: P::DIRECTION,
            pool: PoolRef { site, space, species },
            drains: P::DRAINS,
            owner: Some(<P::Card as Owner>::CARD),
        })
    }

    /// The volume per amount of water, a fixed structural coefficient `Kernel::volume` reads. Refuses
    /// a coefficient that is not positive, and a second one that differs from the first.
    pub fn partial_volume(
        &mut self,
        coefficient: Measure<PartialVolume<Water>>,
    ) -> Result<(), AdmissionError> {
        if coefficient.value() <= 0.0 {
            return Err(AdmissionError::NonPositivePartialVolume);
        }
        if self
            .partial_volume
            .as_ref()
            .is_some_and(|held| held.bits() != coefficient.bits())
        {
            return Err(AdmissionError::PartialVolumeTwice);
        }
        self.partial_volume = Some(coefficient);
        Ok(())
    }

    /// What one unit of fuel `Q` holds in energy, measured against carbon dioxide, water and nitrogen gas. It is
    /// composition data, as water's partial volume is, so a synthetic body states a synthetic content and a
    /// reviewed body a cited one.
    /// Refuses a species that is no fuel, a content that is no whole number of energy units from 1 to 2^53, and a
    /// second content that differs from the first.
    pub fn energy_content<Q: Substance>(
        &mut self,
        content: Measure<Quotient<Energy, Q>>,
    ) -> Result<(), AdmissionError> {
        let species = Q::SPECIES;
        let refused = AdmissionError::EnergyContent { species };
        let value = content.value();
        let whole = value as i64;
        let fuel = matches!(species.makeup(), Makeup::Atoms { fuel: true, .. });
        if !fuel || !(1..=BINARY64_EXACT).contains(&whole) || (whole as f64).to_bits() != value.to_bits() {
            return Err(refused);
        }
        match self.energy.binary_search_by_key(&species, |known| known.0) {
            Ok(at) if self.energy[at].1 != whole => Err(refused),
            Ok(_) => Ok(()),
            Err(at) => {
                self.energy.insert(at, (species, whole));
                Ok(())
            }
        }
    }

    /// States that this body does not model the space, and why: its pools are not amount rows, and a
    /// law that moves or reads one is refused. Every other pool is an amount some transfer must move.
    pub fn leave_out(&mut self, space: Space, reason: &'static str) {
        self.left_out.push((space, reason));
    }

    /// Every pool in key order: by site, then space, then species.
    pub fn pools(&self) -> impl Iterator<Item = (SiteId, Space, Species)> + '_ {
        let sites = self.anatomy.sites();
        let classed = sites.flat_map(|site| {
            let spaces = Space::of(site.class()).iter();
            spaces.flat_map(move |&space| {
                let water = space.holds_water().then_some(Species::Water);
                let more = (self.carried.iter())
                    .filter(move |carried| {
                        carried.1 == space && self.anatomy.in_set(carried.0).contains(&site)
                    })
                    .map(|carried| carried.2);
                water
                    .into_iter()
                    .chain(more)
                    .map(move |species| (site, space, species))
            })
        });
        let named = self
            .placed
            .iter()
            .map(|pool| (pool.site, pool.space, pool.species));
        let mut pools: Vec<(SiteId, Space, Species)> = classed.chain(named).collect();
        pools.sort_unstable();
        pools.dedup();
        pools.into_iter()
    }
}
impl Seal for Schema {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            anatomy,
            carried,
            placed,
            boundaries,
            partial_volume,
            left_out,
            energy,
            payers,
            pumps_paid,
        } = self;
        anatomy.digest().seal(out);
        let mut pools: Vec<(SiteId, Space, Species)> = self.pools().collect();
        pools.sort_unstable();
        let _ = (carried, placed);
        out.length(pools.len());
        for (site, space, species) in pools {
            site.seal(out);
            out.number(space as u64);
            out.number(species as u64);
        }
        out.length(boundaries.len());
        for RouteBoundary {
            name,
            direction,
            pool: PoolRef { site, space, species },
            drains,
            owner,
        } in boundaries
        {
            out.text(name);
            out.number(*direction as u64);
            site.seal(out);
            out.number(*space as u64);
            out.number(*species as u64);
            out.number(u64::from(*drains));
            if let Some(card) = owner {
                out.number(u64::MAX);
                out.text(card);
            }
        }
        partial_volume.as_ref().map(Measure::bits).seal(out);
        let mut left_out = left_out.clone();
        left_out.sort_unstable();
        left_out.dedup();
        out.length(left_out.len());
        for (space, reason) in left_out {
            out.number(space as u64);
            out.text(reason);
        }
        // Only a body that states a content writes these, after a tag no row count equals, so no other body's
        // bytes move.
        if !energy.is_empty() {
            out.number(u64::MAX);
            out.length(energy.len());
            for &(species, content) in energy {
                out.number(species as u64);
                out.number(content as u64);
            }
        }
        // Written only when a payer is named, so no other body's bytes move, after a tag that neither a row count nor
        // the energy tag equals.
        if !payers.is_empty() {
            out.number(u64::MAX - 1);
            out.length(payers.len());
            for &(work, bed) in payers {
                out.number(work as u64);
                bed.seal(out);
            }
        }
        // Written only when pumps are bed-paid, after a tag distinct from row counts, energy and payers, so no unpaid
        // schema's bytes move.
        if *pumps_paid {
            out.number(u64::MAX - 2);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct PoolRef {
    pub(crate) site: SiteId,
    pub(crate) space: Space,
    pub(crate) species: Species,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Space {
    Plasma,
    Interstitium,
    Cells,
    Lumen,
    Fluid,
    Vesicle,
    Cleft,
    /// Ligand held on its receptors, at a junction, a bed or a vessel segment.
    Bound,
    /// The mechanical energy held in stretched walls: one store, on the tissue site that stands for the body.
    Elastic,
    /// Heat: one store on the same site, and a bed's own where a reaction there releases energy.
    Thermal,
    /// Gas with no water of its own. Every capillary bed and every tissue site has one, and a schema pools gas in it
    /// where gas sits: a lung bed's alveolar gas, or an airway site's, which is a tissue site for the reason
    /// `Network::Airway` gives. The gas law sets its volume, so no law reads it from water.
    Gas,
}
impl Space {
    fn of(class: Class) -> &'static [Space] {
        match class {
            Class::CapillaryBed => &[
                Space::Plasma,
                Space::Interstitium,
                Space::Cells,
                Space::Bound,
                Space::Thermal,
                Space::Gas,
            ],
            Class::VesselSegment => &[Space::Lumen, Space::Bound],
            Class::EnclosedSpace => &[Space::Fluid],
            Class::Junction => &[Space::Vesicle, Space::Cleft, Space::Bound],
            Class::TissueSite => &[Space::Elastic, Space::Thermal, Space::Gas],
            Class::NerveSegment => &[],
        }
    }
    pub(crate) const fn holds_water(self) -> bool {
        matches!(
            self,
            Space::Plasma | Space::Interstitium | Space::Cells | Space::Lumen | Space::Fluid
        )
    }
}

pub struct Assembly<'b> {
    schema: Schema,
    issued: Vec<&'static str>,
    held: Vec<HeldCard>,
    fragments: Vec<FragmentData>,
    brand: Brand<'b>,
}
impl<'b> Assembly<'b> {
    fn issue<O: Owner>(&mut self) -> Result<FragmentBuilder<'b, O>, AdmissionError> {
        if self.issued.contains(&O::CARD) {
            return Err(AdmissionError::ScopeIssuedTwice { owner: O::CARD });
        }
        self.issued.push(O::CARD);
        Ok(FragmentBuilder::new())
    }
    pub fn cardiovascular(&mut self) -> Result<CardiovascularScope<'b>, AdmissionError> {
        Ok(CardiovascularScope {
            laws: self.issue()?,
            ports: CardiovascularPorts { brand: PhantomData },
        })
    }
    pub fn fluids(&mut self) -> Result<FluidsScope<'b>, AdmissionError> {
        Ok(FluidsScope {
            laws: self.issue()?,
            ports: FluidsPorts {
                extravascular_pressure: ReadPort::extravascular(),
                brand: PhantomData,
            },
        })
    }
    fn boundary_names(&self, offered: impl Fn(&RouteBoundary) -> bool) -> Vec<(&'static str, Species)> {
        (self.schema.boundaries.iter())
            .filter(|boundary| offered(boundary))
            .map(|boundary| (boundary.name, boundary.pool.species))
            .collect()
    }
    pub fn renal(&mut self) -> Result<RenalScope<'b>, AdmissionError> {
        Ok(RenalScope {
            laws: self.issue()?,
            ports: RenalPorts {
                processes: self.processes_of::<Renal>(&[]),
                brand: PhantomData,
            },
        })
    }
    pub fn receptor(&mut self) -> Result<ReceptorScope<'b>, AdmissionError> {
        Ok(ReceptorScope {
            laws: self.issue()?,
            ports: ReceptorPorts { brand: PhantomData },
        })
    }
    pub fn boundary(&mut self) -> Result<BoundaryScope<'b>, AdmissionError> {
        Ok(BoundaryScope {
            laws: self.issue()?,
            ports: BoundaryPorts {
                names: self.boundary_names(|known| known.owner.is_none()),
                brand: PhantomData,
            },
        })
    }
    /// Refuses a route the schema does not name, one another card declared, and another card's boundary process.
    pub fn hold<S: OutsideSlice>(
        &mut self,
        declaration: HeldDeclaration<S>,
    ) -> Result<HeldScope<'b, S>, AdmissionError> {
        let names = self.boundary_names(|_| true);
        let HeldDeclaration {
            mut supplies,
            mut holds,
            mut pools,
            validity,
            card: _,
        } = declaration;
        supplies.sort_unstable();
        supplies.dedup();
        holds.sort_unstable();
        holds.dedup();
        pools.sort_unstable();
        pools.dedup();
        for &name in &supplies {
            if !names.iter().any(|known| known.0 == name) {
                return Err(AdmissionError::UnknownBoundary { name });
            }
            if self.held.iter().any(|held| held.supplies.contains(&name)) {
                return Err(AdmissionError::BoundaryNamedTwice { name });
            }
            if (self.schema.boundaries.iter())
                .any(|known| known.name == name && known.owner.is_some_and(|card| card != S::CARD))
            {
                return Err(AdmissionError::BoundaryNamedTwice { name });
            }
        }
        let offered = self.boundary_names(|known| known.owner.is_none() || supplies.contains(&known.name));
        let laws = self.issue_outside::<S>()?;
        self.held.push(HeldCard {
            card: S::CARD,
            supplies,
            holds,
            pools,
            validity,
        });
        Ok(HeldScope {
            laws,
            ports: HeldPorts {
                enclosure_pressure: Output::named(ENCLOSURE_PRESSURE),
                names: offered,
                brand: PhantomData,
            },
        })
    }
    pub fn nervous(&mut self) -> Result<NervousScope<'b>, AdmissionError> {
        Ok(NervousScope {
            laws: self.issue()?,
            ports: NervousPorts { brand: PhantomData },
        })
    }
    pub fn add<O: Owner>(&mut self, fragment: Fragment<'b, O>) {
        self.fragments.push(fragment.data);
    }
    /// Checks the schema and every fragment into one hashed body. A scope issued here whose fragment
    /// was never added is refused, so dropping a builder never drops what it owed.
    pub fn compile(self) -> Result<CompiledBody, AdmissionError> {
        let readers = &crate::catalog::SPECIATION_READERS;
        compile(self.schema, self.issued, self.held, self.fragments, readers)
    }
    #[cfg(test)]
    pub(crate) fn compile_reading(
        self,
        readers: &[crate::catalog::SpeciationReader],
    ) -> Result<CompiledBody, AdmissionError> {
        compile(self.schema, self.issued, self.held, self.fragments, readers)
    }
}

/// Runs `declare` on a fresh assembly of `schema`. The assembly's brand ends with the closure.
pub fn assemble(
    schema: Schema,
    declare: impl for<'b> FnOnce(Assembly<'b>) -> Result<CompiledBody, AdmissionError>,
) -> Result<CompiledBody, AdmissionError> {
    declare(Assembly {
        schema,
        issued: Vec::new(),
        held: Vec::new(),
        fragments: Vec::new(),
        brand: PhantomData,
    })
}

macro_rules! scope {
    ($scope:ident, $owner:ident, $ports:ident) => {
        /// Issued once per assembly.
        pub struct $scope<'b> {
            laws: FragmentBuilder<'b, $owner>,
            ports: $ports<'b>,
        }
        impl<'b> $scope<'b> {
            pub fn parts(self) -> (FragmentBuilder<'b, $owner>, $ports<'b>) {
                (self.laws, self.ports)
            }
        }
    };
}
scope!(BoundaryScope, Boundary, BoundaryPorts);
scope!(CardiovascularScope, Cardiovascular, CardiovascularPorts);
scope!(FluidsScope, Fluids, FluidsPorts);
scope!(NervousScope, Nervous, NervousPorts);
scope!(RenalScope, Renal, RenalPorts);
scope!(ReceptorScope, Receptor, ReceptorPorts);
scope!(RespiratoryScope, Respiratory, RespiratoryPorts);
scope!(HepaticScope, Hepatic, HepaticPorts);
scope!(GastrointestinalScope, Gastrointestinal, GastrointestinalPorts);
scope!(EndocrineScope, Endocrine, EndocrinePorts);
scope!(BloodChemistryScope, BloodChemistry, BloodChemistryPorts);
scope!(HematologyScope, Hematology, HematologyPorts);
scope!(ImmuneScope, Immune, ImmunePorts);
scope!(MetabolismScope, Metabolism, MetabolismPorts);
scope!(MusculoskeletalScope, Musculoskeletal, MusculoskeletalPorts);

fn named_route<'b, Q: Substance, O>(
    names: &[(&'static str, Species)],
    name: &'static str,
) -> Result<BoundaryRoute<'b, Q, O>, AdmissionError> {
    match names.iter().find(|known| known.0 == name) {
        Some(known) if known.1 == Q::SPECIES => Ok(BoundaryRoute::named(name)),
        _ => Err(AdmissionError::UnknownBoundary { name }),
    }
}
fn process_route<'b, P: BoundaryProcess>(
    processes: &[&'static str],
) -> Result<BoundaryRoute<'b, P::Quantity, P::Card>, AdmissionError> {
    if processes.contains(&P::NAME) {
        Ok(BoundaryRoute::named(P::NAME))
    } else {
        Err(AdmissionError::UnknownBoundary { name: P::NAME })
    }
}
fn effect<'b, O, C: SiteSet, Q: Substance>() -> ReadPort<'b, O, PerSite<C, Dimensionless>> {
    ReadPort::field(LawName {
        owner: Receptor::CARD,
        local: Q::SPECIES.names()[4],
    })
}

pub struct BoundaryPorts<'b> {
    names: Vec<(&'static str, Species)>,
    brand: Brand<'b>,
}
impl<'b> BoundaryPorts<'b> {
    /// The schema boundary's pair and drive. Refuses a name the schema does not declare for `Q`, and a card's boundary
    /// process.
    pub fn route<Q: Substance>(&self, name: &'static str) -> Result<BoundaryRoute<'b, Q>, AdmissionError> {
        named_route(&self.names, name)
    }
}
pub struct CardiovascularPorts<'b> {
    brand: Brand<'b>,
}
impl<'b> CardiovascularPorts<'b> {
    /// Records a law owed for every plain vascular edge but the liver bed's own before returning the route, so
    /// dropping the route never drops what the fragment owes.
    pub fn circulation(
        &self,
        laws: &mut FragmentBuilder<'b, Cardiovascular>,
    ) -> EdgeRoute<'b, Cardiovascular, Water> {
        laws.request(Family::Circulation);
        EdgeRoute::requested(Family::Circulation)
    }
    /// Every valved edge. Its flow is memory, owed here with its route.
    pub fn valves(
        &self,
        laws: &mut FragmentBuilder<'b, Cardiovascular>,
    ) -> EdgeRoute<'b, Cardiovascular, Water, ValveEdge> {
        laws.request(Family::Valves);
        laws.owe_flow_memory(Family::Valves);
        EdgeRoute::requested(Family::Valves)
    }
    /// The pressure row of every blood site and the read of it.
    pub fn blood_pressure(
        &self,
        laws: &mut FragmentBuilder<'b, Cardiovascular>,
    ) -> SiteField<'b, Cardiovascular, Blood, Pressure> {
        laws.site_field(BLOOD_PRESSURE, crate::Admissible::finite())
    }
    /// What each blood site feels from outside: its enclosure's pressure, or zero gauge.
    pub fn extravascular_pressure(&self) -> ReadPort<'b, Cardiovascular, PerSite<Blood, Pressure>> {
        ReadPort::extravascular()
    }
    pub fn amount<Q: Substance>(&self) -> ReadPort<'b, Cardiovascular, PerSite<Blood, Q>> {
        ReadPort::pool(Q::SPECIES)
    }
    /// A receptor's effect at its junction, the only way a transmitter changes a CV law.
    pub fn effect<Q: Substance>(&self) -> ReadPort<'b, Cardiovascular, PerSite<Junction, Dimensionless>> {
        effect::<_, _, Q>()
    }
    /// Work into the elastic store at each blood site. The far end is the heat of the bed `Schema::pay_work` names for
    /// `Work::Stroke`, or else a receipt: the chemical energy MT stands behind.
    pub fn stroke_work(
        &self,
        laws: &mut FragmentBuilder<'b, Cardiovascular>,
    ) -> SiteRoute<'b, Cardiovascular, Blood, Energy> {
        laws.request(Family::StrokeWork);
        SiteRoute::requested(Family::StrokeWork)
    }
    /// Work into the elastic store along each vascular edge as blood falls, out of it as blood climbs. The far end is a
    /// receipt: the store holds no potential of its own, so a posture moves nothing at its instant.
    pub fn gravity_work(
        &self,
        laws: &mut FragmentBuilder<'b, Cardiovascular>,
    ) -> EdgeRoute<'b, Cardiovascular, Energy> {
        laws.request(Family::GravityWork);
        EdgeRoute::requested(Family::GravityWork)
    }
    /// Work into the elastic store past what the heart and gravity pay. The far end is the heat of the bed
    /// `Schema::pay_work` names for `Work::Walls`, or else the chemical energy MT stands behind.
    pub fn wall_work(
        &self,
        laws: &mut FragmentBuilder<'b, Cardiovascular>,
    ) -> Pair<'b, Cardiovascular, Energy> {
        laws.request(Family::WallWork);
        Pair::serving(crate::law::Obligation::Family(Family::WallWork))
    }
    /// The elastic store to the thermal store: one transfer.
    pub fn dissipation(
        &self,
        laws: &mut FragmentBuilder<'b, Cardiovascular>,
    ) -> Pair<'b, Cardiovascular, Energy> {
        laws.request(Family::Dissipation);
        Pair::serving(crate::law::Obligation::Family(Family::Dissipation))
    }
    /// Heat blood carries from the core store to the nearest tissue heat store above a bed, at that bed, so the law
    /// reads the bed's own flow. The request owes its law whether or not the carriage is posted.
    pub fn heat_carried(&self, laws: &mut FragmentBuilder<'b, Cardiovascular>) -> BloodCarriage<'b> {
        let family = Family::Heat(HeatRoute::CarriedByBlood);
        laws.request(family);
        BloodCarriage {
            route: SiteRoute::requested(family),
        }
    }
}
/// Blood's carriage of heat at each bed with a store of its own: one paired column from the core store to that store.
/// It posts a rate and reads no amount.
/// ```compile_fail,E0599
/// use ng_contract::*;
/// fn wrong(carriage: &BloodCarriage<'_>) {
///     let _ = carriage.to_amount::<Energy>();
/// }
/// ```
pub struct BloodCarriage<'b> {
    route: SiteRoute<'b, Cardiovascular, CapillaryBed, Energy>,
}
impl<'b> BloodCarriage<'b> {
    /// Posts the carriage law: CV's energy rate at each bed, positive from the core store into the bed's store.
    /// ```
    /// use ng_contract::*;
    /// fn post<'b>(
    ///     carriage: &BloodCarriage<'b>,
    ///     cv: &mut FragmentBuilder<'b, Cardiovascular>,
    ///     rate: PureKernel<'b, Cardiovascular, Rate<Energy>, CapillaryBed>,
    /// ) {
    ///     carriage.post(cv, rate);
    /// }
    /// ```
    /// The rate is a bed's, in energy, from CV.
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn wrong<'b>(
    ///     carriage: &BloodCarriage<'b>,
    ///     cv: &mut FragmentBuilder<'b, Cardiovascular>,
    ///     rate: PureKernel<'b, Cardiovascular, Rate<Energy>, VascularEdge>,
    /// ) {
    ///     carriage.post(cv, rate);
    /// }
    /// ```
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn wrong<'b>(
    ///     carriage: &BloodCarriage<'b>,
    ///     cv: &mut FragmentBuilder<'b, Cardiovascular>,
    ///     rate: PureKernel<'b, Cardiovascular, Rate<Water>, CapillaryBed>,
    /// ) {
    ///     carriage.post(cv, rate);
    /// }
    /// ```
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn wrong<'b>(
    ///     carriage: &BloodCarriage<'b>,
    ///     cv: &mut FragmentBuilder<'b, Cardiovascular>,
    ///     rate: PureKernel<'b, Metabolism, Rate<Energy>, CapillaryBed>,
    /// ) {
    ///     carriage.post(cv, rate);
    /// }
    /// ```
    pub fn post(
        &self,
        cv: &mut FragmentBuilder<'b, Cardiovascular>,
        rate: PureKernel<'b, Cardiovascular, Rate<Energy>, CapillaryBed>,
    ) {
        cv.transfer_at(&self.route, rate);
    }
}
pub struct FluidsPorts<'b> {
    /// Each bed's pressure from outside: its enclosure's, or zero gauge for a bed nothing encloses.
    pub extravascular_pressure: ReadPort<'b, Fluids, PerSite<CapillaryBed, Pressure>>,
    brand: Brand<'b>,
}
impl<'b> FluidsPorts<'b> {
    /// Records a law owed for every capillary bed before returning the route.
    pub fn starling(
        &self,
        laws: &mut FragmentBuilder<'b, Fluids>,
    ) -> SiteRoute<'b, Fluids, CapillaryBed, Water> {
        laws.request(Family::Starling);
        SiteRoute::requested(Family::Starling)
    }
    /// `Q` across the wall of every capillary bed, apart from what the water carries.
    pub fn exchange<Q: Substance>(
        &self,
        laws: &mut FragmentBuilder<'b, Fluids>,
    ) -> SiteRoute<'b, Fluids, CapillaryBed, Q> {
        let family = Family::Exchange(Q::SPECIES);
        laws.request(family);
        SiteRoute::requested(family)
    }
    pub fn lymph(&self, laws: &mut FragmentBuilder<'b, Fluids>) -> EdgeRoute<'b, Fluids, Water, LymphEdge> {
        laws.request(Family::Lymph);
        EdgeRoute::requested(Family::Lymph)
    }
    /// `Q` across the cell membrane at every bed of `C`, interstitium to cells. An owner crosses one wall with one
    /// species once, whatever the set: a second set is refused as `NamedTwice`.
    pub fn cell_membrane<C: SiteSet, Q: Substance>(
        &self,
        laws: &mut FragmentBuilder<'b, Fluids>,
    ) -> SiteRoute<'b, Fluids, C, Q> {
        let family = Family::Across(Wall::Cell, C::SET, Q::SPECIES);
        laws.request(family);
        SiteRoute::requested(family)
    }
    /// Metabolism's chemical energy into each bed's heat: the work of its cells' pumps. The far end is always a
    /// receipt, whatever `Schema::pay_work` names for the heart and the walls.
    pub fn pump_work(
        &self,
        laws: &mut FragmentBuilder<'b, Fluids>,
    ) -> SiteRoute<'b, Fluids, CapillaryBed, Energy> {
        let family = Family::Heat(HeatRoute::Pumps);
        laws.request(family);
        SiteRoute::requested(family)
    }
    /// Each bed's cellular pump work paid by its own bed's heat into the core thermal store, with no `chemical energy`
    /// receipt. Compile refuses a schema that did not declare `Schema::pay_pumps`. Only FL's ports issue it.
    /// ```compile_fail,E0599
    /// use ng_contract::*;
    /// fn wrong<'b>(p: &MetabolismPorts<'b>, mt: &mut FragmentBuilder<'b, Metabolism>) {
    ///     let _ = p.paid_pump_work(mt);
    /// }
    /// ```
    /// ```
    /// use ng_contract::*;
    /// fn issued<'b>(p: &FluidsPorts<'b>, fl: &mut FragmentBuilder<'b, Fluids>) -> PaidPumpWork<'b> {
    ///     p.paid_pump_work(fl)
    /// }
    /// ```
    pub fn paid_pump_work(&self, laws: &mut FragmentBuilder<'b, Fluids>) -> PaidPumpWork<'b> {
        let family = Family::Heat(HeatRoute::PaidPumps);
        laws.request(family);
        PaidPumpWork {
            route: SiteRoute::requested(family),
        }
    }
}
/// Each bed's cellular pump work paid from its own bed's heat into the core thermal store, with no `chemical energy`
/// receipt. It posts a rate and reads no amount.
/// ```compile_fail,E0599
/// use ng_contract::*;
/// fn wrong(pumps: &PaidPumpWork<'_>) {
///     let _ = pumps.from_amount::<Energy>();
/// }
/// ```
pub struct PaidPumpWork<'b> {
    route: SiteRoute<'b, Fluids, CapillaryBed, Energy>,
}
impl<'b> PaidPumpWork<'b> {
    /// Posts the pump work law: FL's energy rate at each bed, debited from that bed's heat and credited to the core
    /// thermal store.
    /// ```
    /// use ng_contract::*;
    /// fn post<'b>(
    ///     pumps: &PaidPumpWork<'b>,
    ///     fl: &mut FragmentBuilder<'b, Fluids>,
    ///     rate: PureKernel<'b, Fluids, Rate<Energy>, CapillaryBed>,
    /// ) {
    ///     pumps.post(fl, rate);
    /// }
    /// ```
    /// The rate is a bed's, in energy, from FL.
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn wrong_pump_owner<'b>(
    ///     pumps: &PaidPumpWork<'b>,
    ///     fl: &mut FragmentBuilder<'b, Fluids>,
    ///     rate: PureKernel<'b, Metabolism, Rate<Energy>, CapillaryBed>,
    /// ) {
    ///     pumps.post(fl, rate);
    /// }
    /// ```
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn wrong<'b>(
    ///     pumps: &PaidPumpWork<'b>,
    ///     fl: &mut FragmentBuilder<'b, Fluids>,
    ///     rate: PureKernel<'b, Fluids, Rate<Energy>, VesselSegment>,
    /// ) {
    ///     pumps.post(fl, rate);
    /// }
    /// ```
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn wrong<'b>(
    ///     pumps: &PaidPumpWork<'b>,
    ///     fl: &mut FragmentBuilder<'b, Fluids>,
    ///     rate: PureKernel<'b, Fluids, Rate<Potassium>, CapillaryBed>,
    /// ) {
    ///     pumps.post(fl, rate);
    /// }
    /// ```
    pub fn post(
        &self,
        fl: &mut FragmentBuilder<'b, Fluids>,
        rate: PureKernel<'b, Fluids, Rate<Energy>, CapillaryBed>,
    ) {
        fl.transfer_at(&self.route, rate);
    }
}
pub struct NervousPorts<'b> {
    brand: Brand<'b>,
}
impl<'b> NervousPorts<'b> {
    /// Vesicle to cleft at every junction that holds `Q`.
    pub fn release<Q: Substance>(
        &self,
        laws: &mut FragmentBuilder<'b, Nervous>,
    ) -> SiteRoute<'b, Nervous, Junction, Q> {
        let family = Family::Release(Q::SPECIES);
        laws.request(family);
        SiteRoute::requested(family)
    }
    /// Cleft to vesicle at every junction that holds `Q`.
    pub fn reuptake<Q: Substance>(
        &self,
        laws: &mut FragmentBuilder<'b, Nervous>,
    ) -> SiteRoute<'b, Nervous, Junction, Q> {
        let family = Family::Reuptake(Q::SPECIES);
        laws.request(family);
        SiteRoute::requested(family)
    }
    /// The blood's amount of `Q` at every blood site: a capillary bed's plasma, or a vessel segment's lumen.
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn read<'b>(ports: &NervousPorts<'b>) -> ReadPort<'b, Renal, PerSite<Blood, Sodium>> {
    ///     ports.amount::<Sodium>()
    /// }
    /// ```
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn read<'b>(ports: &NervousPorts<'b>) -> ReadPort<'b, Nervous, PerSite<Junction, Sodium>> {
    ///     ports.amount::<Sodium>()
    /// }
    /// ```
    /// ```
    /// use ng_contract::*;
    /// fn read<'b>(ports: &NervousPorts<'b>) -> ReadPort<'b, Nervous, PerSite<Blood, Sodium>> {
    ///     ports.amount::<Sodium>()
    /// }
    /// ```
    pub fn amount<Q: Substance>(&self) -> ReadPort<'b, Nervous, PerSite<Blood, Q>> {
        ReadPort::pool(Q::SPECIES)
    }
}
pub struct RenalPorts<'b> {
    processes: Vec<&'static str>,
    brand: Brand<'b>,
}
impl<'b> RenalPorts<'b> {
    /// Every urinary edge out of a bed. It carries what plasma and lumen both hold, so a space with no albumin keeps
    /// albumin back by having none.
    pub fn filtration(
        &self,
        laws: &mut FragmentBuilder<'b, Renal>,
    ) -> EdgeRoute<'b, Renal, Water, FilterEdge> {
        laws.request(Family::Filtration);
        EdgeRoute::requested(Family::Filtration)
    }
    /// Every urinary edge between two lumens.
    pub fn tubular(&self, laws: &mut FragmentBuilder<'b, Renal>) -> EdgeRoute<'b, Renal, Water, TubuleEdge> {
        laws.request(Family::Tubular);
        EdgeRoute::requested(Family::Tubular)
    }
    /// `Q` back from a lumen to a bed along every reclaim edge. One species, so each has its own rate.
    pub fn reclaim<Q: Substance>(
        &self,
        laws: &mut FragmentBuilder<'b, Renal>,
    ) -> EdgeRoute<'b, Renal, Q, ReclaimEdge> {
        let family = Family::Reclaim(Q::SPECIES);
        laws.request(family);
        EdgeRoute::requested(family)
    }
    /// `Q` from the cells of the bed at the end of every reclaim edge into that edge's lumen: what the tubule's cells
    /// secrete.
    pub fn secretion<Q: Substance>(
        &self,
        laws: &mut FragmentBuilder<'b, Renal>,
    ) -> EdgeRoute<'b, Renal, Q, ReclaimEdge> {
        let family = Family::Along(Passage::Secretion, Q::SPECIES);
        laws.request(family);
        EdgeRoute::requested(family)
    }
    pub fn lumen<Q: Substance>(&self) -> ReadPort<'b, Renal, PerSite<Urinary, Q>> {
        ReadPort::pool(Q::SPECIES)
    }
    pub fn blood_pressure(&self) -> ReadPort<'b, Renal, PerSite<Blood, Pressure>> {
        ReadPort::field(LawName {
            owner: Cardiovascular::CARD,
            local: BLOOD_PRESSURE,
        })
    }
    pub fn effect<Q: Substance>(&self) -> ReadPort<'b, Renal, PerSite<Blood, Dimensionless>> {
        effect::<_, _, Q>()
    }
    /// A receptor's effect at the junction that supplies a site, which a law there reads with `Kernel::at_junction`.
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn read<'b>(ports: &RenalPorts<'b>) -> ReadPort<'b, Nervous, PerSite<Junction, Dimensionless>> {
    ///     ports.junction_effect::<Norepinephrine>()
    /// }
    /// ```
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn read<'b>(ports: &RenalPorts<'b>) -> ReadPort<'b, Renal, PerSite<Blood, Dimensionless>> {
    ///     ports.junction_effect::<Norepinephrine>()
    /// }
    /// ```
    /// ```
    /// use ng_contract::*;
    /// fn read<'b>(ports: &RenalPorts<'b>) -> ReadPort<'b, Renal, PerSite<Junction, Dimensionless>> {
    ///     ports.junction_effect::<Norepinephrine>()
    /// }
    /// ```
    pub fn junction_effect<Q: Substance>(&self) -> ReadPort<'b, Renal, PerSite<Junction, Dimensionless>> {
        effect::<_, _, Q>()
    }
    /// The route of a boundary process the renal card owns. Refuses one the schema does not place.
    pub fn boundary<P: BoundaryProcess<Card = Renal>>(
        &self,
    ) -> Result<BoundaryRoute<'b, P::Quantity, Renal>, AdmissionError> {
        process_route::<P>(&self.processes)
    }
}
pub struct ReceptorPorts<'b> {
    brand: Brand<'b>,
}
impl<'b> ReceptorPorts<'b> {
    /// Free ligand to bound at every site of `C` that holds `Q` bound: a two-ended transfer, so the ligand's moiety
    /// closes by pairing and no reaction type is needed. A receptor is a site parameter, not a pool.
    pub fn binding<C: SiteSet, Q: Substance>(
        &self,
        laws: &mut FragmentBuilder<'b, Receptor>,
    ) -> SiteRoute<'b, Receptor, C, Q> {
        let family = Family::Binding(C::SET, Q::SPECIES);
        laws.request(family);
        SiteRoute::requested(family)
    }
    /// The effect of `Q` at every site of `C` that holds it bound. One row per such site, and every law reads it through
    /// its own scope's `effect`, so no law says which junction.
    pub fn effect<C: SiteSet, Q: Substance>(
        &self,
        laws: &mut FragmentBuilder<'b, Receptor>,
    ) -> Output<'b, Receptor, PerSite<C, Dimensionless>> {
        let name = Q::SPECIES.names()[4];
        laws.owe_defined::<Dimensionless>(name, Over::WherePool(C::SET, Space::Bound, Q::SPECIES));
        Output::named(name)
    }
}

/// What a held stand-in answers for. The rest of what it does shows in its fragment.
pub struct HeldDeclaration<S> {
    supplies: Vec<&'static str>,
    holds: Vec<Space>,
    pools: Vec<HeldSpecies>,
    validity: &'static str,
    card: PhantomData<S>,
}
impl<S: OutsideSlice> HeldDeclaration<S> {
    /// `supplies` names every boundary route its stand-ins serve. `holds` names the spaces whose pools it stands
    /// behind at every site: no law moves them, and the fluid of an enclosure the map names this card on needs no
    /// entry.
    pub fn new(supplies: Vec<&'static str>, holds: Vec<Space>, validity: &'static str) -> Self {
        Self {
            supplies,
            holds,
            pools: Vec::new(),
            validity,
            card: PhantomData,
        }
    }
    /// Also stands behind the pools of `Q` in `space` at the sites of `C`, and no other species there. Compile
    /// refuses a hold that names no pool.
    /// ```compile_fail,E0277
    /// use ng_contract::*;
    /// let declaration = HeldDeclaration::<BloodChemistry>::new(vec![], vec![], "a bench");
    /// let _ = declaration.pool::<Pressure, CapillaryBed>(Space::Cells);
    /// ```
    /// ```
    /// use ng_contract::*;
    /// let declaration = HeldDeclaration::<BloodChemistry>::new(vec![], vec![], "a bench");
    /// let _ = declaration.pool::<Potassium, CapillaryBed>(Space::Cells);
    /// ```
    pub fn pool<Q: Substance, C: SiteSet>(mut self, space: Space) -> Self {
        self.pools.push(HeldSpecies {
            space,
            species: Q::SPECIES,
            sites: C::SET,
        });
        self
    }
}
/// One species in one space at the sites of one set, as a held card holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct HeldSpecies {
    pub(crate) space: Space,
    pub(crate) species: Species,
    pub(crate) sites: Sites,
}
impl HeldSpecies {
    pub fn space(&self) -> Space {
        self.space
    }
    pub fn species(&self) -> Species {
        self.species
    }
    pub fn sites(&self) -> Sites {
        self.sites
    }
}
/// A held declaration as compiled, normalized so its order never reaches the model hash.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldCard {
    pub(crate) card: &'static str,
    pub(crate) supplies: Vec<&'static str>,
    pub(crate) holds: Vec<Space>,
    pub(crate) pools: Vec<HeldSpecies>,
    pub(crate) validity: &'static str,
}
impl HeldCard {
    pub fn card(&self) -> &'static str {
        self.card
    }
    /// The boundary routes it supplies, in name order.
    pub fn routes(&self) -> &[&'static str] {
        &self.supplies
    }
    /// The spaces whose pools it stands behind at every site, in space order.
    pub fn spaces(&self) -> &[Space] {
        &self.holds
    }
    /// The species it holds by site set, in space, then species, then set order.
    pub fn species(&self) -> &[HeldSpecies] {
        &self.pools
    }
    pub fn validity(&self) -> &'static str {
        self.validity
    }
}
impl Seal for HeldCard {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            card,
            supplies,
            holds,
            pools,
            validity,
        } = self;
        out.text(card);
        out.length(supplies.len());
        for route in supplies {
            out.text(route);
        }
        out.length(holds.len());
        for space in holds {
            out.number(*space as u64);
        }
        out.text(validity);
        if !pools.is_empty() {
            out.number(u64::MAX);
            out.length(pools.len());
            for HeldSpecies {
                space,
                species,
                sites,
            } in pools
            {
                out.number(*space as u64);
                out.number(*species as u64);
                sites.seal(out);
            }
        }
    }
}

/// Issued once per assembly, for a card outside the slice. It stands in whole (`parts`), or it keeps the named holds
/// of a card with a crate: its stand-ins write through `stand_ins`, then the card's scope method takes the builder over.
/// A held scope goes only to its own card's scope.
/// ```compile_fail,E0308
/// use ng_contract::*;
/// fn crossed<'b>(body: &mut Assembly<'b>, held: HeldScope<'b, Gastrointestinal>)
///     -> Result<RespiratoryScope<'b>, AdmissionError> {
///     body.respiratory(Some(held))
/// }
/// ```
/// ```
/// use ng_contract::*;
/// fn kept<'b>(body: &mut Assembly<'b>, held: HeldScope<'b, Respiratory>)
///     -> Result<RespiratoryScope<'b>, AdmissionError> {
///     body.respiratory(Some(held))
/// }
/// ```
pub struct HeldScope<'b, S> {
    laws: FragmentBuilder<'b, S>,
    ports: HeldPorts<'b, S>,
}
impl<'b, S: OutsideSlice> HeldScope<'b, S> {
    pub fn parts(mut self) -> (FragmentBuilder<'b, S>, HeldPorts<'b, S>) {
        self.laws.hold_all_slots();
        (self.laws, self.ports)
    }
    pub fn stand_ins(&mut self) -> (&mut FragmentBuilder<'b, S>, &HeldPorts<'b, S>) {
        (&mut self.laws, &self.ports)
    }
}
pub struct HeldPorts<'b, S> {
    /// The pressure of each enclosure the map says this card holds, defined once for all of them.
    pub enclosure_pressure: Output<'b, S, PerSite<EnclosedSpace, Pressure>>,
    names: Vec<(&'static str, Species)>,
    brand: Brand<'b>,
}
impl<'b, S> HeldPorts<'b, S> {
    /// Refuses a name the schema does not declare for `Q`, and a boundary process the declaration does not supply.
    /// Compile refuses a law on a route the declaration omits.
    pub fn route<Q: Substance>(&self, name: &'static str) -> Result<BoundaryRoute<'b, Q, S>, AdmissionError> {
        named_route(&self.names, name)
    }
}

#[cfg(test)]
mod tests {
    use super::processes::TABLE;
    use super::{Schema, Work};
    use crate::identity::{Canonical, Seal};
    use crate::{
        AnatomyBuilder, CapillaryBed, Measure, Network, Position, SiteId, TissueSite, VesselSegment,
    };

    fn schema() -> (Schema, SiteId, SiteId) {
        let zero = || Measure::new(0.0).expect("finite");
        let at = || Position::new(zero(), zero(), zero());
        let mut map = AnatomyBuilder::new();
        let root = map.site::<TissueSite>("body", at());
        let vessel = map.site::<VesselSegment>("vessel", at());
        map.contain(root.id(), vessel.id());
        let beds = [
            map.site::<CapillaryBed>("first bed", at()).id(),
            map.site::<CapillaryBed>("second bed", at()).id(),
        ];
        for bed in beds {
            map.contain(root.id(), bed);
            map.connect(Network::Vascular, vessel.id(), bed);
            map.connect(Network::Vascular, bed, vessel.id());
        }
        let schema = Schema::new(map.finish().expect("a map")).expect("a schema");
        (schema, beds[0], beds[1])
    }

    fn sealed(schema: &Schema) -> Vec<u8> {
        let mut out = Canonical::new("schema");
        schema.seal(&mut out);
        out.into_bytes()
    }

    #[test]
    fn the_payers_seal_after_the_bare_seal_under_their_own_tag_in_the_order_of_their_works() {
        let (mut named, first, second) = schema();
        named.pay_work(Work::Walls, second).expect("a bed");
        named.pay_work(Work::Stroke, first).expect("a bed");
        let (bare, ..) = schema();
        let mut expected = Canonical::new("schema");
        bare.seal(&mut expected);
        expected.number(u64::MAX - 1);
        expected.length(2);
        for (work, bed) in [(Work::Stroke, first), (Work::Walls, second)] {
            expected.number(work as u64);
            bed.seal(&mut expected);
        }
        assert_eq!(sealed(&named), expected.into_bytes());
    }

    #[test]
    fn paid_pump_work_seals_under_its_own_tag_without_moving_unpaid_schemas() {
        let (bare, first, _) = schema();
        let (mut pumps_only, ..) = schema();
        pumps_only.pay_pumps().expect("once");
        let mut expected = Canonical::new("schema");
        bare.seal(&mut expected);
        expected.number(u64::MAX - 2);
        assert_eq!(sealed(&pumps_only), expected.into_bytes());

        let (mut payers_only, ..) = schema();
        payers_only.pay_work(Work::Stroke, first).expect("a bed");
        let (mut both, ..) = schema();
        both.pay_work(Work::Stroke, first).expect("a bed");
        both.pay_pumps().expect("once");
        let mut expected = Canonical::new("schema");
        payers_only.seal(&mut expected);
        expected.number(u64::MAX - 2);
        assert_eq!(sealed(&both), expected.into_bytes());
        assert_ne!(sealed(&pumps_only), sealed(&bare));
        assert_ne!(sealed(&both), sealed(&payers_only));
    }

    #[test]
    fn every_boundary_process_has_a_name_of_its_own() {
        let mut names: Vec<&str> = TABLE.iter().map(|process| process.0).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), TABLE.len());
    }

    #[test]
    fn each_boundary_process_keeps_its_card_species_direction_and_drain() {
        use crate::BoundaryDirection::{IntoBody, OutOfBody};
        use crate::Species::*;
        let pinned = [
            ("insulin secretion", "EN", Insulin, IntoBody, false),
            ("insulin clearance", "EN", Insulin, OutOfBody, false),
            ("glucagon secretion", "EN", Glucagon, IntoBody, false),
            ("glucagon clearance", "EN", Glucagon, OutOfBody, false),
            ("renin secretion", "EN", Renin, IntoBody, false),
            ("renin clearance", "EN", Renin, OutOfBody, false),
            ("angiotensin II made", "EN", AngiotensinII, IntoBody, false),
            ("angiotensin II clearance", "EN", AngiotensinII, OutOfBody, false),
            ("aldosterone secretion", "EN", Aldosterone, IntoBody, false),
            ("aldosterone clearance", "EN", Aldosterone, OutOfBody, false),
            (
                "natriuretic peptide secretion",
                "EN",
                NatriureticPeptide,
                IntoBody,
                false,
            ),
            (
                "natriuretic peptide clearance",
                "EN",
                NatriureticPeptide,
                OutOfBody,
                false,
            ),
            (
                "parathyroid hormone secretion",
                "EN",
                ParathyroidHormone,
                IntoBody,
                false,
            ),
            (
                "parathyroid hormone clearance",
                "EN",
                ParathyroidHormone,
                OutOfBody,
                false,
            ),
            ("cortisol secretion", "EN", Cortisol, IntoBody, false),
            ("cortisol clearance", "EN", Cortisol, OutOfBody, false),
            ("vasopressin secretion", "EN", Vasopressin, IntoBody, false),
            ("vasopressin clearance", "EN", Vasopressin, OutOfBody, false),
            ("insulin first pass", "HP", Insulin, OutOfBody, false),
            ("albumin synthesis", "HP", Albumin, IntoBody, false),
            ("albumin loss", "HP", Albumin, OutOfBody, false),
            ("fixed acid made", "HP", FixedAcid, IntoBody, false),
            ("hemoglobin production", "HC", Hemoglobin, IntoBody, false),
            ("hemoglobin destruction", "HC", Hemoglobin, OutOfBody, false),
            ("feces water", "GI", Water, OutOfBody, false),
            ("feces sodium", "GI", Sodium, OutOfBody, false),
            ("feces potassium", "GI", Potassium, OutOfBody, false),
            ("feces chloride", "GI", Chloride, OutOfBody, false),
            ("feces glucose", "GI", Glucose, OutOfBody, false),
            ("feces triglyceride", "GI", Triglyceride, OutOfBody, false),
            ("feces amino acids", "GI", AminoAcids, OutOfBody, false),
            ("feces calcium", "GI", Calcium, OutOfBody, false),
            ("feces phosphate", "GI", Phosphate, OutOfBody, false),
            ("feces magnesium", "GI", Magnesium, OutOfBody, false),
            ("feces iron", "GI", Iron, OutOfBody, false),
            ("skin evaporation", "MT", Water, OutOfBody, false),
            ("sweat water", "MT", Water, OutOfBody, false),
            ("sweat sodium", "MT", Sodium, OutOfBody, false),
            ("sweat chloride", "MT", Chloride, OutOfBody, false),
            ("dry heat loss", "MT", Energy, OutOfBody, false),
            ("skin evaporative heat", "MT", Energy, OutOfBody, false),
            ("inspired oxygen", "RS", Oxygen, IntoBody, false),
            ("inspired carbon dioxide", "RS", CarbonDioxide, IntoBody, false),
            ("inspired nitrogen gas", "RS", NitrogenGas, IntoBody, false),
            ("expired oxygen", "RS", Oxygen, OutOfBody, false),
            ("expired carbon dioxide", "RS", CarbonDioxide, OutOfBody, false),
            ("expired nitrogen gas", "RS", NitrogenGas, OutOfBody, false),
            ("expired water", "RS", Water, OutOfBody, false),
            ("airway heat", "RS", Energy, OutOfBody, false),
            ("urine", "RN", Water, OutOfBody, true),
        ];
        assert_eq!(TABLE, &pinned[..]);
    }

    #[test]
    fn a_species_hold_seals_after_a_tag_and_a_card_without_one_seals_only_its_older_fields() {
        use super::{Canonical, Class, HeldCard, HeldSpecies, Seal, Sites, Space};
        use crate::{Species, Tissue};
        let older = || {
            let mut out = Canonical::new("");
            out.text("BC");
            out.length(1);
            out.text("a route");
            out.length(1);
            out.number(Space::Cells as u64);
            out.text("a bench");
            out
        };
        let hold = |space, species, sites| HeldSpecies {
            space,
            species,
            sites,
        };
        let holds = [
            (
                hold(Space::Cells, Species::Potassium, Sites::Tissue(Tissue::Muscle)),
                [Space::Cells as u64, Species::Potassium as u64, 5, 2],
            ),
            (
                hold(
                    Space::Interstitium,
                    Species::Iron,
                    Sites::Class(Class::VesselSegment),
                ),
                [Space::Interstitium as u64, Species::Iron as u64, 0, 1],
            ),
            (
                hold(Space::Plasma, Species::Water, Sites::Besides(Tissue::Fat)),
                [Space::Plasma as u64, Species::Water as u64, 6, 8],
            ),
        ];
        for count in 0..=holds.len() {
            let pools = holds[..count].iter().map(|(hold, _)| *hold).collect();
            let card = HeldCard {
                card: "BC",
                supplies: vec!["a route"],
                holds: vec![Space::Cells],
                pools,
                validity: "a bench",
            };
            let mut sealed = Canonical::new("");
            card.seal(&mut sealed);
            let mut expected = older();
            if count > 0 {
                expected.number(u64::MAX);
                expected.number(count as u64);
            }
            for word in holds[..count].iter().flat_map(|(_, words)| words) {
                expected.number(*word);
            }
            assert_eq!(
                sealed.into_bytes(),
                expected.into_bytes(),
                "{count} species holds"
            );
        }
    }

    #[test]
    fn each_kind_of_site_set_seals_to_two_words_of_its_own() {
        use super::{Canonical, Class, Seal, Sites};
        use crate::Tissue;
        let pinned = [
            (Sites::Class(Class::VesselSegment), [0, 1]),
            (Sites::Blood, [1, 0]),
            (Sites::Urinary, [2, 0]),
            (Sites::Alimentary, [3, 0]),
            (Sites::Airway, [4, 0]),
            (Sites::Tissue(Tissue::Muscle), [5, 2]),
            (Sites::Besides(Tissue::Fat), [6, 8]),
            (Sites::Veins, [7, 0]),
            (Sites::Speciated, [8, 0]),
            (Sites::CollapsibleBeds, [9, 0]),
            (Sites::Contracting, [10, 0]),
        ];
        for (sites, words) in pinned {
            let mut sealed = Canonical::new("");
            sites.seal(&mut sealed);
            let mut expected = Canonical::new("");
            for word in words {
                expected.number(word);
            }
            assert_eq!(sealed.into_bytes(), expected.into_bytes(), "{sites:?}");
        }
    }
}
