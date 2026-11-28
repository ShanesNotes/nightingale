use super::{CORE_TEMPERATURE, PAID_PUMP_WORK, TISSUE_TEMPERATURE, process_route};
use crate::catalog::{CoreTemperature, Defines};
use crate::law::{Brand, Expr, Family, Kernel, Over, StoreHeat, StoreTemperature};
use crate::{
    Acetylcholine, AdmissionError, Beds, Besides, BoundaryProcess, BoundaryRoute, CapillaryBed, CellFuel,
    Dimensionless, Energy, FatStore, Fluids, FragmentBuilder, HeatRoute, LawName, Liver, Metabolism, Output,
    Owner, PerSite, Rate, ReadPort, Respired, SiteRoute, SiteSet, Skin, Species, Temperature, TissueSite,
    Triglyceride, Wall,
};
use core::marker::PhantomData;

/// MT's tissue heat stores: the handle that defines the core store's temperature as arrow 91's scalar, the handle that
/// defines every other store's at its site, and the store heats MT's law reads to define them. Each temperature is
/// declared once, so a fragment that declares one again is refused. Only the law that defines the rows takes this
/// bundle: a law that uses a store's temperature takes `published`'s reads, or one of them.
///
/// A store's temperature is a temperature: a law that gives it the store's heat is refused.
/// ```compile_fail,E0308
/// use ng_contract::*;
/// fn wrong<'b>(
///     t: &TissueTemperatures<'b>,
///     mt: &mut FragmentBuilder<'b, Metabolism>,
///     v: PureKernel<'b, Metabolism, Energy, TissueSite>,
/// ) {
///     mt.define_at(&t.other, v);
/// }
/// ```
/// ```
/// use ng_contract::*;
/// fn defined<'b>(
///     t: &TissueTemperatures<'b>,
///     mt: &mut FragmentBuilder<'b, Metabolism>,
///     v: PureKernel<'b, Metabolism, Temperature, TissueSite>,
/// ) {
///     mt.define_at(&t.other, v);
/// }
/// ```
#[non_exhaustive]
pub struct TissueTemperatures<'b> {
    pub core: Output<'b, Metabolism, Temperature>,
    pub other: Output<'b, Metabolism, PerSite<TissueSite, Temperature>>,
    pub core_heat: ReadPort<'b, Metabolism, Energy>,
    pub tissue_heat: ReadPort<'b, Metabolism, PerSite<TissueSite, Energy>>,
}
impl<'b> TissueTemperatures<'b> {
    /// The two published temperatures as reads, with no store heat and no handle that defines a row.
    pub fn published(&self) -> StoreTemperatures<'b> {
        let owner = Metabolism::CARD;
        StoreTemperatures {
            core: ReadPort::field(LawName {
                owner,
                local: CORE_TEMPERATURE,
            }),
            other: ReadPort::field(LawName {
                owner,
                local: TISSUE_TEMPERATURE,
            }),
        }
    }
}

/// What MT reads of its own published store temperatures: the core store's row, every other store's at its site, and
/// the narrower reads at a bed and at a heat exit. It holds no store heat and no handle that defines a row, so a sweat
/// or loss law that takes it can reach neither.
/// ```compile_fail,E0609
/// use ng_contract::*;
/// fn wrong<'b, 'k>(t: &StoreTemperatures<'b>, k: &mut Kernel<'b, 'k, Metabolism>) {
///     let _ = k.read(&t.core_heat);
/// }
/// ```
/// ```
/// use ng_contract::*;
/// fn read<'b, 'k>(t: &StoreTemperatures<'b>, k: &mut Kernel<'b, 'k, Metabolism>) {
///     let _ = k.read(&t.core);
/// }
/// ```
pub struct StoreTemperatures<'b> {
    pub core: ReadPort<'b, Metabolism, Temperature>,
    pub other: ReadPort<'b, Metabolism, PerSite<TissueSite, Temperature>>,
}
impl<'b> StoreTemperatures<'b> {
    /// The temperature of the store a bed sits in: the core store's where no other store holds the bed.
    pub fn at_bed(&self) -> ReadPort<'b, Metabolism, PerSite<CapillaryBed, Temperature>> {
        ReadPort::temperature(StoreTemperature::OwnBed)
    }
    /// The temperature of the store at an MT heat exit's inside thermal end. Compile refuses an exit at any other
    /// pool. The exit is MT's own and moves energy.
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn wrong<'b>(t: &StoreTemperatures<'b>, w: &BoundaryRoute<'b, Water, Metabolism>) {
    ///     let _ = t.at_exit(w);
    /// }
    /// ```
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn wrong<'b>(t: &StoreTemperatures<'b>, r: &BoundaryRoute<'b, Energy, Respiratory>) {
    ///     let _ = t.at_exit(r);
    /// }
    /// ```
    /// ```
    /// use ng_contract::*;
    /// fn read<'b>(t: &StoreTemperatures<'b>, e: &BoundaryRoute<'b, Energy, Metabolism>) {
    ///     let _ = t.at_exit(e);
    /// }
    /// ```
    pub fn at_exit(
        &self,
        exit: &BoundaryRoute<'b, Energy, Metabolism>,
    ) -> ReadPort<'b, Metabolism, Temperature> {
        ReadPort::temperature(StoreTemperature::OwnExit(exit.name()))
    }
}

