use crate::diffusion::CellOxygen;
use ng_contract::catalog::{
    Defines, MyocardialWorkAndBedFlow, OxygenDebtPerBed, Reads, ShiverDrive, WorkOfBreathing,
};
use ng_contract::*;

type Bed<'b, 'k> = Kernel<'b, 'k, Metabolism, CapillaryBed>;
type SiteKey<'b, U> = SiteParameter<'b, Metabolism, CapillaryBed, U>;

const BURN_NS: u64 = 1_000_000_000;

/// The oxygen a bed's cells burn each second: `B = smooth_max(D, 0, w D) - smooth_max(D - k P, 0, w D)`, its demand
/// until its cells' partial pressure can no longer pass that much. It is the smooth minimum `smooth_min(D, k P, w D)`
/// less its value at no cell oxygen, written as two smooth maxima so that a reach far above the demand cannot lose the
/// demand to rounding. Both terms read the same operands at `P = 0`, so the rate is exactly zero there; it never runs a
/// burn backward and passes the demand by at most `D (sqrt(1 + w^2) - 1) / 2`. The width is a share of the demand, so a
/// zero demand burns nothing. These hold while `(w D)^2` stays a normal float: from a demand of 1e-150 up at `w` = 0.02.
struct OxygenRate<'a, 'b> {
    cells: &'a CellOxygen<'b>,
    demand: SiteKey<'b, Rate<Oxygen>>,
    reach: SiteKey<'b, Conductance<Oxygen>>,
    width_share: SiteKey<'b, Dimensionless>,
    work: Option<SiteTerm<'b, Metabolism, Beds<Heart>, Rate<Oxygen>>>,
    breathing: Option<SiteTerm<'b, Metabolism, Beds<Muscle>, Rate<Oxygen>>>,
    shivering: Option<SiteTerm<'b, Metabolism, Beds<Muscle>, Rate<Oxygen>>>,
    pump: Option<SiteTerm<'b, Metabolism, CapillaryBed, Rate<Oxygen>>>,
}

impl<'b> OxygenRate<'_, 'b> {
    fn demand<'k>(&self, k: &mut Bed<'b, 'k>) -> Expr<'b, 'k, Metabolism, Rate<Oxygen>> {
        let basal = k.site_parameter(&self.demand);
        let beating = match &self.work {
            Some(work) => k.add_from(basal, work),
            None => basal,
        };
        let breathing = match &self.breathing {
            Some(work) => k.add_from(beating, work),
            None => beating,
        };
        let shivering = match &self.shivering {
            Some(shiver) => k.add_from(breathing, shiver),
            None => breathing,
        };
        match &self.pump {
            Some(pump) => k.add_from(shivering, pump),
            None => shivering,
        }
    }

    fn at<'k>(&self, k: &mut Bed<'b, 'k>) -> Expr<'b, 'k, Metabolism, Rate<Oxygen>> {
        let pressure = self.cells.pressure(k);
        let reach = k.site_parameter(&self.reach);
        let allowed = k.conductance_flow(reach, pressure);
        let (demand, share) = (self.demand(k), k.site_parameter(&self.width_share));
        let width = k.scale(demand, share);
        let none = k.zero();
        let ceiling = k.smooth_max(demand, none, width);
        let short = k.subtract(demand, allowed);
        let shortfall = k.smooth_max(short, none, width);
        k.subtract(ceiling, shortfall)
    }
}

