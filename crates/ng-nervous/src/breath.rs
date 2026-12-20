use ng_contract::catalog::{Defines, RespiratoryDrive};
use ng_contract::*;

type Bound<'b, U> = Parameter<'b, Nervous, U>;
type Memory<'b> = StateSlot<'b, Nervous, Dimensionless>;
type Factor<'b, 'k> = Expr<'b, 'k, Nervous, Dimensionless>;

/// One breath is a pass of the phase through inspiration's length, while the pump drive rises toward its
/// peak, and then expiration's, while it falls. Two positive lengths leave every breath room to end.
/// Admission solves one heartbeat, and a phase that ran free could not return to itself inside one, so the
/// body admits in `rest`, where the phase rests at zero, the drive at the breath's mean and the mixing share
/// at the rest share, and a hazard starts the first breath.
/// The drive scale moves the breath's rate and its depth by `Split`'s two factors. The phase's speed takes the rate
/// factor at the instant. A peak that read the depth factor at the instant would put the path from the gases to the
/// pump's pressure in the solver's largest block, so the peak is a latch: the breath's start and each breath edge set
/// it to `ns.drive-peak` times the depth factor, and one breath rises toward one peak.
/// The mixing share rides line 86: the respiratory card's mixing exchange carries the breath's mean ventilation while
/// the breath rests, and only the breath's modes say when it starts.
/// The ventilation scale rides line 86 beside it, for the lining's feed. A field that carried the drive scale itself
/// would close a loop from the lung's gas through the drive scale back to the lining, and the loop's rows would join
/// the solver's largest block, so a latch takes the drive scale at the breath's start and at each breath edge. No
/// algebraic row may read a latch a firing writes, so the ventilation scale is a memory that follows the latch.
pub(crate) fn breathe<'b>(
    laws: &mut FragmentBuilder<'b, Nervous>,
    scale: &AlgebraicSlot<'b, Nervous, Dimensionless>,
) -> Result<Memory<'b>, AdmissionError> {
    let class = RateClass::new(RateBand::Beat, 1_000_000_000)?;
    let Breath {
        drive,
        share,
        ventilation,
    } = Breath::declare(laws, scale, class)?;
    let line: RespiratoryDrive<Defines<'b, Nervous>> = laws.emit();
    for (field, memory) in [
        (&line.mixing_share, &share),
        (&line.ventilation_scale, &ventilation),
    ] {
        let carried = laws.kernel(|mut k| {
            let value = k.state(memory);
            k.finish(value, laws.every_mode(), class)
        });
        laws.define(field, carried);
    }
    Ok(drive)
}

struct Breath<'b> {
    drive: Memory<'b>,
    share: Memory<'b>,
    ventilation: Memory<'b>,
}

