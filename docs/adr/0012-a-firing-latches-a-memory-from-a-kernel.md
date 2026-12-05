# A firing latches a memory from a kernel

At breath onset the controller samples the product of the nominal peak parameter and the current algebraic drive scale. The model default for native-contract 87 is a `LatchedSlot` (opt3), a nonmaterial memory that only a firing can write after admission. Each continuous stage copies the accepted target bits, so the target stays fixed between firings while the pump drive approaches it under its continuous law during inspiration.

## Considered options

- `Guard::setting` (opt1) writes an ordinary `StateSlot`. It needs continuous laws to hold the target between firings. When a plain setter writes the same bits again, dropping its receipt leaves no durable witness specific to that write. The sealed image still carries the modes and firing flags.
- `FiringUpdate` (opt2) lets one memory evolve continuously and jump at a firing. Its sparse history keeps the row and sampled bits, so it cannot distinguish two setters writing the same bits to that row. Chaining `resetting(&x).resetting(&y)` on distinct slots starting at `(2, 3)` gives `(0, 0)`. The existing `Guard::resetting` keeps only the last target, so the same chain gives `(2, 0)` in opt1. Opt2 refuses a duplicate destination with `FiringConflict`.

## Consequences

- `FragmentBuilder::latched` declares the slot and its admissible set. `Guard::latching` and `HazardGuard::latching` take a `PureKernel` in the slot's unit. This boundary expression can read a `RowKind::Algebraic` value at the verified step end. All setters on one landing sample that same endpoint before any reset, transition or new draw. A sample outside its set gives `TrialDomain` and refuses the whole landing. Other laws read the held value with `Kernel::latched`.
- Compile refuses a setter that reads its own destination, even through a discarded read (`SelfReadingLatch`). An algebraic law may read a latch with no writer or discard a read of a latch with a writer. Compile gives `AlgebraicReadsLatch` only when the residual depends on a latch with a writer, since a firing could invalidate the solution.
- Two setters for one row must leave distinct modes of the same placed variable (`ConcurrentLatch`). Writing a held stand-in gives `HeldLatchTarget`. A setter that reads a held pool, field, local slot or route drive gives `HeldLatchRead`, even if it discards the read.
- Binding a latch without a packet start gives `UninitializedLatch`. In periodic admission a plain setter at a leg opening samples the preceding endpoint before resets. A leg without a write carries the preceding leg's closing value, including at the wrap. If no setter writes the latch anywhere in the period, the packet start supplies the opening value. If the drive frames differ across a setter's firing, admission returns `Inconsistent` for its destination.
- For an instant anchor, `bind` first requires the continuous row to be an amount moved by a law or to depend on such an amount or a drive (`reads_the_body`). A parameter-only latch gives `AnchorOnParameters`. Binding then checks the single rate selected for the row's block at compile time and the rate of every setter targeting that block. If any is in `RateBand::Wave` or `RateBand::Beat`, binding gives `InstantOnPulsatile`. Each setter contributes its `RateClass` to the block, whose shortest interval caps the step. A 1 ms `Reflex` writer sets that cap even when a 2 ms pulsatile writer triggers the refusal.
- Each history link seals a count and the last sampled bits for each setter. A write of the same bits increments the count. A checkpoint at the firing resumes with those bits and the write counted once.

In the full synthetic assembly, the rate-only base and all three sampled-depth prototypes had the same largest solver block. Its 684 rows comprised 493 amount rows, 182 algebraic rows and 9 memory rows. Across all blocks, each compiled elimination plan had a structural count of 41,576 multiply-adds (MACs) for factorization. The paired benchmark measured total cost in million instructions per simulated second.

| base | opt1 | opt2 | opt3 | base-end |
|---:|---:|---:|---:|---:|
| 1,837.8 | 1,838.0 | 1,838.3 | 1,837.0 | 1,837.8 |

With two breath setters, compact-link storage grew by +32.00 B/step on average. The measured increase was +439,417 B/min (+0.05698%) over the simulated minute, including one extra accepted step.