/// Each bed's cells burn glucose, `glucose + 6 O2 -> 6 CO2 + 6 H2O`, and fatty acids, `fatty acid + 23 O2 -> 16 CO2 +
/// 16 H2O`, each releasing its energy into the bed's heat. The glucose burn takes a share `g` of the bed's oxygen rate
/// and the fatty acid burn the rest, so the share fixes the respiratory quotient at `g + 16 (1 - g) / 23`. Given line
/// 78, the demand of the heart's beds also carries the oxygen of the heart's work, and given line 84 the muscle beds'
/// carries the work of breathing's, since the pump is skeletal muscle. Given arrow 87, the muscle beds' demand also
/// carries shivering's oxygen, `D_shiv` times the shiver drive `s` (research 12, Answer table, row "Shivering"), so
/// there `D = D_bed + per W_breath + D_shiv s`. Shivering's heat is the energy of the bed's own burns: no law writes a
/// heat. No other bed reads any of the three.
pub fn burn<'b>(
    laws: &mut FragmentBuilder<'b, Metabolism>,
    cells: &CellOxygen<'b>,
    work: Option<MyocardialWorkAndBedFlow<Reads<'b, Metabolism>>>,
    breathing: Option<WorkOfBreathing<Reads<'b, Metabolism>>>,
    shiver: Option<ShiverDrive<Reads<'b, Metabolism>>>,
    pump: Option<BedPumpWork<'b>>,
) -> Result<(), AdmissionError> {
    let class = RateClass::new(RateBand::Reflex, BURN_NS)?;
    let key = ParameterKey::new;
    let per = (work.is_some() || breathing.is_some() || pump.is_some()).then(|| {
        laws.parameter::<Quotient<Oxygen, Energy>>(key("mt.oxygen-per-energy"), Admissible::positive())
    });
    let rate = OxygenRate {
        cells,
        demand: laws.site_parameter(key("mt.oxygen-demand"), Admissible::nonnegative()),
        reach: laws.site_parameter(key("mt.oxygen-reach"), Admissible::positive()),
        width_share: laws.site_parameter(key("mt.oxygen-rate-width-share"), Admissible::positive()),
        work: work.zip(per.as_ref()).map(|(line, per)| {
            laws.site_term("heart's work oxygen", |mut k| {
                let (power, per) = (k.read(&line.myocardial_work), k.parameter(per));
                let product = k.multiply(power, per);
                let oxygen = k.as_dimension(product);
                k.finish_term(oxygen)
            })
        }),
        breathing: breathing.zip(per.as_ref()).map(|(line, per)| {
            laws.site_term("breathing work oxygen", |mut k| {
                let (power, per) = (k.read(&line.work_of_breathing), k.parameter(per));
                let product = k.multiply(power, per);
                let oxygen = k.as_dimension(product);
                k.finish_term(oxygen)
            })
        }),
        shivering: shiver.map(|line| {
            let most: SiteParameter<'b, Metabolism, Beds<Muscle>, Rate<Oxygen>> =
                laws.site_parameter(key("mt.shiver-demand"), Admissible::nonnegative());
            laws.site_term("shiver oxygen", |mut k| {
                let (drive, most) = (k.read(&line.shiver_drive), k.site_parameter(&most));
                let oxygen = k.scale(most, drive);
                k.finish_term(oxygen)
            })
        }),
        pump: pump.zip(per.as_ref()).map(|(read, per)| {
            laws.site_term("pump work oxygen", |mut k| {
                let power = read.at_bed(&mut k);
                let per = k.parameter(per);
                let product = k.multiply(power, per);
                let oxygen = k.as_dimension(product);
                k.finish_term(oxygen)
            })
        }),
    };
    let share: SiteKey<'b, Dimensionless> =
        laws.site_parameter(key("mt.glucose-share"), Admissible::unit_interval());
    let at = Space::Cells;
    let glucose = laws.reaction::<CapillaryBed, Oxygen, 6>(
        "glucose burn",
        Proportions::<Oxygen, 6>::using(at)
            .uses::<Glucose, 1>(at)
            .makes::<CarbonDioxide, 6>(at)
            .makes::<Water, 6>(at)
            .energy_into(Space::Thermal),
    );
    let fat = laws.reaction::<CapillaryBed, Oxygen, 23>(
        "fatty acid burn",
        Proportions::<Oxygen, 23>::using(at)
            .uses::<FattyAcids, 1>(at)
            .makes::<CarbonDioxide, 16>(at)
            .makes::<Water, 16>(at)
            .energy_into(Space::Thermal),
    );
    let glucose_rate = laws.site_kernel(|mut k| {
        let (oxygen, share) = (rate.at(&mut k), k.site_parameter(&share));
        let value = k.scale(oxygen, share);
        k.finish(value, laws.every_mode(), class)
    });
    laws.react_at(&glucose, glucose_rate);
    let fat_rate = laws.site_kernel(|mut k| {
        let (oxygen, share) = (rate.at(&mut k), k.site_parameter(&share));
        let glucose = k.scale(oxygen, share);
        let value = k.subtract(oxygen, glucose);
        k.finish(value, laws.every_mode(), class)
    });
    laws.react_at(&fat, fat_rate);
    lactate(laws, &rate, class)
}