impl<'b> Breath<'b> {
    fn declare(
        laws: &mut FragmentBuilder<'b, Nervous>,
        scale: &AlgebraicSlot<'b, Nervous, Dimensionless>,
        class: RateClass,
    ) -> Result<Self, AdmissionError> {
        let key = ParameterKey::new;
        let [rest, inspiration, expiration] = laws.modes("breath", ["rest", "inspiration", "expiration"]);
        let phase = laws.state::<Dimensionless>("breath phase", Admissible::nonnegative());
        let drive = laws.state::<Dimensionless>("pump drive", Admissible::nonnegative());
        let share = laws.state::<Dimensionless>("mixing share", Admissible::unit_interval());
        let hazard = laws.state::<Dimensionless>("breath start", Admissible::nonnegative());
        let sampled = laws.latched::<Dimensionless>("latched drive scale", Admissible::positive());
        let latched_peak = laws.latched::<Dimensionless>("latched drive peak", Admissible::positive());
        let ventilation = laws.state::<Dimensionless>("ventilation scale", Admissible::positive());
        let speed = |laws: &mut FragmentBuilder<'b, Nervous>, name| -> Bound<'b, Rate<Dimensionless>> {
            laws.parameter(key(name), Admissible::positive())
        };
        let rate = speed(laws, "ns.breath-rate");
        let rise = speed(laws, "ns.drive-rise");
        let fall = speed(laws, "ns.drive-fall");
        let settle = speed(laws, "ns.rest-speed");
        let mixing_fall = speed(laws, "ns.share-fall");
        let start = laws.parameter::<Rate<Dimensionless>>(key("ns.breath-start"), Admissible::nonnegative());
        let inspiration_length =
            laws.parameter::<Dimensionless>(key("ns.inspiration-length"), Admissible::positive());
        let expiration_length =
            laws.parameter::<Dimensionless>(key("ns.expiration-length"), Admissible::positive());
        let peak = laws.parameter::<Dimensionless>(key("ns.drive-peak"), Admissible::positive());
        let rest_drive = laws.parameter::<Dimensionless>(key("ns.rest-drive"), Admissible::nonnegative());
        let rest_share = laws.parameter::<Dimensionless>(key("ns.rest-share"), Admissible::unit_interval());
        let split = Split::declare(laws);
        let dice = laws.stream("breath dice");

        let advance = laws.kernel(|mut k| {
            let zero = k.zero();
            let value = toward(&mut k, zero, &phase, &settle);
            k.finish(value, rest.only(), class)
        });
        laws.memory_rate(&phase, advance);
        let held = laws.kernel(|mut k| {
            let target = k.parameter(&rest_drive);
            let value = toward(&mut k, target, &drive, &settle);
            k.finish(value, rest.only(), class)
        });
        laws.memory_rate(&drive, held);
        let mixed = laws.kernel(|mut k| {
            let target = k.parameter(&rest_share);
            let value = toward(&mut k, target, &share, &settle);
            k.finish(value, rest.only(), class)
        });
        laws.memory_rate(&share, mixed);
        let accrue = laws.kernel(|mut k| {
            let value = k.parameter(&start);
            k.finish(value, rest.only(), class)
        });
        laws.memory_rate(&hazard, accrue);
        let follow = laws.kernel(|mut k| {
            let target = k.latched(&sampled);
            // The follower's speed is the rest speed, a model default with no source.
            let value = toward(&mut k, target, &ventilation, &settle);
            k.finish(value, laws.every_mode(), class)
        });
        laws.memory_rate(&ventilation, follow);

        let rising = laws.kernel(|mut k| {
            let (target, now, speed) = (k.latched(&latched_peak), k.state(&drive), k.parameter(&rise));
            let value = k.relax(target, now, speed);
            k.finish(value, inspiration.only(), class)
        });
        laws.memory_rate(&drive, rising);
        let falling = laws.kernel(|mut k| {
            let (target, now, speed) = (k.zero(), k.state(&drive), k.parameter(&fall));
            let value = k.relax(target, now, speed);
            k.finish(value, expiration.only(), class)
        });
        laws.memory_rate(&drive, falling);
        for mode in [&inspiration, &expiration] {
            let advance = laws.kernel(|mut k| {
                let (rate, scale) = (k.parameter(&rate), k.algebraic(scale));
                let factor = split.rate(&mut k, scale);
                let value = k.scale(rate, factor);
                k.finish(value, mode.only(), class)
            });
            laws.memory_rate(&phase, advance);
            let unmixed = laws.kernel(|mut k| {
                let (target, now, speed) = (k.zero(), k.state(&share), k.parameter(&mixing_fall));
                let value = k.relax(target, now, speed);
                k.finish(value, mode.only(), class)
            });
            laws.memory_rate(&share, unmixed);
            let spent = laws.kernel(|mut k| {
                let value = k.zero();
                k.finish(value, mode.only(), class)
            });
            laws.memory_rate(&hazard, spent);
        }

        let past_inspiration = laws.kernel(|mut k| {
            let (now, end) = (k.state(&phase), k.parameter(&inspiration_length));
            let gap = k.subtract(now, end);
            k.finish(gap, inspiration.only(), class)
        });
        laws.event(Guard::new(
            past_inspiration,
            Crossing::Rising,
            inspiration.to(&expiration)?,
        ));
        let past_breath = laws.kernel(|mut k| {
            let (now, first, second) = (
                k.state(&phase),
                k.parameter(&inspiration_length),
                k.parameter(&expiration_length),
            );
            let end = k.add(first, second);
            let gap = k.subtract(now, end);
            k.finish(gap, expiration.only(), class)
        });
        let [(scale_at_edge, peak_at_edge), (scale_at_start, peak_at_start)] =
            [&expiration, &rest].map(|leaving| {
                let sample = laws.kernel(|mut k| {
                    let value = k.algebraic(scale);
                    k.finish(value, leaving.only(), class)
                });
                let target = laws.kernel(|mut k| {
                    let (peak, scale) = (k.parameter(&peak), k.algebraic(scale));
                    let depth = split.depth(&mut k, scale);
                    let value = k.scale(peak, depth);
                    k.finish(value, leaving.only(), class)
                });
                (sample, target)
            });
        laws.event(
            Guard::new(past_breath, Crossing::Rising, expiration.to(&inspiration)?)
                .resetting(&phase)
                .latching(&sampled, scale_at_edge)
                .latching(&latched_peak, peak_at_edge),
        );
        laws.rhythm(&phase);
        laws.hazard(
            HazardGuard::new(&hazard, &dice, rest.to(&inspiration)?)
                .latching(&sampled, scale_at_start)
                .latching(&latched_peak, peak_at_start),
        );
        Ok(Self {
            drive,
            share,
            ventilation,
        })
    }
}