/// What MT reads of the acetylcholine the nerve releases at the junction supplying a skin bed: the one effect the
/// receptor layer issues there, at the strict junction read and nowhere else. The catalog refuses any other reader,
/// field or place of it, a hand-built port included.
/// ```compile_fail,E0308
/// use ng_contract::*;
/// fn wrong<'b>(p: &MetabolismPorts<'b>) -> ReadPort<'b, Metabolism, PerSite<Blood, Dimensionless>> {
///     p.sweat_effect()
/// }
/// ```
/// ```compile_fail,E0308
/// use ng_contract::*;
/// fn wrong<'b, 'k>(g: &SkinSweatEffect<'b>, k: &mut Kernel<'b, 'k, Metabolism, Body>) {
///     let _ = g.at_skin(k);
/// }
/// ```
/// ```compile_fail,E0308
/// use ng_contract::*;
/// fn wrong<'b, 'k>(g: &SkinSweatEffect<'b>, k: &mut Kernel<'b, 'k, Metabolism, Beds<Muscle>>) {
///     let _ = g.at_skin(k);
/// }
/// ```
/// The gland cannot opt into zero where its nerve is missing: the lenient junction read is CV's alone.
/// ```compile_fail,E0599
/// use ng_contract::*;
/// fn wrong<'b, 'k>(g: &SkinSweatEffect<'b>, k: &mut Kernel<'b, 'k, Metabolism, CapillaryBed>) {
///     let _ = k.at_junction_if_supplied(g);
/// }
/// ```
/// The grant has one ligand.
/// ```compile_fail,E0107
/// use ng_contract::*;
/// fn wrong(p: &MetabolismPorts<'_>) {
///     let _ = p.sweat_effect::<Norepinephrine>();
/// }
/// ```
/// ```
/// use ng_contract::*;
/// fn read<'b, 'k>(g: &SkinSweatEffect<'b>, k: &mut Kernel<'b, 'k, Metabolism, Beds<Skin>>)
///     -> Expr<'b, 'k, Metabolism, Dimensionless> {
///     g.at_skin(k)
/// }
/// ```
pub struct SkinSweatEffect<'b> {
    effect: ReadPort<'b, Metabolism, PerSite<crate::Junction, Dimensionless>>,
}
impl<'b> SkinSweatEffect<'b> {
    pub fn at_skin<'k>(
        &self,
        laws: &mut Kernel<'b, 'k, Metabolism, Beds<Skin>>,
    ) -> Expr<'b, 'k, Metabolism, Dimensionless> {
        laws.at_junction(&self.effect)
    }
}

