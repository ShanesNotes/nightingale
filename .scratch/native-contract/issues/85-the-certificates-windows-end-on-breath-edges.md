# 85: The certificate's windows end on breath edges

Spec: [solver contract](../../../docs/architecture/solver-contract.md), section 5, and `crates/ng-validate/src/certificate.rs` (`SlidingWindows`)

Type: task

Status: resolved

Blocked by: none

The first PR builds on [native-contract 94](94-the-certificate-folds-as-the-run-goes.md)'s first PR, the evaluator, which nightingale#210 lands.

Blocks: [body ticket 11](../../body/issues/11-breathing-is-controlled.md), [native-contract 99](99-ficks-check-runs-over-whole-breaths.md)

**Why.** The first milestone (SRS invariant I19) holds the whole body for 48 hours under its certificate, and the certificate is what refuses a slow leak. Once the body breathes, a ten-second window that does not hold whole breaths can catch most of a breath's swing in the gas the lungs hold, so [body ticket 10](../../body/issues/10-lungs-breathe.md)'s second PR set the bounds of the breath's books by that swing, to hold at any breathing rate. A bound that size lets through a steady leak far larger than the steady figures would.

**What the check of nightingale#198 found.** `SlidingWindows` takes only windows of one fixed length (`certificate.rs:78`). A fixed ten-second window holds whole breaths only when the breath's length divides ten seconds. Otherwise it cuts a breath and catches part of its swing, and where it cuts moves as the breath's length moves. The slowest steady leak each bound the breath's swing set refuses today, against the one a bound from the steady figure would refuse, per ten-second window (energy's, water's and hydrogen's bounds are in nightingale#215):

- oxygen, 900 a second against 20 a second;
- nitrogen gas, 2,000 against 20;
- carbon, 50 against 9;
- vasopressin, 4e-3 against 3e-4. No other check sees vasopressin.

Fick's check over nine beats takes the blood's store change as slack (oxygen 0.88% of the rate, carbon dioxide 7.6%), because nine beats are not whole breaths.

