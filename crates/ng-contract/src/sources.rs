use crate::body::Layout;
use crate::evaluate::{NamedCode, OperatorDomain, Undefined};
use crate::law::Op;
use crate::{AdmissibleSet, Compensated, CompiledBody, Context, LawName, RowId, SimTime};

/// A position in `CompiledBody::refusal_sources`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SourceId {
    index: usize,
}
impl SourceId {
    pub fn index(self) -> usize {
        self.index
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusalSource {
    /// A row's admissible set: an amount is nonnegative, and a slot takes its declared set.
    Row { row: RowId },
    /// A `divide` whose divisor must stay positive, so a step cannot jump a pole unseen.
    Divisor { law: LawName },
    /// A `ln` whose argument must stay positive.
    LogarithmArgument { law: LawName },
    /// An evaluation at a finite point that came back non-finite, such as an `exp` overflow.
    NonFinite { law: LawName },
}

pub(crate) fn refusal_sources(layout: &Layout) -> Vec<RefusalSource> {
    let mut sources: Vec<RefusalSource> = (layout.rows.iter())
        .map(|row| RefusalSource::Row { row: row.id() })
        .collect();
    let mut laws: Vec<LawName> = Vec::new();
    for program in &layout.programs {
        let variant = !program.code.origins.is_empty() && laws.contains(&program.law);
        if laws.last() != Some(&program.law) && !variant {
            laws.push(program.law);
        }
    }
    let guards = layout.guards.iter().map(|guard| &guard.code);
    let programs = layout.programs.iter().map(|p| &p.code);
    let codes = programs
        .chain(guards.clone())
        .chain(layout.setters.iter().map(|s| &s.code));
    let setters = layout.setters.iter().map(|set| set.slot(&layout.rows).law);
    let terms = codes.flat_map(|code| &code.origins).map(|&(_, term)| term);
    for law in setters.chain(terms) {
        if !laws.contains(&law) {
            laws.push(law);
        }
    }
    let programs = layout.codes().map(|(law, code)| NamedCode { law, code });
    for law in laws {
        let reads = |wanted: fn(&Op) -> bool| {
            let in_program =
                programs
                    .clone()
                    .filter(|program| program.law == law || !program.code.origins.is_empty())
                    .any(|program| {
                        program.code.ops.iter().enumerate().any(|(at, op)| {
                            wanted(op) && program.code.origin(at).unwrap_or(program.law) == law
                        })
                    });
            in_program
                || guards.clone().any(|code| {
                    code.origins
                        .iter()
                        .any(|&(at, origin)| origin == law && wanted(&code.ops[at]))
                })
        };
        if reads(|op| matches!(op, Op::Divide(_))) {
            sources.push(RefusalSource::Divisor { law });
        }
        if reads(|op| matches!(op, Op::Ln(_))) {
            sources.push(RefusalSource::LogarithmArgument { law });
        }
        sources.push(RefusalSource::NonFinite { law });
    }
    sources
}

impl CompiledBody {
    /// Rows first, in row order, then laws, in the order of their programs. Derived from the rows and
    /// programs, so not hashed apart.
    pub fn refusal_sources(&self) -> &[RefusalSource] {
        &self.sources
    }
    pub fn row_source(&self, row: RowId) -> SourceId {
        self.source_of(RefusalSource::Row { row })
    }
    pub(crate) fn undefined_source(&self, undefined: Undefined) -> SourceId {
        let Undefined { law, domain } = undefined;
        self.source_of(match domain {
            OperatorDomain::Divisor => RefusalSource::Divisor { law },
            OperatorDomain::LogarithmArgument => RefusalSource::LogarithmArgument { law },
            OperatorDomain::NonFinite => RefusalSource::NonFinite { law },
        })
    }
    fn source_of(&self, source: RefusalSource) -> SourceId {
        let index = self.sources.iter().position(|known| *known == source);
        SourceId {
            index: index.expect("each source a body can refuse on is derived from that body"),
        }
    }
}

impl AdmissibleSet {
    /// Whether a compensated value lies in the set, read on the exact pair and not its rounding.
    #[inline]
    pub fn holds(self, value: Compensated) -> bool {
        let one = Compensated::exact(1.0);
        value.is_finite()
            && match self {
                AdmissibleSet::Finite => true,
                AdmissibleSet::Nonnegative => Compensated::ZERO.at_most(value),
                AdmissibleSet::Positive => !value.at_most(Compensated::ZERO),
                AdmissibleSet::UnitInterval => Compensated::ZERO.at_most(value) && value.at_most(one),
            }
    }
}

/// An accepted value outside a law's `ValidityRange`: reported on the step, never refused.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValidityExcursion {
    pub(crate) law: LawName,
    pub(crate) context: Context,
    pub(crate) at: SimTime,
    pub(crate) side: ExcursionSide,
    pub(crate) value: Compensated,
}
impl ValidityExcursion {
    pub fn law(&self) -> LawName {
        self.law
    }
    pub fn context(&self) -> Context {
        self.context
    }
    pub fn at(&self) -> SimTime {
        self.at
    }
    pub fn side(&self) -> ExcursionSide {
        self.side
    }
    /// The kernel's value at the published state, in its canonical unit.
    pub fn value(&self) -> Compensated {
        self.value
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExcursionSide {
    Below,
    Above,
}