/// What MT reads of each bed's paid cellular pump work, at that bed's kernel and nowhere else. Compile refuses any
/// other reader, place or hand-built port.
pub struct BedPumpWork<'b> {
    work: ReadPort<'b, Metabolism, PerSite<CapillaryBed, Rate<Energy>>>,
}
impl<'b> BedPumpWork<'b> {
    /// The bed's paid cellular pump work as a rate of energy, in an MT capillary-bed kernel.
    /// ```
    /// use ng_contract::*;
    /// fn read<'b, 'k>(
    ///     pumps: &BedPumpWork<'b>,
    ///     k: &mut Kernel<'b, 'k, Metabolism, CapillaryBed>,
    /// ) -> Expr<'b, 'k, Metabolism, Rate<Energy>> {
    ///     pumps.at_bed(k)
    /// }
    /// ```
    /// Only MT reads it, at a capillary bed, as a rate of energy.
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn wrong<'b, 'k>(
    ///     pumps: &BedPumpWork<'b>,
    ///     k: &mut Kernel<'b, 'k, Cardiovascular, CapillaryBed>,
    /// ) {
    ///     let _ = pumps.at_bed(k);
    /// }
    /// ```
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn wrong<'b, 'k>(
    ///     pumps: &BedPumpWork<'b>,
    ///     k: &mut Kernel<'b, 'k, Metabolism, TissueSite>,
    /// ) {
    ///     let _ = pumps.at_bed(k);
    /// }
    /// ```
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn wrong<'b, 'k>(
    ///     pumps: &BedPumpWork<'b>,
    ///     k: &mut Kernel<'b, 'k, Metabolism, CapillaryBed>,
    ///     oxygen: Expr<'b, 'k, Metabolism, Rate<Oxygen>>,
    /// ) {
    ///     let power = pumps.at_bed(k);
    ///     let _ = k.add(oxygen, power);
    /// }
    /// ```
    pub fn at_bed<'k>(
        &self,
        k: &mut Kernel<'b, 'k, Metabolism, CapillaryBed>,
    ) -> Expr<'b, 'k, Metabolism, Rate<Energy>> {
        k.at_site(&self.work)
    }
}

pub struct MetabolismPorts<'b> {
    processes: Vec<&'static str>,
    brand: Brand<'b>,
}
impl<'b> MetabolismPorts<'b> {
    pub(super) fn issued(processes: Vec<&'static str>) -> Self {
        Self {
            processes,
            brand: PhantomData,
        }
    }
    /// Oxygen or carbon dioxide across the capillary wall of every bed.
    /// ```compile_fail,E0277
    /// use ng_contract::*;
    /// fn crossed<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, ports: &MetabolismPorts<'b>)
    ///     -> SiteRoute<'b, Metabolism, CapillaryBed, Sodium> {
    ///     ports.gas_exchange::<Sodium>(mt)
    /// }
    /// ```
    /// ```
    /// use ng_contract::*;
    /// fn crossed<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, ports: &MetabolismPorts<'b>)
    ///     -> SiteRoute<'b, Metabolism, CapillaryBed, CarbonDioxide> {
    ///     ports.gas_exchange::<CarbonDioxide>(mt)
    /// }
    /// ```
    pub fn gas_exchange<Q: Respired>(
        &self,
        laws: &mut FragmentBuilder<'b, Metabolism>,
    ) -> SiteRoute<'b, Metabolism, CapillaryBed, Q> {
        let family = Family::Exchange(Q::SPECIES);
        laws.request(family);
        SiteRoute::requested(family)
    }
    /// Oxygen or carbon dioxide across the cell membrane of every bed.
    /// ```compile_fail,E0277
    /// use ng_contract::*;
    /// fn crossed<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, ports: &MetabolismPorts<'b>)
    ///     -> SiteRoute<'b, Metabolism, CapillaryBed, Sodium> {
    ///     ports.gas_into_cells::<Sodium>(mt)
    /// }
    /// ```
    /// ```
    /// use ng_contract::*;
    /// fn crossed<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, ports: &MetabolismPorts<'b>)
    ///     -> SiteRoute<'b, Metabolism, CapillaryBed, Oxygen> {
    ///     ports.gas_into_cells::<Oxygen>(mt)
    /// }
    /// ```
    pub fn gas_into_cells<Q: Respired>(
        &self,
        laws: &mut FragmentBuilder<'b, Metabolism>,
    ) -> SiteRoute<'b, Metabolism, CapillaryBed, Q> {
        let family = Family::Across(Wall::Cell, <CapillaryBed as SiteSet>::SET, Q::SPECIES);
        laws.request(family);
        SiteRoute::requested(family)
    }
    /// A fuel across the cell membrane of every bed but the liver's.
    /// ```compile_fail,E0277
    /// use ng_contract::*;
    /// fn crossed<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, ports: &MetabolismPorts<'b>)
    ///     -> SiteRoute<'b, Metabolism, Besides<Liver>, Sodium> {
    ///     ports.fuel_into_cells::<Sodium>(mt)
    /// }
    /// ```
    /// ```
    /// use ng_contract::*;
    /// fn crossed<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, ports: &MetabolismPorts<'b>)
    ///     -> SiteRoute<'b, Metabolism, Besides<Liver>, Glucose> {
    ///     ports.fuel_into_cells::<Glucose>(mt)
    /// }
    /// ```
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn crossed<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, ports: &MetabolismPorts<'b>)
    ///     -> SiteRoute<'b, Metabolism, Beds<Liver>, Glucose> {
    ///     ports.fuel_into_cells::<Glucose>(mt)
    /// }
    /// ```
    pub fn fuel_into_cells<Q: CellFuel>(
        &self,
        laws: &mut FragmentBuilder<'b, Metabolism>,
    ) -> SiteRoute<'b, Metabolism, Besides<Liver>, Q> {
        let family = Family::Across(Wall::Cell, <Besides<Liver> as SiteSet>::SET, Q::SPECIES);
        laws.request(family);
        SiteRoute::requested(family)
    }
    /// Triglyceride from a store bed's plasma into its cells, past the interstitium.
    /// ```compile_fail,E0277
    /// use ng_contract::*;
    /// fn stored<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, ports: &MetabolismPorts<'b>)
    ///     -> SiteRoute<'b, Metabolism, Beds<Liver>, Triglyceride> {
    ///     ports.fat_into_cells::<Beds<Liver>>(mt)
    /// }
    /// ```
    /// ```
    /// use ng_contract::*;
    /// fn stored<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, ports: &MetabolismPorts<'b>)
    ///     -> SiteRoute<'b, Metabolism, Beds<Fat>, Triglyceride> {
    ///     ports.fat_into_cells::<Beds<Fat>>(mt)
    /// }
    /// ```
    pub fn fat_into_cells<C: FatStore>(
        &self,
        laws: &mut FragmentBuilder<'b, Metabolism>,
    ) -> SiteRoute<'b, Metabolism, C, Triglyceride> {
        let family = Family::Across(Wall::Endothelium, C::SET, Species::Triglyceride);
        laws.request(family);
        SiteRoute::requested(family)
    }
    /// Each bed's heat to the core store.
    pub fn bed_heat(
        &self,
        laws: &mut FragmentBuilder<'b, Metabolism>,
    ) -> SiteRoute<'b, Metabolism, CapillaryBed, Energy> {
        let family = Family::Heat(HeatRoute::FromBeds);
        laws.request(family);
        SiteRoute::requested(family)
    }
    /// The core store to each other tissue site's store.
    pub fn conduction(
        &self,
        laws: &mut FragmentBuilder<'b, Metabolism>,
    ) -> SiteRoute<'b, Metabolism, TissueSite, Energy> {
        let family = Family::Heat(HeatRoute::Conduction);
        laws.request(family);
        SiteRoute::requested(family)
    }
    /// Declares the core store's temperature through arrow 91 and every other tissue heat store's at its site, each
    /// owing MT's law, with the store heats that law reads. The store sites come from the schema's pools, whatever
    /// transfer laws the fragment asks for. Only MT declares them.
    /// ```compile_fail,E0599
    /// use ng_contract::*;
    /// fn wrong<'b>(p: &NervousPorts<'b>, ns: &mut FragmentBuilder<'b, Nervous>) {
    ///     let _ = p.temperatures(ns);
    /// }
    /// ```
    /// ```
    /// use ng_contract::*;
    /// fn declared<'b>(p: &MetabolismPorts<'b>, mt: &mut FragmentBuilder<'b, Metabolism>) -> TissueTemperatures<'b> {
    ///     p.temperatures(mt)
    /// }
    /// ```
    pub fn temperatures(&self, laws: &mut FragmentBuilder<'b, Metabolism>) -> TissueTemperatures<'b> {
        let core: CoreTemperature<Defines<'b, Metabolism>> = laws.emit();
        laws.owe_defined::<Temperature>(TISSUE_TEMPERATURE, Over::OtherTissueHeatStores);
        TissueTemperatures {
            core: core.core_temperature,
            other: Output::named(TISSUE_TEMPERATURE),
            core_heat: ReadPort::heat(StoreHeat::Core),
            tissue_heat: ReadPort::heat(StoreHeat::OwnSite),
        }
    }
    /// The acetylcholine effect at the junction supplying a skin bed, MT's one read of S10.
    pub fn sweat_effect(&self) -> SkinSweatEffect<'b> {
        SkinSweatEffect {
            effect: super::effect::<_, _, Acetylcholine>(),
        }
    }
    /// Each bed's paid cellular pump work, FL's rate read by MT at every capillary bed. Only MT's ports issue it.
    /// ```compile_fail,E0599
    /// use ng_contract::*;
    /// fn wrong<'b>(p: &CardiovascularPorts<'b>) -> BedPumpWork<'b> {
    ///     p.pump_work()
    /// }
    /// ```
    /// ```
    /// use ng_contract::*;
    /// fn issued<'b>(p: &MetabolismPorts<'b>) -> BedPumpWork<'b> {
    ///     p.pump_work()
    /// }
    /// ```
    pub fn pump_work(&self) -> BedPumpWork<'b> {
        BedPumpWork {
            work: ReadPort::field(LawName {
                owner: Fluids::CARD,
                local: PAID_PUMP_WORK,
            }),
        }
    }
    pub fn boundary<P: BoundaryProcess<Card = Metabolism>>(
        &self,
    ) -> Result<BoundaryRoute<'b, P::Quantity, Metabolism>, AdmissionError> {
        process_route::<P>(&self.processes)
    }
}
