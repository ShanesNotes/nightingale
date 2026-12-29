use crate::shared::{binding, effect, in_plasma, sites};
use ng_contract::*;

/// Angiotensin II, aldosterone and the natriuretic peptide each bind and act as vasopressin does: mass action on the
/// plasma's concentration at every blood site whose schema gives the hormone a bound pool, and research 02's effect of
/// that occupancy (research 14, 'The receptor layer carries every hormone's action'). A receptor's kind is its site:
/// AT1 at the adrenal and in the kidney, the mineralocorticoid receptor and the peptide's receptor A at the tubule.
pub(crate) fn declare<'b>(
    laws: &mut FragmentBuilder<'b, Receptor>,
    ports: &ReceptorPorts<'b>,
    class: RateClass,
) {
    hormone::<AngiotensinII>(
        laws,
        ports,
        [
            "rc.angiotensin-ii-sites",
            "rc.angiotensin-ii-on",
            "rc.angiotensin-ii-off",
            "rc.angiotensin-ii-efficacy",
        ],
        class,
    );
    hormone::<Aldosterone>(
        laws,
        ports,
        [
            "rc.aldosterone-sites",
            "rc.aldosterone-on",
            "rc.aldosterone-off",
            "rc.aldosterone-efficacy",
        ],
        class,
    );
    hormone::<NatriureticPeptide>(
        laws,
        ports,
        [
            "rc.natriuretic-peptide-sites",
            "rc.natriuretic-peptide-on",
            "rc.natriuretic-peptide-off",
            "rc.natriuretic-peptide-efficacy",
        ],
        class,
    );
}

fn hormone<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Receptor>,
    ports: &ReceptorPorts<'b>,
    [total, on, off, efficacy]: [&'static str; 4],
    class: RateClass,
) where
    Product<Affinity<Concentration<Q>>, Product<Concentration<Q>, Q>>: SameDimension<Rate<Q>>,
{
    let (route, total) = sites::<Blood, Q>(laws, ports, total);
    binding::<Blood, Q, Concentration<Q>>(laws, &route, &total, on, off, class, in_plasma);
    effect::<Blood, Q>(laws, ports, &route, &total, efficacy, class);
}