/// A smooth maximum of any width would split glucose at rest, so the split's maximum has no width and is exact.
fn lactate<'b>(
    laws: &mut FragmentBuilder<'b, Metabolism>,
    rate: &OxygenRate<'_, 'b>,
    class: RateClass,
) -> Result<(), AdmissionError> {
    let key = ParameterKey::new;
    let per_short: SiteKey<'b, Quotient<Glucose, Oxygen>> =
        laws.site_parameter(key("mt.glucose-per-oxygen-short"), Admissible::nonnegative());
    let speed: SiteKey<'b, Rate<Dimensionless>> =
        laws.site_parameter(key("mt.lactate-burn-speed"), Admissible::nonnegative());
    let half: SiteKey<'b, Pressure> =
        laws.site_parameter(key("mt.lactate-burn-half-pressure"), Admissible::positive());
    let per_lactate: SiteKey<'b, Quotient<Oxygen, Lactate>> =
        laws.site_parameter(key("mt.oxygen-per-lactate"), Admissible::positive());
    let at = Space::Cells;
    let glycolysis = laws.reaction::<CapillaryBed, Glucose, 1>(
        "glycolysis",
        Proportions::<Glucose>::using(at)
            .makes::<Lactate, 2>(at)
            .energy_into(Space::Thermal),
    );
    let burned = laws.reaction::<CapillaryBed, Lactate, 1>(
        "lactate burn",
        Proportions::<Lactate>::using(at)
            .uses::<Oxygen, 3>(at)
            .makes::<CarbonDioxide, 3>(at)
            .makes::<Water, 3>(at)
            .energy_into(Space::Thermal),
    );
    let split = laws.site_kernel(|mut k| {
        let (oxygen, demand) = (rate.at(&mut k), rate.demand(&mut k));
        let gap = k.subtract(demand, oxygen);
        let none = k.zero();
        let short = k.smooth_max(gap, none, none);
        let per = k.site_parameter(&per_short);
        let glucose = k.multiply(short, per);
        let value = k.as_dimension(glucose);
        k.finish(value, laws.every_mode(), class)
    });
    laws.react_at(&glycolysis, split);
    let held = burned.amount::<Lactate>();
    let burn_rate = laws.site_kernel(|mut k| {
        let (held, none, speed) = (k.at_site(&held), k.zero(), k.site_parameter(&speed));
        let first_order = k.relax(held, none, speed);
        let (pressure, half) = (rate.cells.pressure(&mut k), k.site_parameter(&half));
        let reach = k.add(pressure, half);
        let share = k.divide(pressure, reach);
        let share = k.as_dimension(share);
        let value = k.scale(first_order, share);
        k.finish(value, laws.every_mode(), class)
    });
    laws.react_at(&burned, burn_rate);
    let debt: OxygenDebtPerBed<Defines<'b, Metabolism>> = laws.emit();
    let held = burned.amount::<Lactate>();
    let owed = laws.site_kernel(|mut k| {
        let (held, per) = (k.at_site(&held), k.site_parameter(&per_lactate));
        let oxygen = k.multiply(per, held);
        let value = k.as_dimension(oxygen);
        k.finish(value, laws.every_mode(), class)
    });
    laws.define_at(&debt.oxygen_debt_per_bed, owed);
    Ok(())
}

/// Each bed's heat passes to the core store first order, `J = E k`, at one speed for every bed.
pub fn bed_heat<'b>(
    laws: &mut FragmentBuilder<'b, Metabolism>,
    ports: &MetabolismPorts<'b>,
) -> Result<(), AdmissionError> {
    let class = RateClass::new(RateBand::Reflex, BURN_NS)?;
    let route = ports.bed_heat(laws);
    let held = route.from_amount::<Energy>();
    let speed: SiteKey<'b, Rate<Dimensionless>> =
        laws.site_parameter(ParameterKey::new("mt.bed-heat-speed"), Admissible::nonnegative());
    let rate = laws.site_kernel(|mut k| {
        let (held, zero, speed) = (k.at_site(&held), k.zero(), k.site_parameter(&speed));
        let value = k.relax(held, zero, speed);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer_at(&route, rate);
    Ok(())
}