/// Research 23's ranges form, after Clark and von Euler 1972 (Table 1, p. 288), splits the drive scale `C` into a rate
/// factor `R` and a depth factor `D` with `R D = C`. Up to the bend `b` depth carries the drive. Above it depth is
/// `D_2(C) = (a + sqrt(a^2 + 4 (b - a) C)) / 2`, with `a` the intercept, and the rate takes what is left:
/// `R(C) = smooth_max(1, C / D_2(C), w)` and `D(C) = C / R(C)`. The bend stands above the intercept, so the root's
/// argument is positive at every positive drive scale.
/// The contract has no square root, so the root is `exp(ln(x) / 2)`. Its one literal is zero, so one, two and four come
/// from `ns.unit`, never from a parameter a packet may move off one.
struct Split<'b> {
    unit: Bound<'b, Dimensionless>,
    bend: Bound<'b, Dimensionless>,
    intercept: Bound<'b, Dimensionless>,
    width: Bound<'b, Dimensionless>,
}

impl<'b> Split<'b> {
    fn declare(laws: &mut FragmentBuilder<'b, Nervous>) -> Self {
        let key = ParameterKey::new;
        Self {
            unit: laws.parameter(key("ns.unit"), Admissible::positive()),
            bend: laws.parameter(key("ns.breath-split-bend"), Admissible::positive()),
            intercept: laws.parameter(key("ns.breath-split-intercept"), Admissible::nonnegative()),
            width: laws.parameter(key("ns.breath-split-width"), Admissible::positive()),
        }
    }

    fn rate<'k>(&self, k: &mut Kernel<'b, 'k, Nervous>, scale: Factor<'b, 'k>) -> Factor<'b, 'k> {
        let (one, bend, intercept, width) = (
            k.parameter(&self.unit),
            k.parameter(&self.bend),
            k.parameter(&self.intercept),
            k.parameter(&self.width),
        );
        let two = k.add(one, one);
        let four = k.add(two, two);
        let square = k.scale(intercept, intercept);
        let span = k.subtract(bend, intercept);
        let span = k.scale(span, four);
        let risen = k.scale(span, scale);
        let argument = k.add(square, risen);
        let log = k.ln(argument);
        let half = k.divide(log, two);
        let half = k.as_dimension(half);
        let root = k.exp(half);
        let sum = k.add(intercept, root);
        let above = k.divide(sum, two);
        let above: Factor<'b, 'k> = k.as_dimension(above);
        let ratio = k.divide(scale, above);
        let ratio = k.as_dimension(ratio);
        k.smooth_max(one, ratio, width)
    }

    fn depth<'k>(&self, k: &mut Kernel<'b, 'k, Nervous>, scale: Factor<'b, 'k>) -> Factor<'b, 'k> {
        let rate = self.rate(k, scale);
        let depth = k.divide(scale, rate);
        k.as_dimension(depth)
    }
}

fn toward<'b, 'k>(
    k: &mut Kernel<'b, 'k, Nervous>,
    target: Expr<'b, 'k, Nervous, Dimensionless>,
    slot: &Memory<'b>,
    speed: &Bound<'b, Rate<Dimensionless>>,
) -> Expr<'b, 'k, Nervous, Rate<Dimensionless>> {
    let (now, speed) = (k.state(slot), k.parameter(speed));
    k.relax(target, now, speed)
}
