# 34: The viscosity law and the plain edge read the contract's forms

Type: task
Status: resolved
Blocked by: ../../native-contract/issues/66-what-the-gas-loop-works-around.md

**Why.** Hematology's viscosity law writes `x^C - 1` as `exp(C ln x) - 1`, which loses its digits as the exponent `C` nears zero, and research 02's exponent passes zero. The check of nightingale#175 measured the hole: the law loses three digits at an exponent of 1e-3 and six at 1e-6, returns a wrong value with no refusal at exponents of 1e-15 to 1e-16, and is refused from 1e-17 down and from about -390. The plain edge's resistance `R0 (mu / mu_ref)` reads a reciprocal parameter, `cv.reference-viscosity-reciprocal`, because the contract had no viscosity over viscosity. [Native-contract 66](../../native-contract/issues/66-what-the-gas-loop-works-around.md) gives the contract `expm1` and that identity. At an exponent of -390 either form keeps 13.5 digits, so `expm1` does not help there.

- [x] The plain edge's resistance reads viscosity over its reference through `Quotient<Viscosity, Viscosity>`, and `cv.reference-viscosity-reciprocal` leaves the packet and the fixture
- [x] The viscosity law writes `x^C - 1` with `expm1`, with a test at the exponents native-contract 66 measured: 1e-3, 1e-6, 1e-15, 1e-17 and -390
- [x] `ng-validate/tests/operators.rs` lists `Expm1` among the operators the pinned body runs
- [x] The body's pins move once, with one sentence on why

## Answer

Hematology's viscosity law in `crates/ng-hematology/src/viscosity.rs` replaces `exp(power) - 1` with `k.expm1(power)` for both numerator and denominator, and the plain edge in `crates/ng-cardiovascular/src/circulation.rs` replaces `cv.reference-viscosity-reciprocal` with `cv.reference-viscosity` (`Viscosity`) divided via `k.divide(mu, reference)` as `Quotient<Viscosity, Viscosity>`. `cv.reference-viscosity-reciprocal` leaves `crates/ng-validate/src/body/packet.rs` and the tests under `crates/ng-validate/tests/`.

- **Test coverage:** `viscosity_uses_expm1_at_near_zero_and_extreme_exponents` in `crates/ng-validate/tests/viscosity.rs` checks relative error below `1e-12` at exponents `1e-3`, `1e-6`, `1e-15`, and `1e-17`, and asserts `InitializationFailure::Undefined` on `HC::viscosity` at `-390.0` where squaring `expm1(c * ln(1 - 0.6))` overflows `f64::MAX`. `crates/ng-validate/tests/operators.rs` adds `Expm1` (19 operators). `tools/gate/mutants.d/body-34.toml` adds 3 mutant rows (`body-34-viscosity-reverts-at-expm1`, `body-34-viscosity-reverts-whole-expm1`, `body-34-plain-edge-inverts-viscosity-ratio`), all caught.
- **Pins:** The body's hashes, packet digest, admitted seal, first-second seal, `operators.rs` hashes, and last-digit rounding pins move because `HC::viscosity` now uses `expm1`, the plain edge divides by `cv.reference-viscosity` instead of multiplying by its reciprocal, and `operators.rs` runs `Expm1`; row, column, Jacobian nonzero, parameter slot, step, and conserved basis counts do not move (`rows 1522`, `columns 1805`, `jacobian_nonzeros 12826`, `parameter slots 1019`, `steps 198` in the first second, `viscosity over its reference at the start 1.001421913`).
- **Cost (`beelink`, `cost body`, 3 repeats, 60 s):** `2,041.1 M` to `2,041.9 M` user instructions a simulated second (`+0.8 M`, `+0.04%`, `+3.3 k` per solve across `14,409` solves and `11,683` steps; wall `150.0 ms/s` to `149.7 ms/s`, spread `4.2%` to `4.5%`, admission `51.6 s` to `47.1 s`).