- [x] The certificate's windows can end on the run's breath edges, so each breathing conserved quantity is held to a rate between edges at any breathing rate. The rates are sized on the suite's reference run and not on a steady figure: "The second PR, as ruled after the measurement" says why. The second PR: the body's policy states windows between breath edges with a rate for each row, the reference run passes it, and `RULE` holds every figure to that run and to the policy (nightingale#222)
- [x] On the whole body with the drive scale held at one: at breath rates of 0.20 and 0.25 a second the run with no leak passes the body's policy, and at 0.25 a steady leak of oxygen at 6e1 a second, nitrogen gas at 3e1, carbon at 5e1 and vasopressin at 3e-3 is each refused by name between edges under the body's own rate, against its drift, in a window that opens after the settling time. The other direction and a breath that divides the window exactly are held on the fixture by the first PR. The old sizes (oxygen 20, nitrogen gas 20, carbon 9, vasopressin 3e-4) were the target and are not reached at this head: "The second PR, as ruled after the measurement" says why, and [body ticket 24](../../body/issues/24-the-synthetic-day.md) takes them up when the day is measured. The second PR: `at_a_quarter_the_body_passes_its_policy_and_its_certificate_refuses_each_leak_between_edges` in `crates/ng-validate/tests/body_run.rs`, and the run test's held minute at 0.20. Each size is the row's net change against the leaking body's run with no leak, within 5%, and each route runs at another rate, since the lungs breathe most of a nitrogen gas leak out. On the whole body the set shows one direction, against each row's drift, at one rate. The other direction and a breath that divides the window exactly stay on the first PR's fixture, in `crates/ng-validate/tests/rhythm_certificate.rs`
- Fick's window over whole breaths moved to [native-contract 99](99-ficks-check-runs-over-whole-breaths.md) after the measurement: the summed form does not close on the flows it was tried with
- [x] When windows end on breath edges, the hydrogen bound at both paying beds, the coronary bed and the muscle bed, 0.2 each today, is restated. The muscle bed's is twice its worst ten-second change, 8.79e-2, of which the breath's ripple inside one breath is 6.59e-2, so the bound passes a steady leak up to 1.1e-2 a second there. The second PR: each bed's hydrogen is its own rated combination, at 0.4 over ten seconds, 4e-2 a second between edges and 2e-2 before the settling time, and the binding test holds that the row has exactly two combinations
- [x] It restates the breath's books after [body ticket 11](../../body/issues/11-breathing-is-controlled.md)'s second PR, 11b, with the loop moving the rate, and its two-rate leak tests set the rate by the packet with the drive scale held. The second PR: the reference run has the loop moving the rate, and `body_packet_with_the_drive_scale_held` takes the rate as the packet's own

**Non-goals:** the breath's rate and its control (body ticket 11), and any bound outside the breath's conserved quantities, but for the one case nightingale#215 gives: a salt's bound moves if the suite's reference run needs it.

## The design

Ruled at design. The design keeps every book's fixed sliding windows and adds, for the breathing books, windows between breath edges with a tight bound. It lands as two PRs, the first after [native-contract 94](94-the-certificate-folds-as-the-run-goes.md)'s first PR, and the tests below hold it.

**The edge.** A breath edge is the glossary's: the accepted step end at which a guard's landing resets the breath's phase. The card declares which phase is a rhythm's, and the record reads the reset from the contract's own firing (`guard.resets` in `CoupledProblem::fired`), so a discarded trial, a retry or a stage gives no edge. The certificate reads edges and never learns what a breath is, and the same statement serves the heartbeat. One owner states the edge, and the one sealed history holds it.

Ruled at design: the policy names a rhythm's clock the way a paced cycle already names its clock, by `Slot` (`crates/ng-contract/src/packet.rs`, `paced`: a memory reset by its one rising guard, sealed in the packet and proved at admission), so there is one way to name a clock. `certify` resolves that name among the rhythms the record's own card declares and refuses, by name, one the card does not declare. The reason: a `Slot` is a law's name and its place and holds no model (`crates/ng-contract/src/body.rs`), so a slot read from another model's rows equals the target's own, and no slot can refuse it. A run shows it: a phase slot taken from another model passed admission and paced the target. What refuses foreign input on main is the container, a packet by its parameters' model (`AdmissionError::ForeignParameters`) and a policy by its basis digest. So no handle that carries a model is added, and one policy serves every model of its basis.

**The windows.** The policy states a settling time and a length. Every edge from the settling time on opens one window, which closes at the first edge at least the stated length later. An edge can close more than one window, and the evaluator judges each, oldest opening first. A window is judged on the values after the step that ends at each of its two edges, so a bolus booked by the opening step cancels and one booked by the closing step counts once. The windows between edges add a check and take none away: every book keeps its fixed sliding windows, because record 0004 holds drift over "any 24 hours", and only the sliding windows judge every 24 hours.

**The allowance.** Each breathing book's bound is a typed rate in its own units a second, and a window's allowance is that rate times the window's own length: the rate times its whole seconds, plus the rate's exact share of the rest. Every comparison is through `at_most`. So a steady leak is refused at the same size at every breathing rate and across a pause, to within the booked sum's rounding, and equality is no verdict (the margin rule in the tests).

**Coverage.** The certificate keeps the widest stretch with no edge, admission's and the tail's included, beside the close of the last window it judged, and the policy bounds that stretch. The tail is measured from that close and not from the last edge: with final edges at 51, 60, 61 and 62 s, a length of 10 s and the head at 62 s, the window (51, 61] closes and nothing closes at 62, so a tail measured from the last edge reads zero while the last second sits in no window between edges. A breath that stops is a named failure. From admission to the first edge (5.0004 s on the runs in "The bound") there is no window between edges: the fixed windows judge that stretch alone, and the certificate names it.

**The evaluator.** The windows between edges run in native-contract 94's one evaluator, in the order the steps were accepted, behind `certify` and the fold. The independent oracle (`crates/ng-validate/tests/certificate_oracle/`) gains the windows between edges and their allowance by its own arithmetic, which record 0008 needs before any history is trimmed, and it and the slice's pins check the evaluator. A body that declares no rhythm writes main's bytes: its policy digest, its certificate and its seals are main's, so the slice's pins stay. Each new field of a seal or a digest is named in it, as `seam.seal` holds.

**Fick.** Fick's check runs over whole breaths, with integrals and not means, each gas with its own sign for the store, since carbon dioxide runs the other way, and each residual through `at_most`. It states no windows of its own: the policy states the windows once, and Fick reads them from it. Whole breaths alone do not close today's form, the product of a mean flow and a mean oxygen or carbon dioxide content with each store read at the window's two ends, for any set of stores tried. Over two and four whole breaths from the 50 s edge, with no store term: oxygen +2.3e-2 and +8.2e-2 a second against a tolerance of 9.5e-3, and carbon dioxide -2.90 and -2.93 against 7.1e-3. With the systemic beds' own stores: carbon dioxide -5.0e-2 and +2.9e-2, oxygen 0.23 and 0.26. With every pool from the beds to the pulmonary artery: about 0.6 a second over in both gases. _Inferred, not run:_ the beds hold back 2.9 a second of the carbon dioxide they make, and the mean form overstates the transport because the windows cut beats, so the heart's and the great vessels' pools differ by 2 to 11 a second between the two ends. The form to build is settled by a run: flow times oxygen content, or carbon dioxide content, summed at each reading place over the accepted steps, with the pools between the two reading places as the store, signed as each gas runs. It is tried on a saved run before any tolerance is set, and the tolerance is then the residual that run shows, with its reason. Hydrogen at the coronary bed and at the muscle bed is measured and bounded apart, each with its own rate.

**The tests.**

- Each old size as an exact, typed leak on its own book (an element's book for oxygen and for carbon, the species' own for nitrogen gas and for vasopressin): oxygen 20 a second, nitrogen gas 20, carbon 9 and vasopressin 3e-4. Each at a breathing rate that divides ten seconds and one that does not, and each at admission, in a held breath and at the tail. A leak while the rate moves joins the whole-body tests (open item 3).
- The control: the same honest rhythm, at the rate that does not divide ten seconds, fails tight fixed sliding windows. It shows that the tight bound rests on the windows between edges.
- Two openings that mature on one edge, where only the older one's window refuses the leak. On the edges of the 300 s run in "The bound", with a settling time of 15 s and a length of 10.0001 s, the edge at 25.000569272 s misses the length by one nanosecond, so the openings at 15 s and at 20 s both mature on the 30 s edge. Under an exact oxygen leak of -20 a second the window (15.000469273, 30.000619272] s is refused at -20.375020435 a second, and a rule that judged only the later opening at each close refuses nothing. The two rules judge the same 54 windows at a settling time of 20 s and a length of 10 s; at 15 s and 10.0001 s each judges 54, and they share 50.
- After [body ticket 11](../../body/issues/11-breathing-is-controlled.md)'s second PR, the whole body with the drive scale held at one and the packet's breathing rate at 0.20 and at 0.25 a second: each old size as an exact, typed leak, each run beside one with no leak.
- The margin rule. No test sits a leak on its allowance: each states its margin both ways. At equality a constant law passes over 12 s and is refused over 10.3 s by the booked sum's rounding. The test below shows it. It fails at main `446e29f9` with `10300000000 ns: booked Compensated { hi: 0.00412, lo: 0.0 }, allowed Compensated { hi: 0.00412, lo: -2.0057740190981833e-19 }`, after the 12 s window passed. That failure is the reason for the rule, so the test does not join the suite as written. Where a book's bound equals its old size, as oxygen's (20) and carbon's (9) do in "The bound", the fixture states its own bound below the leak.

The margin rule's test, in `crates/ng-validate/tests/arena_certificate.rs`:

```rust
#[test]
fn a_steady_vasopressin_rate_at_the_edge_allowance_passes_at_both_lengths() {
    const SECOND: u64 = 1_000_000_000;
    let rate = 4e-4;
    let per_second = Compensated::of(&Measure::<Rate<Vasopressin>>::new(rate).expect("a rate"));
    let daily = rate * DAY_SECONDS;
    assert_eq!((daily / DAY_SECONDS).to_bits(), rate.to_bits());
    let body = steady_inflows().expect("compiled");
    for (step_ns, duration) in [(4 * SECOND, 12 * SECOND), (5_150_000_000, 10_300_000_000)] {
        let packet = packet(&[(Species::Vasopressin, daily)]).expect("a packet");
        let (core, store) = (ReferenceIntegrator::new(step_ns), MemoryStore::default());
        let boundary = BoundaryPort::new(Vec::new()).expect("no event");
        let session = admit_fixture(&body, packet, boundary, &core, &store).expect("admitted");
        let Ok(session) = run_until(session, SimTime::from_ns(step_ns + duration)) else {
            panic!("the run faulted");
        };
        let view = session.conservation();
        let quantity = view
            .basis()
            .ids()
            .find(|q| q.book() == Book::Of(Species::Vasopressin))
            .expect("vasopressin");
        let segments = view
            .newest_first()
            .collect::<Result<Vec<_>, _>>()
            .expect("complete history");
        let at = |ns| {
            let segment = segments
                .iter()
                .find(|s| s.interval().end() == SimTime::from_ns(ns))
                .expect("accepted end");
            let interval = segment.interval();
            let inventory = segment.inventory(quantity).on(interval).expect("own segment")[1];
            let received = segment.inflow(quantity).on(interval).expect("own segment")[1];
            (inventory, received)
        };
        let (open, received_before) = at(step_ns);
        let (close, received_after) = at(step_ns + duration);
        let change = close.minus(open).abs();
        assert_eq!(change.bits(), received_after.minus(received_before).bits());
        let fraction = Compensated::between(Compensated::ZERO, per_second, duration % SECOND, SECOND);
        let allowed = per_second.scaled((duration / SECOND) as i64).plus(fraction);
        assert!(
            change.at_most(allowed),
            "{duration} ns: booked {change:?}, allowed {allowed:?}"
        );
    }
}
```

## The second PR, as ruled after the measurement

A measurement at main `e2d5c6ba` ran before this PR: the long run of nightingale#215 carried on to 12,600 s (asleep from 1,800 s, awake again from 9,000 s), one suite-length run, and two controls with the drive scale held at one and the packet's breath rate at 0.20 and at 0.25 a second. Every value is synthetic. It proposes the policy below. `RULE` holds each figure once this PR's own run repeats it, and a figure the PR's run does not repeat is restated from that run, with the difference said.

- **The suite's reference run.** Admit, sleep at 30 s, wake at 150 s, end at 300 s. It holds the onset, energy's change after it (4,647 over ten seconds in the window from 80.5 s, and 461 a second between edges from 81.3 s to 92.4 s) and a waking. On a build worker it took 429 s: admission 219 s, the run 89 s, and two certificates of about 60 s each. The doc above the bounds names the run and pins the onset at 30 s, since the figures are taken there. The onset lands inside the admission's own fall of about 150 a second, which puts energy's figure 22% above a settled onset's (3,801 over ten seconds and 378 a second, at 1,800 s in the long run). Sized on the settled onset alone, the rate would be 8e2 and the fixed bound 8e3. Whether moving the onset moves a rounded bound was not measured.
- **The policy.** A settling time of 20 s, with a settling rate for every rated row. A length of 10 s. A widest stretch of 2e1 s: twice the widest gap between edges an honest run showed, 5.83 s at the onset breath, is 11.66 s, rounded up to one figure. It reaches the first close, 15.07 s with settling rates. It allows up to 20 s from one breath edge to the next, a held breath of that length among them. At the head the stretch counted runs from the last window's close, so a breath still held when a span ends has less.

| Conserved quantity | Rate between edges, a second | Settling rate | Fixed bound today | Fixed bound proposed |
|---|---|---|---|---|
| Energy | 1e3 | 3e2 | 4e3 | 1e4 |
| Carbon | 3e1 | 1e1 | 5e2 | 7e2 |
| Oxygen | 4e1 | 7 | 9e3 | 1e4 |
| Hydrogen | 2e-5 | 2e-6 | 7e-5 | 2e-4 |
| Hydrogen at each paying bed | 4e-2 | 2e-2 | 0.2 | 0.4 |
| Nitrogen gas | 2e1 | 8 | 2e4 | 2e4 |
| Water | 4e-3 | 3e-3 | 5e-2 | 5e-2 |
| Sodium | 2e-4 | 9e-6 | 3e-4 | 2e-3 |
| Chloride | 2e-4 | 1e-5 | 3e-4 | 2e-3 |
| Potassium | 8e-6 | 5e-7 | 2e-5 | 9e-5 |
| Vasopressin | 2e-3 | 4e-4 | 5e-2 | 6e-2 |

- **Why the fixed bounds move.** The suite's run now holds the onset's change and its longer breaths, so energy, carbon, oxygen, hydrogen and the paying beds' hydrogen rise. The paying beds' worst is the muscle bed's after the waking, 0.1934 in the window from 158.6 s. The salts rise because their excess grows to the run's end: sodium's worst ten-second change is 8.29e-4, chloride's 8.70e-4 and potassium's 4.14e-5, each in the window from 290 s. The long run leaves the new salt bounds from about 350 s, which the doc above the bounds says. Vasopressin rises because one breath after the onset, from 41.7 s to 47.4 s, swings it by 2.57e-2. Oxygen, vasopressin and potassium sit within 4% of a rounding edge (twice the figure is 9,321, 5.15e-2 and 8.29e-5), so a small change in the run moves each bound by one step.
- **The two paying beds share one figure, and each is judged on its own.** The coronary bed's hydrogen and the muscle bed's are two conserved quantities, and each takes the same rate, 4e-2, and the same settling rate, 2e-2. Their changes are never summed, since opposite changes would cancel. A settling rate of 1e-2 for the muscle bed is broken by the control at 0.25 a second, which reaches 1.66e-2 before 20 s. The fourth box's restatement is this row.
- **One rate a conserved quantity serves (ruled).** Between edges, no row outside the water and salt loop passes its suite-sized rate anywhere in the long run, through the settled onset and the settled waking: the closest is energy after the waking, 478.5 a second against 1e3. The long run's fixed windows were sampled and not certified, so they can show a bound passed and cannot show it held: no sample passes a suite-sized fixed bound, and the closest are the muscle bed's hydrogen, 0.2067 against 0.4, and energy, 4,819 against 1e4. A rate of its own for steady time would be far tighter: against the levels the last third of each steady stretch showed, twice the level is 2e2 for energy, 6 for oxygen, 3 for carbon and 2 for nitrogen gas. But after each change those four decay over 2,000 to 4,000 s, and awake energy had not settled when its stretch ended, so no suite run can size such a rate. The policy keeps one rate a conserved quantity, and no new policy form is built.
- **What the rates refuse, by the measurement's arithmetic. No leaking run of the body was made.** A steady leak adds its size to a window's own drift, and the run is refused when any one window passes its rate `b`. With `s` the suite run's worst drift from 20 s, a leak above `b + s` is refused in every window: 58.7 a second for oxygen, 25.96 for nitrogen gas, 40.7 for carbon and 2.84e-3 for vasopressin. A smaller leak is refused only where a window's drift runs with it. Nitrogen gas drifts +5.96 a second from 35.9 s to 47.4 s and -5.71 from 152.6 s to 166.3 s, so a leak of 20 either way would be refused in one of them. Oxygen at 20, carbon at 9 and vasopressin at 3e-4 would pass in both directions: with the drift they reach 38.7, 19.7 and 1.14e-3. So three of the four old sizes are not reached. The rate between edges is still far under what a fixed window allows a second: 4e1 against 1e3 for oxygen and 2e1 against 2e3 for nitrogen gas, and little different for energy, carbon and hydrogen.
- **The second box is restated (ruled).** The body's rows do not settle inside a suite run, and a change of activity sets `s`, so the old sizes go to [body ticket 24](../../body/issues/24-the-synthetic-day.md), which sizes the rates again on the measured day. The box now asks for what this head can show: at the two held rates the run with no leak passes the body's policy, and at 0.25 a second a leak of each restated size is refused by name under the body's own rate. Each leaking body is its own admission, about 220 s, so the body shows one direction at one rate, and the first PR's fixture holds both directions and the exact division of the window.
- **The leak tests' conditions.** Neither control breaks a proposed rate from 20 s on. The largest is energy at 0.25 a second, 482.5 a second against 1e3, since the work of breathing rises with the rate. A leak that runs from admission is refused first under the smaller settling rate, and any fixed window's failure outranks a failure between edges. So each leak is judged by a policy that states the body's own rate for that one row, no settling rate and a fixed bound it cannot reach, and the test asserts that the refused window opens after the settling time. A leak of carbon as carbon dioxide carries oxygen: each leak's net change in each conserved quantity is read from the run with no leak beside it.
- **The suite's memory comes first.** The 300 s run's links are 7.68 GB raw, counted on a run that kept them on disk. The suite's store would hold them in memory beside the suite's other runs, where one build worker holds all its jobs under 10 GB together and the other gives a job 24 GB. So this PR first has the suite's store keep each link compacted, as `ng_record::compact` writes it (about half), and give back the same bytes. That change moves no pin, and it lands as the PR's first commit with its own test.
- **Fick moves out (ruled).** The summed form was tried on the run to 2,900 s and did not close. [Native-contract 99](99-ficks-check-runs-over-whole-breaths.md) has the figures and what the check needs, and the third box and open item 5 went with it.
- **Water's swing has a cause.** The held skin water loss runs at 0.01 a second times a forcing, a seeded spline with knots every 300 s, and that forcing is the slow swing in the water leaving. Its 300 s means run from 6.50e-3 to 1.41e-2 a second, while the urine's water holds at 0.0158 to 0.0159 and the airway's near 4.2e-3. Vasopressin's secretion reads the sodium concentration the forcing moves. [Body ticket 12](../../body/issues/12-heat-balance.md) releases that hold, and body ticket 01 moves the forcing with the skin's loss to the evaporation law, so the swing stays.
- **Not measured.** A waking after a settled sleep inside a suite-length run, which cannot fit: the suite's waking after 120 s of sleep moves energy by only 108 a second, and the settled waking's 478.5 sits under the rate either onset gives. A second suite run with the onset at another time. Any leaking run of the body, and so a whole-body leak test's wall time, about 245 s by its parts. A leak while the rate moves, which stays open item 3.

## Open, each settled by a run

2. **The first 20 s.** A leak of 20 oxygen atoms a second confined to the first 20 s moves a fixed window by 200 against 9,000 allowed, and no later edge sees it. Default: the settling stretch gets windows between edges too, with its own stated rate. Measured at main `446e29f9`, over windows that open before 20 s against those that open from 20 s on: carbon 4.58 a second against 4.27, nitrogen gas 3.56 against 3.02, the coronary bed's hydrogen 8.49e-3 against 3.04e-3, the muscle bed's 4.61e-3 against 1.41e-3. Oxygen's and vasopressin's worst windows open later. So the settling rate is at most 3.3 times the later one. The run: the second PR's control at each rate states the settling stretch's rate on the body after 11b.
3. **A leak while the rate moves.** No design so far tested it. Default: it joins the whole-body tests after 11b. The run: the whole body under the loop, with an exact leak, beside the same run with none. Ruled after the measurement: it is not the second PR's, since each leaking body is its own admission of about 220 s, and it is taken up when [body ticket 24](../../body/issues/24-the-synthetic-day.md) measures the day.
5. **Fick's form.** Default: the summed form "Fick" above gives. The run: that form on a saved 300 s run of the body, the length of the runs in "The bound", before any tolerance is set. Moved to [native-contract 99](99-ficks-check-runs-over-whole-breaths.md) with the third box, after the measurement ran it.
6. **The whole body's two-rate leak tests.** The fifth box sets the rate by the packet with the drive scale held. _Inferred, not run:_ away from the rate the drive balances, the body gains or loses carbon dioxide by the change in ventilation, so the run with no leak may itself break a steady bound. Default and run: the second PR's first run is that control at each rate. If it breaks the bound, the whole-body tests state their own bound from their own control, with the leak sized above the bound plus the control's rate, and the fixture carries the exact refusal at two rates.

Item 1, the sealed form of the edge, is settled in nightingale#213. Item 4, the name of the rhythm's clock, is ruled above under "The edge".

## The bound

Two whole-body runs at main `446e29f9`, 120 s and then 300 s: 58,327 accepted steps, 59 edges, gaps of 5.000026 to 5.000075 s, each edge a step end at which the breath's guard set the phase to exactly zero. One breathing rate. Every rate below was computed twice from the run's edges, and the two agree.

A window runs from an edge to the first edge at least 10 s later. `s` is the worst rate over the windows that open from 20 s on. `b` is twice `s`, rounded up to one figure.

| Book | Today's bound passes a leak of | `s` a second | `b` | Old size `L` | `L` with the drift | `L` against the drift | Refused both ways from |
|---|---|---|---|---|---|---|---|
| Oxygen | 900 | 7.49 | 20 | 20 | refused | passes | 27.5 |
| Nitrogen gas | 2,000 | 3.02 | 7 | 20 | refused | refused | 10.0 |
| Carbon | 50 | 4.27 | 9 | 9 | refused | passes | 13.3 |
| Vasopressin | 5e-3 | 1.55e-4 | 4e-4 | 3e-4 | refused | passes | 5.5e-4 |

What the figures decide:

1. **The allowance is a rate times the window's own length.** Every book's change grows in step with its window: oxygen 1 : 2.00 : 3.00 over windows of at least 10, 20 and 30 s, carbon 1 : 1.99 : 2.97. An amount sized on one length is wrong at every other.
2. **The windows do what this ticket wants.** The leak each bound passes falls from 900 to 20 a second for oxygen, from 2,000 to 7 for nitrogen gas, from 50 to 9 for carbon and from 5e-3 to 4e-4 for vasopressin.
3. **No book is steady at this head, so the steady sizes wait for 11b**, as the fifth box says. By thirds of the run, nitrogen gas (3.56, 0.53, 0.097) and vasopressin (1.55e-4, 6.9e-5, 3.4e-5) are settling. Oxygen (5.68, 7.27, 7.49) and carbon (4.58, 4.08, 3.96) carry a flow that 300 s does not end. _Inferred:_ the body holds back carbon dioxide at about 4 a second. Oxygen's change over carbon's climbs from 0.02 at 20 s to 1.95 at 285 s, which is two oxygen atoms a carbon, and Fick finds the beds keeping 2.9 a second of what they make. 11b's loop is what closes it. A bound sized on the first minute is broken later by the same honest body: oxygen's worst rate is 2.96 a second for windows that close by 60 s, a bound of 6, and 7.49 at 280 s.
4. **A two-sided bound refuses a leak against the drift only above `b + s`.** With the drift it refuses above `b - s`. With `b` at `2s`, a leak of the old size is refused both ways only where `s` is under a third of it. At this head that is nitrogen gas alone. Default: the bound stays two-sided and through `at_most`. A band about a stated centre is rejected for now: a centre is a claim about accuracy, the certificate shows stability, and a centre would rest on no anchor.
5. **The settling time is the policy's figure, and it costs test time.** The paying beds' hydrogen tightens only from 60 s: the coronary bed's worst rate is 3.04e-3 a second from 20 s and 1.05e-4 from 60 s, the muscle bed's 1.41e-3 and 4.80e-4. Edges hold the coronary bed's ripple whole: at most 1/63 of the swing inside a breath shows at an edge. A body test past the first minute costs about one wall second for each simulated second.
6. **Vasopressin's 3e-4 is not met at these figures.** Twice its worst rate rounds up to 4e-4. From 100 s on the same rule gives 2e-4.

Not measured: a second breathing rate, a body that has settled, and the summed form of Fick. The fuller measurement (the minute on 11b at the moving packet and at 0.20 and 0.25 a second with the drive held, and clean windows against exact challenges at admission, in a held breath and at the tail) runs before the body's PR, once 11b exists.

## Answer

The whole body's certificate judges windows between breath edges. The breath's card declares its phase a rhythm. `body_certificate` states a settling time of 20 s, a length of 10 s and a widest stretch of 2e1 s, with an edge rate and a settling rate for each conserved quantity the breath moves and for the salts. Every bound is sized on the suite's reference run, which sleeps at 30 s and wakes at 150 s, and `RULE` holds each to that run and to the policy bit for bit. With the drive scale held, the run with no leak passes the body's policy at 0.20 and 0.25 a second. At 0.25 a second a leak of each restated size is refused by name between edges, against its row's drift, in a window that opens after the settling time. The old sizes are not reached at this head, and [body ticket 24](../../body/issues/24-the-synthetic-day.md) takes them up on the measured day. nightingale#222 has the figures, the design choices and what is left.
