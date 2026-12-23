use crate::shared::{binding, in_plasma};
use ng_contract::*;

pub(crate) fn declare<'b>(
    laws: &mut FragmentBuilder<'b, Receptor>,
    route: &SiteRoute<'b, Receptor, Blood, Vasopressin>,
    total: &SiteParameter<'b, Receptor, Blood, Vasopressin>,
    class: RateClass,
) {
    binding::<Blood, Vasopressin, Concentration<Vasopressin>>(
        laws,
        route,
        total,
        "rc.avp-on",
        "rc.avp-off",
        class,
        in_plasma,
    );
}
