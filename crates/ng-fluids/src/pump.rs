use ng_contract::*;

struct PumpParams<'b> {
    vmax: SiteParameter<'b, Fluids, CapillaryBed, Rate<Potassium>>,
    km_k: SiteParameter<'b, Fluids, CapillaryBed, Concentration<Potassium>>,
    km_na: SiteParameter<'b, Fluids, CapillaryBed, Concentration<Sodium>>,
    na_per_k: Parameter<'b, Fluids, Dimensionless>,
    energy_per_k: Parameter<'b, Fluids, Quotient<Energy, Potassium>>,
    leak_k: SiteParameter<'b, Fluids, CapillaryBed, Quotient<Rate<Potassium>, Concentration<Potassium>>>,
    leak_na_per_k: SiteParameter<'b, Fluids, CapillaryBed, Dimensionless>,
    sodium_per_potassium: Parameter<'b, Fluids, Quotient<Sodium, Potassium>>,
    charge_restore: Parameter<'b, Fluids, Quotient<Rate<Potassium>, Concentration<Charge>>>,
}

struct MembraneRoutes<'b> {
    water: SiteRoute<'b, Fluids, CapillaryBed, Water>,
    potassium: SiteRoute<'b, Fluids, CapillaryBed, Potassium>,
    sodium: SiteRoute<'b, Fluids, CapillaryBed, Sodium>,
}

struct MembraneFlux<'b, 'k> {
    exchange: Expr<'b, 'k, Fluids, Rate<Potassium>>,
    restore_k: Expr<'b, 'k, Fluids, Rate<Potassium>>,
    restore_na_in_k: Expr<'b, 'k, Fluids, Rate<Potassium>>,
}

fn concentration<'b, 'k, Q: Substance>(
    k: &mut Kernel<'b, 'k, Fluids, CapillaryBed>,
    amount: &ReadPort<'b, Fluids, PerSite<CapillaryBed, Q>>,
    water: &ReadPort<'b, Fluids, PerSite<CapillaryBed, Water>>,
) -> Expr<'b, 'k, Fluids, Concentration<Q>> {
    let held = k.at_site(amount);
    let w = k.at_site(water);
    let vol = k.volume(w);
    let ratio = k.divide(held, vol);
    k.as_dimension::<_, Concentration<Q>>(ratio)
}

fn half_gate<'b, 'k, Q: Substance>(
    k: &mut Kernel<'b, 'k, Fluids, CapillaryBed>,
    conc: Expr<'b, 'k, Fluids, Concentration<Q>>,
    half: Expr<'b, 'k, Fluids, Concentration<Q>>,
) -> Expr<'b, 'k, Fluids, Dimensionless> {
    let den = k.add(half, conc);
    let frac = k.divide(conc, den);
    k.as_dimension::<_, Dimensionless>(frac)
}

fn gated_pump_rate<'b, 'k>(
    k: &mut Kernel<'b, 'k, Fluids, CapillaryBed>,
    params: &PumpParams<'b>,
    c_ki: Expr<'b, 'k, Fluids, Concentration<Potassium>>,
    c_nac: Expr<'b, 'k, Fluids, Concentration<Sodium>>,
) -> Expr<'b, 'k, Fluids, Rate<Potassium>> {
    let km_k = k.site_parameter(&params.km_k);
    let k_gate = half_gate(k, c_ki, km_k);
    let km_na = k.site_parameter(&params.km_na);
    let na_gate = half_gate(k, c_nac, km_na);
    let vmax = k.site_parameter(&params.vmax);
    let after_k = k.scale(vmax, k_gate);
    k.scale(after_k, na_gate)
}

