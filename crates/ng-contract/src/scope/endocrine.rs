use super::{effect, process_route};
use crate::law::Brand;
use crate::{
    AdmissionError, Blood, BoundaryProcess, BoundaryRoute, Dimensionless, Endocrine, PerSite, ReadPort,
    Substance,
};
use core::marker::PhantomData;

pub struct EndocrinePorts<'b> {
    processes: Vec<&'static str>,
    brand: Brand<'b>,
}
impl<'b> EndocrinePorts<'b> {
    pub(super) fn issued(processes: Vec<&'static str>) -> Self {
        Self {
            processes,
            brand: PhantomData,
        }
    }
    pub fn boundary<P: BoundaryProcess<Card = Endocrine>>(
        &self,
    ) -> Result<BoundaryRoute<'b, P::Quantity, Endocrine>, AdmissionError> {
        process_route::<P>(&self.processes)
    }
    /// The blood's amount of `Q` at every blood site: a capillary bed's plasma, or a vessel segment's lumen.
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn read<'b>(ports: &EndocrinePorts<'b>) -> ReadPort<'b, Renal, PerSite<Blood, Potassium>> {
    ///     ports.amount::<Potassium>()
    /// }
    /// ```
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn read<'b>(ports: &EndocrinePorts<'b>) -> ReadPort<'b, Endocrine, PerSite<Junction, Potassium>> {
    ///     ports.amount::<Potassium>()
    /// }
    /// ```
    /// ```
    /// use ng_contract::*;
    /// fn read<'b>(ports: &EndocrinePorts<'b>) -> ReadPort<'b, Endocrine, PerSite<Blood, Potassium>> {
    ///     ports.amount::<Potassium>()
    /// }
    /// ```
    pub fn amount<Q: Substance>(&self) -> ReadPort<'b, Endocrine, PerSite<Blood, Q>> {
        ReadPort::pool(Q::SPECIES)
    }
    /// A receptor's effect at each blood site that holds `Q` bound.
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn read<'b>(ports: &EndocrinePorts<'b>) -> ReadPort<'b, Renal, PerSite<Blood, Dimensionless>> {
    ///     ports.effect::<AngiotensinII>()
    /// }
    /// ```
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn read<'b>(ports: &EndocrinePorts<'b>) -> ReadPort<'b, Endocrine, PerSite<Junction, Dimensionless>> {
    ///     ports.effect::<AngiotensinII>()
    /// }
    /// ```
    /// ```
    /// use ng_contract::*;
    /// fn read<'b>(ports: &EndocrinePorts<'b>) -> ReadPort<'b, Endocrine, PerSite<Blood, Dimensionless>> {
    ///     ports.effect::<AngiotensinII>()
    /// }
    /// ```
    pub fn effect<Q: Substance>(&self) -> ReadPort<'b, Endocrine, PerSite<Blood, Dimensionless>> {
        effect::<_, _, Q>()
    }
}
