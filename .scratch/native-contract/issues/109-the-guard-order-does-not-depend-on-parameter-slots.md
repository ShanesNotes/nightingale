# 109: The guard order does not depend on parameter slots

From: the planning of [body ticket 13](../../body/issues/13-gut-absorbs-a-meal.md)

Spec: `bind` and `guard_digest` in `crates/ng-contract/src/compile.rs`, and `landing_guard` in `crates/ng-contract/src/problem.rs`

Type: task

Status: open

Blocked by: none

Blocks: none

**What it holds.** Compile sorts the guards by a digest of each guard's resolved inputs, parameter slots among them (`crates/ng-contract/src/compile.rs`, `bind` near line 3484, `guard_digest` near lines 3488 to 3492). The landing keeps the first root it meets in that order when two lie within one floor (`crates/ng-contract/src/problem.rs`, `landing_guard` near line 389). So adding or removing a parameter, an unknown or a row that sorts before a guard's inputs can move a long run's printed figures with no physiology changed. That path from a parameter slot to the landing is read in the code, not isolated by a run.

Measured once, on the whole body's warm test, every value synthetic: removing twelve parameters split the warm run's course from main's at 1,172.533 s and moved a printed flow by 1.4e-5 relative at 2,530 s. The same body with the twelve renamed to sort last took the same split, and with them in their places it did not.

A milestone risk until built: a moved long-run pin cannot be told apart from a tie flip without a run that moves the slots alone.

The candidates, neither built:

- sort the guards by a key that names each guard
- break a tie within one floor by a rule that reads no layout order

Either moves main's guard order or its ties once.

- [ ] Run: a body whose guard order alone changes shows a long run leave its course. Today the path from a parameter slot to the landing is read in the code, not isolated by a run
- [ ] The guard order and the landing's ties read no parameter slot, and the first box's run then keeps its course
- [ ] Each pin that moves, once, and why

**Non-goals:** a change inside body ticket 13's PRs, which build nothing in the contract crate for it.