/// Regularized electroneutral sodium-potassium exchange across the cell membrane paired with a two-sided Michaelis-gated electrostatic
/// restoring current that keeps intracellular `Na+ + K+` attracted to fixed `CellAnion`. On the neutral manifold
/// `c_Na,c + c_K,c == c_A,c` the restoring current vanishes and local ion current cancels identically; `paid_pump_work`
/// charges gross pump energy even at resting steady state.
fn membrane_flux<'b, 'k>(
    k: &mut Kernel<'b, 'k, Fluids, CapillaryBed>,
    params: &PumpParams<'b>,
    routes: &MembraneRoutes<'b>,
) -> MembraneFlux<'b, 'k> {
    let w_int = routes.water.from_amount::<Water>();
    let w_cell = routes.water.to_amount::<Water>();
    let c_ki = concentration(k, &routes.potassium.from_amount::<Potassium>(), &w_int);
    let c_kc = concentration(k, &routes.potassium.to_amount::<Potassium>(), &w_cell);
    let c_nai = concentration(k, &routes.sodium.from_amount::<Sodium>(), &w_int);
    let c_nac = concentration(k, &routes.sodium.to_amount::<Sodium>(), &w_cell);
    let c_ac = concentration(k, &routes.water.to_amount::<CellAnion>(), &w_cell);

    let j_p = gated_pump_rate(k, params, c_ki, c_nac);
    let rho = k.site_parameter(&params.leak_na_per_k);
    let r = k.parameter(&params.na_per_k);
    let p_k = k.site_parameter(&params.leak_k);
    let km_k = k.site_parameter(&params.km_k);
    let km_na = k.site_parameter(&params.km_na);
    let p_cap = k.parameter(&params.charge_restore);

    let q_ki = k.as_dimension::<_, Concentration<Charge>>(c_ki);
    let q_kc = k.as_dimension::<_, Concentration<Charge>>(c_kc);
    let q_nai = k.as_dimension::<_, Concentration<Charge>>(c_nai);
    let q_nac = k.as_dimension::<_, Concentration<Charge>>(c_nac);
    let q_ac = k.as_dimension::<_, Concentration<Charge>>(c_ac);
    let q_km = k.as_dimension::<_, Concentration<Charge>>(km_k);

    let rho_q_nai = k.scale(q_nai, rho);
    let rho_q_nac = k.scale(q_nac, rho);
    let active_den = k.add(q_ki, rho_q_nai);
    let den = k.add(active_den, q_km);

    let w_ki_raw = k.divide(q_ki, den);
    let w_ki = k.as_dimension::<_, Dimensionless>(w_ki_raw);
    let w_nai_raw = k.divide(rho_q_nai, den);
    let w_nai = k.as_dimension::<_, Dimensionless>(w_nai_raw);
    let w_nac_raw = k.divide(rho_q_nac, den);
    let w_nac = k.as_dimension::<_, Dimensionless>(w_nac_raw);

    let r_w_ki = k.scale(w_ki, r);
    let pump_weight = k.add(w_nai, r_w_ki);
    let pump_term = k.scale(j_p, pump_weight);

    let in_drive = k.scale(c_ki, w_nac);
    let out_drive = k.scale(c_kc, w_nai);
    let leak_diff = k.subtract(in_drive, out_drive);
    let leak_raw = k.multiply(p_k, leak_diff);
    let leak_term = k.as_dimension::<_, Rate<Potassium>>(leak_raw);

    let exchange = k.add(pump_term, leak_term);

    let q_cat = k.add(q_nac, q_kc);
    let q_diff = k.subtract(q_ac, q_cat);
    let cap_raw = k.multiply(p_cap, q_diff);
    let cap_base = k.as_dimension::<_, Rate<Potassium>>(cap_raw);

    let k_i_gate = half_gate(k, c_ki, km_k);
    let k_c_gate = half_gate(k, c_kc, km_k);
    let g_k = k.scale(k_i_gate, k_c_gate);
    let na_c_gate = half_gate(k, c_nac, km_na);
    let na_i_gate = half_gate(k, c_nai, km_na);
    let g_na = k.scale(na_c_gate, na_i_gate);

    let restore_k = k.scale(cap_base, g_k);
    let restore_na_in_k = k.scale(cap_base, g_na);

    MembraneFlux {
        exchange,
        restore_k,
        restore_na_in_k,
    }
}

pub(crate) fn declare<'b>(
    fl: &mut FragmentBuilder<'b, Fluids>,
    ports: &FluidsPorts<'b>,
    water: SiteRoute<'b, Fluids, CapillaryBed, Water>,
    class: RateClass,
) {
    let key = ParameterKey::new;
    let params = PumpParams {
        vmax: fl
            .site_parameter::<CapillaryBed, Rate<Potassium>>(key("fl.pump-vmax"), Admissible::nonnegative()),
        km_k: fl.site_parameter::<CapillaryBed, Concentration<Potassium>>(
            key("fl.pump-km"),
            Admissible::positive(),
        ),
        km_na: fl.site_parameter::<CapillaryBed, Concentration<Sodium>>(
            key("fl.pump-na-half"),
            Admissible::positive(),
        ),
        na_per_k: fl.parameter::<Dimensionless>(key("fl.pump-na-per-k"), Admissible::positive()),
        energy_per_k: fl
            .parameter::<Quotient<Energy, Potassium>>(key("fl.pump-energy-per-k"), Admissible::positive()),
        leak_k: fl.site_parameter::<CapillaryBed, Quotient<Rate<Potassium>, Concentration<Potassium>>>(
            key("fl.leak-k"),
            Admissible::nonnegative(),
        ),
        leak_na_per_k: fl.site_parameter::<CapillaryBed, Dimensionless>(
            key("fl.leak-na-per-k"),
            Admissible::nonnegative(),
        ),
        sodium_per_potassium: fl
            .parameter::<Quotient<Sodium, Potassium>>(key("fl.sodium-per-potassium"), Admissible::positive()),
        charge_restore: fl.parameter::<Quotient<Rate<Potassium>, Concentration<Charge>>>(
            key("fl.pump-charge-restore"),
            Admissible::positive(),
        ),
    };
    let routes = MembraneRoutes {
        water,
        potassium: ports.cell_membrane::<CapillaryBed, Potassium>(fl),
        sodium: ports.cell_membrane::<CapillaryBed, Sodium>(fl),
    };
    let paid = ports.paid_pump_work(fl);

    let k_rate = fl.site_kernel(|mut k| {
        let flux = membrane_flux(&mut k, &params, &routes);
        let j_k = k.add(flux.exchange, flux.restore_k);
        k.finish(j_k, fl.every_mode(), class)
    });
    fl.transfer_at(&routes.potassium, k_rate);

    let na_rate = fl.site_kernel(|mut k| {
        let flux = membrane_flux(&mut k, &params, &routes);
        let unit = k.parameter(&params.sodium_per_potassium);
        let exch_raw = k.multiply(flux.exchange, unit);
        let exch_na = k.as_dimension::<_, Rate<Sodium>>(exch_raw);
        let cap_raw = k.multiply(flux.restore_na_in_k, unit);
        let cap_na = k.as_dimension::<_, Rate<Sodium>>(cap_raw);
        let j_na = k.subtract(cap_na, exch_na);
        k.finish(j_na, fl.every_mode(), class)
    });
    fl.transfer_at(&routes.sodium, na_rate);

    let pump_power = fl.site_kernel(|mut k| {
        let w_int = routes.water.from_amount::<Water>();
        let w_cell = routes.water.to_amount::<Water>();
        let c_ki = concentration(&mut k, &routes.potassium.from_amount::<Potassium>(), &w_int);
        let c_nac = concentration(&mut k, &routes.sodium.to_amount::<Sodium>(), &w_cell);
        let j_p = gated_pump_rate(&mut k, &params, c_ki, c_nac);
        let e_per_k = k.parameter(&params.energy_per_k);
        let product = k.multiply(j_p, e_per_k);
        let power = k.as_dimension::<_, Rate<Energy>>(product);
        k.finish(power, fl.every_mode(), class)
    });
    paid.post(fl, pump_power);
}
