# Nightingale

The words of the native engine for one simulated patient. An agent loads this file before it writes prose, a ticket, a test name or a type name. Section and rule numbers refer to `docs/srs.md`. An entry that repeats an SRS section 2 definition matches it word for word, and `tools/verify.d/10-docs.sh` checks that.

## The patient and the run

**Engine**:
The simulated human body of one patient. One engine runs one patient.

**Linked engines**:
Several patients simulated together, one engine each. How engines link is not yet specified.

**Patient**:
The one person an engine simulates, described by a packet.

**Packet**:
The bundle of one patient's parameters and the day the patient lives. It holds every parameter value with where it came from (cited, drawn from a population range or chosen inside one with a reason, derived by an identity, fitted when the start state is solved, or inferred by a model), the anchors the start state must meet, the day (sleep, posture, meals, drinks and room conditions) that the run's boundary events are made from, and the source, population and inference records behind them. A packet is either reviewed (clinical values with citations, and a count of its inferred values) or a synthetic test fixture. Its hash is fixed at admission and is part of the run's identity.

**Day**:
The timeline of the patient's day that a packet holds: posture, meals, drinks, the clock, sleep, room conditions and voids. Admission makes the run's boundary events from it, and the packet's hash covers it. The latest lasting input of each kind stated before the anchor moment is restamped at it, unless one of its kind is stated at the moment. A delivery that ended before the moment is dropped, and one that runs across it is refused. A meal is one item of the day. A reviewed packet always holds a day; only a synthetic fixture may hold none.

**Admission**:
The moment a run starts. The start state is solved once here and never imposed again.

**Run**:
One continuous simulation of one patient from admission. It never resets.
_Avoid_: session (the code type that holds a run), simulation

**Step**:
One advance of simulated time. The solver proposes the next state, the engine checks it, and the step is accepted whole or refused whole.

**State**:
The patient's accepted condition at one instant: the amount in every pool, each controller's memory (such as a set point), each discrete mode (such as a valve open or shut), the position of each random stream, and what the solver needs to continue exactly. Only an accepted step changes it.
_Avoid_: record, physiology truth

**Ledger**:
The account of every conserved quantity over the run: how much each site holds, and every amount that entered or left the body since admission. One ledger per run; it never resets.
_Avoid_: books, inventories, I&O ledger, record

**Event**:
A timestamped input to the run, with an id: a boundary input (a meal, a drink, a posture change, room conditions, the clock, sleep), an intervention, or a timed disease event. A chance event that a law fires is not an input; replay recreates it from the seed.

**Intervention**:
An event a clinician applies with a real tool, such as a drug, fluid, a nasal cannula, a position change or a procedure. It changes the body's boundary conditions through a port and acts on the same physics as everything else.

**Event log**:
The append-only list a run is rebuilt from: the run's identity (body model, packet, run seed, solver settings) and every event in time order. Nothing in it is changed or removed.
_Avoid_: record, recording

**Seed**:
The number that fixes a run's random draws. Three seeds are kept apart: the patient seed (which patient is drawn from a population), the run seed (variation during the run) and the observation seed (measurement error).

**Stream**:
A named sequence of random draws inside one law. Its draws depend only on the seed, its name and which physiological event (a beat, a breath) it has reached, so adding a stream never changes another.

**Replay**:
Rerunning a run from its event log, with the same run seed (identical bits) or a fresh one (a different course through the same events).

**Checkpoint**:
A saved copy of the whole accepted state at a step boundary, from which a run resumes exactly or branches.
_Avoid_: save (in prose)

**Fault export**:
What a faulted run gives for diagnosis: its last accepted checkpoint marked latched, with the fault and the refusals before it. Resume refuses it, so only recover continues from it, on a new branch. The export first hands the history store each link that still waits.

**Seal**:
A digest that chains the seal before it with one accepted step's image and ledger chunk, so one seal stands for the whole accepted course up to that step. It covers nothing that waits.

**Accepted head**:
The accepted state at one step boundary, held with its digest. Only installing a step the contract settled on it moves it, so a split trace that reads accepted heads from an admission reads only steps the contract verified.

**History store**:
Host storage for the links of the seal's chain, addressed by seal and trusted for nothing: a session hands it each link as its step is accepted, and a load checks each link or witness against the seal that asked for it. It keeps a rolling day of links while a run goes, back to the checkpoint before the oldest window still open, and witnesses after it (record 0008).

**Witness**:
What a history store keeps of an accepted step after its run: the step's seal, image digest and ledger digest, from which the seal recomputes. It proves the chain, not the ledger values.

**Flight recorder**:
The links a history store keeps when a run fails: from the checkpoint before the failing window to the run's last head, the original bytes rather than a regeneration.

**Regeneration**:
Rerunning a finished run on the build that made it, from a checkpoint, checking each step's seal against its witness, to give back history the store no longer holds.

**Compact link**:
A link as a history store may keep it when it follows the link kept before it: its image, its end time and each curve's end value. Its previous seal, start time and start values are that link's seal and ends, so expanding it against that link gives back the exact bytes the store was handed. Any other link is kept whole.

**Scope stage**:
One of the five stages of scope in section 1, built bottom up. Not a solver stage, which is a numerical sub-step inside one step.

**Scenario**:
A case authored for a learner, made of a packet, its events and the behaviors it teaches. Scenarios belong to later scope stages.

**Start state**:
The first accepted state of a run, solved at admission from the packet's anchors.
_Avoid_: initial conditions

**Run identity**:
What makes two runs the same run: the body model's hash, the packet's hash as admission closes it over the moment the run starts, the start and fits it reached and the core's history there, the run seed and the solver core's declared resolution. Pace is not part of it.

**Pace**:
How fast simulated time runs against the wall clock: unbounded, live, paused or fast-forwarded. Every pace gives identical bits (rule 4).

**Branch**:
A run continued from a checkpoint under its own id, with its ancestry kept. The run it came from is never reset.

**Rewind**:
Continuing from an earlier checkpoint on a new branch in the same process. It must give the same bits as that branch loaded from its saved checkpoint (I3).

**Boundary port**:
The one port for events from outside the body: deliveries and meals, posture, the clock, sleep, room conditions and voids, and later interventions. Each event is timestamped, has an id and is applied once.

**Breakpoint**:
An instant that ends a step: an event or a guard crossing. A display refresh, a pace change or a checkpoint request is never one.

**Delivery**:
An event's amount entering the body through a boundary at a steady rate from the event's instant until its end. Overlapping deliveries add.

**Lasting input**:
A boundary input that lasts from its event until the next of its kind and carries no amount: posture, the clock, sleep, room conditions and the void gate. A law reads posture through each site's height and every other lasting input as a value in its own dimension, and a body that reads one needs its value stated at admission. An input scales a gain or a set point and never stands for a produced quantity. A law may also read a value of the room conditions as the boundary's side of a difference that a gain turns into a flow, or as the share of a species in an inward flow, since in both the flow is the produced quantity and the input does not set it alone. A row that sets a body temperature or a rate to an input alone makes that input stand for a produced quantity. Compile holds only a stand-in for that rule: it refuses a law that reads a lasting input and no parameter or memory slot. So a law that reads one is also reviewed against the rule by reading.
_Avoid_: held input

**Clock**:
The lasting input that gives the time of day. A clock event states the time of day at its instant, and the clock runs on from there. Its phase is zero at midnight and makes one turn a day. A law reads the cosine and the sine of the phase, which change at each whole minute, and maps its source's zero to midnight through its own phase parameters. In a body that reads the clock, each minute's edge ends a step.

**Sleep state**:
The lasting input that says whether the patient sleeps. A law reads 1 in non-REM sleep and 0 awake. Rung 0 has no REM sleep.

**Room conditions**:
The lasting input that gives the room: air and radiant temperature, relative humidity, air speed as its ratio to 0.1 m/s, barometric pressure, the inspired dry fractions of oxygen and carbon dioxide with nitrogen gas the rest, and clothing or bedding as a count of clo. Temperatures are absolute.
_Avoid_: environment

**Void gate**:
The lasting input that opens and shuts the bladder's outlet. A void is the gate open from one event until the next. It carries no amount, because the volume voided is a produced quantity.

**Meal**:
One event with one id that delivers an amount of each of twelve species into the gut: water, sodium, potassium, chloride, glucose, triglyceride, amino acids, the diet base, calcium, phosphate, magnesium and iron. Each species with an amount arrives as a delivery of its own, into the boundary named for the gut and that species, with an id that comes from the meal's. A meal lands whole and once.

**Drink**:
Water delivered into the gut, as a meal's water is.

**Standing intake**:
The synthetic delivery of water, sodium, potassium and chloride at the rates the body takes in at rest, as one meal from the anchor moment over 2^18 s that `WholeBody::anchored` carries, so a run stays steady for about 72.8 hours and fasts after that. A pass that is to fast states its own end.

**Waiting input**:
An admitted event not yet due. No seal or ticket digest covers it, so nothing a core reads carries it until a cut shows it.

**Span**:
The length of simulated time a solver core commits to for its next step, before the session issues a ticket.

**Cut**:
A ticket ended at a waiting input, solved only after the same ticket at the core's span has passed.

**Fence**:
The earliest stamp a late input may take: the instant of a cut that did not publish at its own end, because it was refused or landed short, or the first instant admission did not read.

**Blind step**:
The step the record would accept as if nothing waited, landing included. An attempt reads the timeline only after it has one.

**Landing**:
The end of a step at a guard's crossing: a ticket that crosses, and one at most the core's floor shorter that does not. The contract finds it by re-solving ordinary tickets, so no core locates an event.

**Due input**:
An event whose instant is the start of a step. It is applied when that step is accepted, so a refused step leaves it pending.

**Drive frame**:
What the boundary supplies over one step, frozen when the step's interval is issued, so a stage at the step's end never reads a delivery that starts there. It holds each delivery's rate, the posture and every lasting input the body reads.

**Causal step rule**:
A step is the solver's own interval, cut short only at the next breakpoint and blind to anything later, so an event that arrives during the run gives the same bits as the same event known from the start (I5). A waiting input shows only in a cut.

**Refusal**:
A step the record crate rejects, leaving state, ledger, pending events and stream positions unchanged (I4). The only way on is the solver's retry over a shorter interval.

**Engine fault**:
A step the solver or the model cannot complete under its declared settings, including a refusal below the minimum interval. It stops the run for diagnosis and is never death (rule 7).
_Avoid_: crash, death (for a numerical failure)

**Death**:
When the patient's physiology stops, the patient is dead. A numerical failure is never death (rule 7).
_Avoid_: fatal latch

## Chance

**Forcing**:
Smooth seeded variability tied to simulated time, through seeded knots, with a period and an amplitude from the packet. A law reads it as a positive factor with mean one, so it changes rates and never adds or removes an amount (I10).

**Hazard**:
A risk rate a law integrates until it crosses its stream's draw, which fires an event. The contract integrates the rate's positive part, so the integral never falls. Better care lowers the rate, so the same draw gives a later event or none.

## The body's structure

**Map**:
The patient's anatomy held as data: every site with its class and position, the containment tree, the networks, the enclosures and the nerve links. The solver contract calls it the anatomy. Not the atlas's coupling map, which links systems, not sites, nor a wayfinder `map.md`, which indexes an effort's tickets.
_Avoid_: topology

**Site**:
One place in the map, such as a capillary bed, a vessel segment, a nerve junction, an enclosed space, a piece of tissue or a nerve segment. Every site has one site class and a position in the body.
_Avoid_: node, location

**Site class**:
A kind of site whose members share the same laws.

**Site classes in the contract**:
A closed set of six: capillary bed (a tissue bed), vessel segment, junction, enclosed space (an enclosure), tissue site and nerve segment. A new class is a contract version.

**Vessel segment**:
A conducting segment of a flow network between two branch points.

**Vein**:
A vessel segment on the vascular network that the map marks as a vein, such as the central veins, the femoral veins or the portal vein. The marked veins are a site set, and every vein is a blood site.

**Sampled segment**:
A vessel segment on the vascular network that the map marks for speciation, such as the systemic arteries where the peripheral chemoreceptor stands. Blood chemistry speciates its lumen as it does a capillary bed's plasma, and compile refuses one no other card reads.

**Junction**:
A neuroeffector junction, where a nerve releases a transmitter that is then cleared. A branch point of a network is not a junction.

**Tissue site**:
A piece of tissue that is no capillary bed: one that reports afferent signals, such as stretch or nociception, to a nerve segment, holds a heat store, such as the skin's, or holds gas, as the conducting airway does.

**Nerve segment**:
A spinal or cranial nerve segment where afferent signals from many sites converge.

**Served-by edge**:
The link from a site to the nerve segment it reports to, with the kind of afferent signal it carries: stretch, nociceptive, chemical or thermal.

**Containment**:
The "part of" relation: cell, tissue bed, functional unit, organ, region, person. It is a tree, so an organ's totals are the sums over its sites.

**Region**:
A named node of the containment tree, such as an organ, a perfusion territory or the whole body. Its totals are exact sums over its sites.
_Avoid_: organ module

**Reference anatomy**:
The real structure of the body's networks as section 5 describes it, which each grouped region stands for and each split moves the map toward. It is not the map.
_Avoid_: real structure, full map

**Grouped region**:
A region the map holds as fewer sites than the reference anatomy it stands for. It states that part of the reference anatomy and the behaviors it cannot show because they happen only inside it.
_Avoid_: lump, lumped compartment

**Perfusion territory**:
The tissue a named arterial branch supplies, down to the beds it ends in (section 5).

**Network**:
The "connected to" relation: a graph of real anatomical segments that crosses organ boundaries. Section 5 lists the networks.

**Circulation**:
The largest part of the vascular network in which every site reaches every other and that holds a vessel segment. Every capillary bed lies on it, so blood reaches each bed and can return.

**Tissue bed**:
A capillary bed with the tissue it serves (its plasma, interstitial fluid and cells), where blood and tissue exchange.

**Collapsible bed**:
A capillary bed that the map marks as one whose wall gives way as it empties, as a vein's does. The marked beds are a site set, and every collapsible bed is a blood site.

**Organ**:
A named part of the containment tree where several networks meet inside one enclosure, such as the kidney or the heart. It owns no pool and no law of its own; its behavior comes from the laws of its site classes and the networks that run through it.
_Avoid_: organ compartment, compartment

**System**:
One of the 13 body systems in the atlas, such as cardiovascular, fluids, renal or nervous. A system's code declares laws per site class and owns no pool.

**Tissue**:
What a capillary bed serves: lung, gut, muscle, glomerulus, tubule, brain, heart, liver, fat, skin or bone. The map states it, so a site set can name one tissue's beds, and a split bed keeps its tissue.

**Site set**:
A site class, or the sites a relation picks across classes: those of one network (blood, the urinary tract, the gut, the airway), the veins and the collapsible beds the map marks, the speciated sites, or the capillary beds that serve one tissue or any other. A set includes another when every site of the other is one of its own: blood includes the veins, the collapsible beds, the speciated sites and the capillary beds. This is not containment, the part-of tree. A law on a set is still one law.

**Speciated site**:
A capillary bed or a sampled segment: where speciation stands. The speciated sites are a site set.

**Landmark**:
A place a whole-body law reads by what it is, such as the carotid sinus or the macula densa. The map says where it stands, so the law names no site. It has two sites: its sampled site, whose rows a law reads there, and the site whose height it sits at. The skin thermoreceptor reads the temperature of its sampled site, which must be a tissue heat store a skin bed sits in.

**Supply**:
Which junction's nerve reaches a site. The map states it, or states that no nerve reaches the site, so a lost line is refused and never reads as no effect. A read of a junction at a site no nerve reaches is refused too, unless that read says it accepts no nerve. MT's sweat grant reads the acetylcholine effect at the junction that supplies a skin bed, and never accepts no nerve.

**Enclosure**:
A bounded space (the skull, the pericardium, the chest, the abdomen, a limb compartment) whose pressure, set by the volume inside it and the stiffness of its wall, is felt by every tissue bed inside it.
_Avoid_: pressure wire

**Compliance**:
How an enclosure's pressure answers the volume inside it: rigid, elastic, or set by the card the map names, through a held stand-in or that card's own law.

**Position**:
A site's place in the body frame. Posture rotates the frame, so every site's hydrostatic head follows from one place and no law carries gravity.

**Membrane**:
A wall between two spaces, classed by what can cross it (section 5).

**Pool**:
The amount of one conserved quantity (water, sodium, oxygen, heat, and so on) held in one site, or in one space of a site such as a tissue bed's plasma. The body names its pools, the state holds their amounts, and no organ or system owns one.

**Space**:
One part of a site that holds pools: a tissue bed's plasma, interstitial fluid or cells, a vessel segment's lumen, an enclosed space's own fluid, a junction's vesicles and cleft, a ligand bound to its receptors, a store of heat or of stretch energy, or the gas of a lung bed or an airway, whose water vapour is a pool beside its gases. Each species states the kinds of space that may hold it, and compilation refuses a pool in any other. A nerve segment has none.

**Conserved quantity**:
A quantity the ledger balances: water, an element (carbon, hydrogen, oxygen, sodium, potassium, chloride, calcium, magnesium, phosphorus, nitrogen), charge, energy, a moiety such as glucose or catecholamine, or carrier mass. Where a reaction joins species, the elements and energy are what balance, and a species such as water has no quantity of its own there. The contract's `Book` type names one.
_Avoid_: book

**Conserved combination**:
A sum of pools that no transfer or reaction inside the body changes, such as all catecholamine across its free, bound and metabolite pools. The certificate checks these, not each free species.

**Transfer**:
A flow with two ends: what leaves one pool enters another pool or a receipt pool, so no amount appears or vanishes (I10).

**Reaction**:
At one site, several amounts used and made in fixed whole-number proportion, at one rate. Its two ends are what it uses and what it makes, and they hold the same count of every element and the same energy, so it keeps I10 as a transfer does. Only a species that states its atoms takes part, and such a species holds no fixed charge, so a reaction never moves charge. Its terms sit in one space of its site, apart from the space its energy goes into. Only a card granted its site set declares one. One turnover uses and makes each species by its count.

**Reference species**:
The species a reaction's rate counts, used or made per second, as a source states the rate. A turnover uses or makes it a whole number of times, one unless the proportions state more, and the reaction's column counts turnovers: its rate is the stated rate over that count.

**Energy content**:
The energy one unit of a fuel holds beyond the carbon dioxide, water and nitrogen gas it burns to, stated in a body's schema. A reaction's heat follows from the contents of what it uses and makes, so no law writes a heat.

**Fixed charge**:
The charge one unit of a species holds whatever its space's acidity: +1 for sodium and potassium, +2 for calcium and magnesium, -1 for chloride and the cell anion. Only a species no reaction uses holds one, so no reaction moves a fixed charge. The ledger's charge is the sum of fixed charges.

**Charge after speciation**:
The charge a species holds once the acid-base balance splits it into its ionized forms. Lactate, ketones, the fixed acid and the diet base are strong ions at -1 a unit and ammonium at +1; carbon dioxide, phosphate, albumin and hemoglobin are weak acids whose charge the space's acidity sets. Each acid or base states the atoms of its uncharged form and no fixed charge.
_Avoid_: hydrogen ion or bicarbonate as a species

**Fixed acid**:
The strong anion the diet protein's sulfur leaves, counted as one species, which the kidney excretes. It holds no fixed charge, is -1 after speciation, and the liver makes it by a synthesis route, because sulfur is no element the ledger balances.

**Diet base**:
The diet's organic anions, counted as one species. They burn to carbon dioxide and water and so spend acid. Acetic acid's atoms stand for them, one unit to one equivalent.

**Cell anion**:
The anions a cell's own molecules hold, which cross no membrane. A species with a fixed charge of -1 that sits only in cells.

**Osmoles**:
Dissolved particles that pull water across a wall that holds them back. A space's osmolality is their concentration. A species counts when it is a small solute, free in water, that reaches about a millimole a litre in some watery space in a state the body can reach, a fast of a few days included; a colloid such as albumin pulls water through its own oncotic row, and water is the solvent.

**Receipt pool**:
A named pool outside the body, or behind a held stand-in, that takes what crosses the boundary, so a boundary transfer still has two ends.

**Boundary process**:
A card's way across the body's boundary, such as insulin's secretion, the fecal exit of sodium or the urine drain. The contract states its card, species, direction and name, and the schema places it at a site, so only that card serves it.

**Route family**:
Every transfer of one kind the map implies: one per site of a class, such as plasma to interstitium at every capillary bed, or one per vascular edge. A system requests it whole through its scope, so the body owes a law for every one, and no law names a site.

**Cargo class**:
The species a card's wall or passage port may move, closed in the contract, such as the fuels the metabolism card moves into cells. A species outside the class does not compile.

**Sinusoids**:
The liver bed's own edges: every plain vascular edge with an end at a bed that serves the liver. The hepatic card's law holds their flow, and circulation reaches every other plain vascular edge.

**Bed inflow**:
The signed flow of a capillary bed's one feeder, signed in the vascular network's direction (record 0011). A bed's feeder is an incoming vascular edge of it. A read of the inflow refuses a bed with several feeders, a sinusoid the hepatic card holds and an edge with no flow row.

**Passage**:
A route along a network, one species at a time: the airway's gas, the gut's transit, absorption into a bed, fat into the lymph, shedding from the gut's cells and secretion from the tubule's cells.

**Absorbing edge**:
A gut edge from a lumen into the bed whose wall absorbs it: the small intestine's lumen into the gut bed. Absorption into the bed's plasma, and fat into its interstitium, run along it one species at a time.

**Emptying**:
The stomach passing what it holds to the small intestine, each species as the same share of its amount a second: `q(K) / (V_h + V)`, with `V` the stomach's water volume, `V_h` a declared volume, `K = E / (V_h + V)` the contents' energy over that volume read against a declared density, and `q(K) = 1 / (2 (a - b exp(-K)))`. The share depends on what the stomach holds, not on when a meal began, so a denser meal empties more slowly and the stomach needs no memory of the meal.

**Wetted share**:
`W / (W + W_r)`, the small intestine's water over itself plus the reference water. The osmotic water row and each carrier row take it as a factor, so a drying lumen absorbs less and no divisor reaches zero.

**Reference water**:
`W_r`, a declared amount of water that sets the small intestine's resting volume. Each absorption row reads a concentration in that lumen as an amount over `W + W_r`, so no divisor reaches zero in a dry lumen. It stands for the water that secretion into the lumen and its reabsorption keep there, one balanced flow with no law of its own.

**Unabsorbed share**:
The declared share of what the stomach empties of water, sodium or potassium that leaves the small intestine through its fecal exit, `1 - f_i` with `f_i` the share the gut absorbs. The sodium and potassium exits take their shares times one gate on the small intestine's chloride, and chloride leaves with them one for one, so the feces carry no charge.

**Deferred absorption**:
A first-order absorption along the absorbing edge for a meal species whose own law a later ticket writes: the diet base, calcium, phosphate, magnesium and iron, each moving the same declared share of its amount in the small intestine a second. It is an ordinary transfer, so the hold table does not list it, and the body names the ticket whose law replaces each.

**Heat route**:
A route that moves energy between heat stores: each bed's heat to the core store, the heat blood carries from the core store into the nearest tissue heat store above a bed, at the bed's signed inflow, conduction between stores, and the pumps' work into a bed's heat.

**Core store**:
The heat store of the containment root, the site that stands for the whole body. Each bed's heat reaches it. It is the nearest store of a bed no other tissue heat store contains, and such a bed has no carriage route.

**Thermal zero**:
The temperature that every heat store's amount is measured from. A heat store's amount is energy above the thermal zero, so its temperature is the thermal zero plus its amount over its capacity. The packet declares it once.

**Tissue heat stores**:
The heat stores at tissue sites: the core store, the skin store at the skin heat site and the airway store at the conducting airway. Conduction carries heat from the core store to the other two. Each store has its own capacity, and MT publishes each one's temperature from its own heat and capacity: the core store's as the core temperature, and each other store's as its tissue temperature.

**Carriage**:
The heat blood carries at a capillary bed from the core store to the nearest tissue heat store above the bed: from the bed's parent toward the root, the first tissue site with a thermal energy pool (record 0011). A bed has a carriage route exactly when that store is not the core store, so two beds in one non-core store have two routes. Its rate is a coefficient of heat per volume per kelvin, times the bed inflow as a volume flow, times the core's temperature less that store's. CV posts it at the bed. It is apart from the bed's own heat, which goes from its bed heat to the core store.

**Dry heat loss**:
The skin store's heat to the room by radiation and convection, a rate. It reads the room's radiant and air temperatures, its air speed and clothing.

**Skin evaporative heat**:
The skin store's heat that leaves with the water evaporating from the skin, a rate. The water leaves the skin bed at that rate over the latent heat, so the two stand in one fixed proportion.

**Sweat rate**:
The water the sweat glands secrete, a rate. MT defines it as a row of the body from one kernel at the skin bed: the glands' maximal rate, times the acetylcholine effect at the skin junction, times e raised to ln 2 times the skin store's temperature above the skin reference over a width. So it rises with that effect and as the skin warms. The skin evaporates what it can of the sweat, and the sweat's sodium and chloride ride on all of it, at a concentration that rises with the sweat rate.

**Unevaporated sweat**:
The sweat the skin cannot evaporate, a rate, which leaves the skin bed as water alone. It is the heat the sweat would carry off if all of it evaporated, less the part of that heat the skin can take, over the latent heat. The part the skin can take is that heat smoothly capped at the most the skin can evaporate in its room.
_Avoid_: drip

**Left-out space**:
A space the schema states this body does not model, with its reason, such as cell water in a bench with no cell-water law. Its pools are not amounts, and no law may move or read them. Every other pool is an amount some transfer must move or a held declaration holds; one that neither covers is an orphan pool, which compilation refuses.

**Held pool**:
A pool a held stand-in answers for: an amount in the state and the ledger that no law moves. One card holds it, and a law that moves it is refused. A card holds every pool of a kind of space, or the pools of one species in one space at the sites of one site set. So two cards may hold one species on two site sets that share no site, and a law can take over a species at some sites while it stays held at the rest.

**Hold table**:
The whole body's list of what its held cards stand behind: one row for each boundary route a held stand-in serves and each species a card holds on a site set, with what the hold fixes, the ticket and card whose law releases it, and body 01's line. It equals the compiled body's coverage manifest row for row, so its length is the work the later tickets have left.

**Keep-back**:
A fluid route's statement that its wall stops one species whole, so one end may hold the species and the other not. It lives in the route's own law module, one line a species, and a ticket releases it when its law carries that species across.

**Partial volume**:
The volume one unit amount of a species takes up. A space's volume derives from its amounts through it. Water's is a fixed coefficient of the schema. Albumin's is a parameter a wall's law reads, and a small ion takes up none.

**Hematocrit**:
The share of a blood space's volume that red cells take: the space's hemoglobin amount over its volume, over the red cells' own hemoglobin concentration. Hematology reads it at the central veins, and blood viscosity follows from it.

**Partial pressure**:
The pressure a dissolved gas would hold in a gas at equilibrium with its space, whose difference wall diffusion follows. Speciation sets oxygen's in a blood space from the space's oxygen, and carbon dioxide's from its bicarbonate and acidity as an explicit field. In a tissue space it is the dissolved gas over its solubility, and carbon dioxide's sits on a buffer line.
_Avoid_: tension

**Saturation**:
The share of hemoglobin's oxygen sites that hold oxygen in a blood space, from 0 to 1, which speciation sets from the oxygen partial pressure. It is not the saturated vapour share, water vapour's limit in a gas.

**Oxygen content**:
All the oxygen a volume of a space holds, dissolved and bound together: the space's oxygen amount over its volume. It is not a chart entry's content.
_Avoid_: content alone

**Carbon dioxide content**:
All the carbon dioxide a volume of a space holds, dissolved, as bicarbonate and bound to hemoglobin: the space's carbon dioxide amount over its volume.
_Avoid_: content alone

**Burn**:
A reaction in a bed's cells that turns one fuel and oxygen into carbon dioxide and water, its energy into the bed's heat. Rung 0 has one burn a fuel, glucose and fatty acids, each at a share of the bed's oxygen rate.

**Oxygen demand**:
The oxygen a bed's cells would burn each second with oxygen enough. Each bed has a basal value, a parameter. The heart's beds, which pay the stroke work, add the oxygen of the heart's work, read from arrow 78. The muscle bed adds the oxygen of the work of breathing, read from arrow 84, and shivering's, the shiver demand times arrow 87's shiver drive. No other bed reads these.

**Oxygen rate**:
The oxygen a bed's cells burn each second. It follows the oxygen demand until the cells' oxygen partial pressure can no longer pass that much, and then follows the partial pressure: a smooth minimum of the two, less that minimum's value at no cell oxygen. So it is zero when the cells hold no oxygen, never runs a burn backward and cannot draw a cell's oxygen below zero.

**Respiratory quotient**:
The carbon dioxide a bed makes over the oxygen it burns. At rung 0 the glucose share of the oxygen rate fixes it.

**Bed heat**:
The heat store at each bed that takes its reactions' energy and passes it to the core store, first order at one declared speed. A paying bed's heat also pays the work the schema names it for.

**Paying bed**:
The capillary bed whose heat pays the heart's stroke work or the walls' work, named in the schema for each work. With none named, the work starts at the receipt `chemical energy`. A bed also pays a work through its oxygen demand, to which metabolism adds the work's oxygen: the coronary bed so pays the myocardial work (arrow 78), and the muscle bed the work of breathing (arrow 84), a work the schema does not name.

**Myocardial work**:
The heart's stroke work as CV emits it on arrow 78: a memory that follows the stroke work in systole and falls in diastole at one stated speed, because no algebraic law may hold by the rhythm's modes. Over a beat its mean is the stroke work's.

**Work of breathing**:
The breathing pump's work as RS emits it on arrow 84, a rate of energy: a memory that follows, at one stated speed, the pump force times the breath's inflow at the room's side, and holds the packet's stated mean while the breath rests. Over whole breaths its mean is the pump's work on the inflow, so expiration costs nothing. The muscle bed's oxygen demand pays for it.

**Oxygen reach**:
A bed's conductance from its cells' oxygen partial pressure to the oxygen they can burn, a parameter of each bed. The oxygen rate follows the reach times that pressure until it nears the demand.
_Avoid_: reach alone

**Critical cell pressure**:
The cells' oxygen partial pressure at and above which a bed's glycolysis is zero: twice its oxygen demand over its oxygen reach. Below it the oxygen rate falls short of the demand and an oxygen debt builds.
_Avoid_: edge, threshold

**Glycolysis**:
The reaction in a bed's cells that splits one glucose into two lactate with no oxygen, its energy into the bed's heat. It runs at a share of what the oxygen rate falls short of the oxygen demand, and it is zero wherever the oxygen rate meets the demand.

**Oxygen debt**:
The oxygen a bed owes for burning less than its demand: three units of oxygen for each unit of lactate in its cells, the oxygen the lactate's burn takes. Arrow 90 carries it to the vessels, where the plain vascular edge into the bed loses resistance as the debt rises, up to a share the bed states.

**Acidity**:
A plasma's pH, which speciation sets from its strong ion difference, its weak acids and its carbon dioxide total. Each speciated site's blood has one; the interstitium and the cells have none, and a buffer line stands in for theirs.

**Strong ion difference**:
The charge of a space's strong and fixed ions, cations less anions, over its volume, which bicarbonate and the weak acids' charge balance. A bed's plasma counts its ions' charge plus one stated offset.

**Bicarbonate**:
The carbon dioxide a plasma holds in its ionized form: a field that speciation sets from the charge balance, and a form of the carbon dioxide total, never a species of its own.

**Carbamino carbon dioxide**:
The carbon dioxide hemoglobin binds in a blood space, which speciation sets from the dissolved carbon dioxide and the saturation, so blood that gives up oxygen holds more.

**Buffer line**:
A tissue space's carbon dioxide partial pressure as its total over its solubility times one plus a stated ratio of bicarbonate to dissolved carbon dioxide, which stands in for the space's acidity, since the space has none.

**Speciation**:
The algebraic rows that split a space's total of a gas or a weak acid into its forms and its partial pressure. They read amounts and move none, so the total closes through them. Blood chemistry states the blood's at each speciated site.

**Speciation reader**:
A card whose laws read what blood chemistry states at the sites of one set: a row of a table of its own beside the coupling map's arrows, with each quantity wired by the body ticket that builds the reading law or held by the reader with a reason. Compile refuses a read no row wires.

**Effect reader**:
A card whose laws read an effect the receptor layer issues at a junction under a row of the catalog's own table for shared substrate ten, beside the coupling map's arrows and the speciation readers. A row names the quantity, the site set its kernel stands at and the body ticket that builds the reading law. MT reads the acetylcholine effect at the junction supplying the skin's beds, through its sweat grant. Compile refuses such a card's read of another quantity, a read of it that accepts no nerve, and a read off the junction or off the row's sites. A card with no row reads an effect at the junction of whatever site it stands at.

**Wall diffusion**:
A transfer of a dissolved gas across a capillary wall or a cell membrane, at a conductance times the difference of its partial pressures either side.
_Avoid_: crossing (a guard's)

**Alveolar unit**:
The lungs' one gas space at rung 0: the pulmonary bed's gas. It fills from the dead space along the airway and trades oxygen and carbon dioxide with the bed's plasma by alveolar exchange.

**Dead space**:
The conducting airway's gas, in series between the room and the alveolar unit, so the room's gas reaches the alveolar unit only through it. Its own elastic head draws gas from the room when it holds less than its volume.

**Mixing exchange**:
A volume of gas a second traded both ways along the airway, or between the room and the dead space, so each gas moves at that volume rate times its share of the dry gas at each end, over its molar volume. The two ways carry equal volumes, so it moves no net volume. It carries a breath's mean alveolar ventilation while the breath rests, and its mixing share, a memory of the nervous card that arrow 86 carries, falls to zero once the breath starts.

**Alveolar exchange**:
A transfer of oxygen or carbon dioxide across the gas-exchange surface, at a conductance times the alveolar partial pressure less the pulmonary bed's plasma's. The alveolar partial pressure is the gas's share of the dry gas times the room's pressure less water vapour's.

**Water share**:
A gas space's water vapour as a share of its dry gas: the vapour's volume, the water amount times the vapour volume, over the dry gas's volume. The airway carries water at this share as it carries each dry gas at its own, and the water adds nothing to the volume the elastic heads read.

**Vapour volume**:
The gas volume one unit amount of water takes up as vapour, `v_w`, a packet parameter. It turns a water amount into the volume its water share counts.

**Saturated vapour share**:
The water share a gas holds where its water vapour pressure is its limit at body temperature: `P_H2O / (P_B - P_H2O)`, the vapour pressure over the dry gas's pressure. The room's gas holds `h P_r / (P_B - h P_r)`, with `h` its humidity and `P_r` its own limit.
_Avoid_: saturation, for water vapour

**Lining**:
The transfer of water from a lung bed's interstitium into its gas. At rung 0 it is a feed and a draw. The feed reads the ventilation scale and the room's humidity and air temperature: the alveolar ventilation the breath is fitted to at rest, times the ventilation scale, times the saturated vapour share less the room's water share, over the vapour volume. The draw reads the gas: the lining's speed times the dry gas's volume at the saturated vapour share less its water's vapour volume, over the vapour volume. It pulls the gas's water share toward the saturated vapour share.

**Shunt**:
A vascular edge from the pulmonary artery to the pulmonary vein beside the pulmonary bed, so a share of the blood reaches the left heart with no alveolar exchange.

**Breath**:
One pass of the nervous card's breathing rhythm, from one breath edge to the next: inspiration while the pump drive rises, then expiration while it falls. A run admits with the breath at rest, and a hazard starts the first one in its first milliseconds.
_Avoid_: cycle (the packet's equal-interval pass), beat (the heart's)

**Breath edge**:
The accepted step end at which the breath's phase resets, where a guard's landing puts it.

**Pump drive**:
The nervous card's memory between zero and its peak that sets the pump's pressure, the respiratory muscles' pull on the chest wall. It reaches the pump only as acetylcholine released at the respiratory pump's junction, and the pump's pressure is its most pressure, `PImax`, times the receptor's effect there. The pleural pressure falls and the alveolar unit fills as it rises.
_Avoid_: activation (the heart's)

**Release share**:
At a junction, the share of each traffic or command that releases a transmitter there, each a site parameter. Acetylcholine answers the vagal traffic, the pump drive and the sudomotor command in their shares: the sinoatrial junction takes the vagal traffic alone, the respiratory pump's junction the pump drive alone and the skin junction the sudomotor command alone. Norepinephrine answers the sympathetic traffic, whose share is one at every junction, and the constrictor command, whose share is one at the skin junction and zero at every other.

**Drive scale**:
The nervous card's factor on the breath's ventilation: its rest, plus the peripheral sensor's deviation and less the central sensor's, each over its width and times its gain. It is one in the admitted beat's mean, since admission solves each set point to its sensor's mean over the beat. In non-REM sleep the wake drive leaves its rest and each gain is scaled by one less the gain's fall. Gains of zero hold it at its rest, less the wake drive asleep, exactly. It splits into a rate factor and a depth factor whose product it is. The breath's phase reads the rate factor, and the breath's start and each breath edge sample the drive scale twice: for the depth factor that sets the pump drive's peak through the breath, and for the ventilation scale.

**Rate factor**:
The share of the drive scale that moves the breath's rate: the breath's phase advances at the breath's rate times it. By research 23's ranges form, after Clark and von Euler 1972, it stays at one up to the bend and rises above it: `R(C) = smooth_max(1, C / D_2(C), w)` with `D_2(C) = (a + sqrt(a^2 + 4 (b - a) C)) / 2`. The bend `b`, the intercept `a` and the width `w` are parameters of the nervous card, each a model default. At a drive scale of one it is exactly one.

**Depth factor**:
The drive scale over its rate factor, `D(C) = C / R(C)`, the share that moves the breath's depth. Up to the bend it carries the whole drive scale. The breath's start and each breath edge latch the pump drive's peak at the packet's peak times it, so one breath rises toward one peak. A peak that read it at the instant would put the path from the gases to the pump's pressure in the solver's largest block. It reaches the tidal volume through the receptor's effect at the respiratory pump's junction, which is not linear in the peak.

**Ventilation scale**:
The drive scale as NS emits it on arrow 86, beside the mixing share, for the lining's feed. A latch takes the drive scale at the breath's start and at each breath edge, so the lining's read closes no loop through the drive scale and no row joins the solver's largest block. The ventilation scale is a memory that follows the latch, because no algebraic law may read a latch a firing writes. It follows at the speed the resting breath settles at, a model default with no source. The packet starts the latch and the scale at one, so the body admits at the resting feed, and the scale stays one while the drive scale holds at one.

**Central sensor**:
The acidity blood chemistry states in the brain bed's plasma, read at the central chemoreceptor. Acidity under its set point raises the drive scale.

**Peripheral sensor**:
What the sampled systemic arteries carry to the peripheral chemoreceptor: arterial carbon dioxide over the peripheral offset, smoothed at zero, times the oxygen saturation's shortfall from one. A value over its set point raises the drive scale.

**Wake drive**:
What sleep takes from the drive scale's rest, a parameter of the nervous card. Asleep, the scale stands lower by it at the same sensor readings, as if both set points had moved. Awake, sleep reads zero and it moves nothing.

**Gain's fall**:
The share of each chemoreflex gain that sleep removes, a parameter of the nervous card between zero and one. Asleep, each arm's gain is one less the gain's fall of its awake value, so the drive scale answers each sensor less.

**Thermostat**:
The nervous card's control of the body's heat: the core's set point and three commands, the sudomotor, constrictor and shiver commands. Each command is a weighted sum of how far the core stands from the set point and how far the skin thermoreceptor's store stands from the skin reference, each over a width of its own, taken against a threshold of its own and smoothed at zero. The set point follows its target at a declared speed, and the set point's target is a fixed mean plus the clock's two harmonics, stepped down in sleep. No law of the thermostat writes a temperature.

**Sudomotor command**:
The thermostat's warm command: it rises as its weighted sum passes its threshold. It reaches the skin only as acetylcholine released at the skin junction in that junction's sudomotor share.

**Constrictor command**:
The thermostat's cold command for the skin's vessels: it rises as its weighted sum falls below its threshold. It reaches the skin only as norepinephrine released at the skin junction in that junction's constrictor share, beside the sympathetic traffic.

**Shiver command**:
The thermostat's cold command for shivering, with its own weights and threshold. Arrow 87's shiver drive is the command smoothly capped at one, then shifted and scaled so that the drive is zero at a zero command and, at the packet's width, from zero to at most one for a command up to about 1e154.

**Skin reference**:
The fixed skin temperature, a parameter of the body, that the thermostat compares the skin thermoreceptor's store with. Unlike the core's set point, it never moves. CV's skin arteriole exponent reads it too, against the skin store's temperature, and so does MT's sweat rate, against the temperature of the store the skin bed sits in.

**Skin arteriole exponent**:
An algebraic row CV defines at each skin bed. The skin arteriole's resistance, the resistance of the plain edge into that bed, is multiplied by e raised to it. It is minus the log of one plus the dilator gain times the acetylcholine effect at the skin junction, less ln 2 times the skin store's temperature above the skin reference over a width. So the skin arteriole opens as that effect rises and as the skin warms. An edge into any other site reads zero and keeps its resistance.

**Coupling field**:
One value an arrow of the coupling map carries, held as an algebraic row that the map's sender defines and its receiver reads. A per-site field has one row per site. A projected field is the exception: it has no row of its own, and its receiver reads it through a read grant from its sender's rows.

**Wired field**:
A coupling field the coupling catalog names with the body ticket whose laws define and read it.

**Held field**:
A value an arrow of the coupling map names that no law defines or reads at rung 0, so it is no coupling field and no member of its arrow's port. One end of its arrow holds it with a reason, and the catalog keeps its unit, so a later rung can wire it.

**Read grant**:
A typed object through which a card reads a field or a store's heat, reaching only that value and the place the card is entitled to, so a wrong read is a type error or compile refuses it (record 0011). CV and NS read a store's temperature, and MT the skin junction's acetylcholine effect, only through one. A sweat or loss law receives only the grants it uses. The catalog checks the reader, the field and the place of each read of a projected field and of MT's acetylcholine effect.

**Projected field**:
A field read through a read grant at a place, from rows its sender defines, with no row of its own (record 0011). CV reads arrow 90's temperature so as two coordinates, the core and the tissue end of a bed's carriage route, and NS reads arrow 91's skin temperature so at the skin thermoreceptor. An emitted field is an algebraic row, and a projected one never is. The catalog's check refuses a forged projection.

**Shared substrate**:
One of the ten resources the systems share (S1 to S10 in the coupling map), such as the vascular registry, or water and osmoles per space.

**Port**:
A declared point where something crosses a boundary: an input from outside the body, a coupling from one system to another, or a reading. Each port states what it carries and its unit, and is checked when the body is built.

**Law**:
A declared rule that computes a flow or a rate of change from state and parameters. A law holds no time step, no solver and no disease logic.

**Memory**:
A non-material value a law keeps, such as a filter's value or a set point. The contract integrates a continuous memory's declared rate. On firing, a plain guard can reset a memory to zero (`Guard::resetting`), and a hazard guard resets its integral to zero (`HazardGuard::new`). Either guard can sample a kernel at the step end into a `LatchedSlot` (`Guard::latching`, `HazardGuard::latching`). The slot holds those exact bits between firings. Memory never holds an amount.
_Avoid_: organ state

**Set point**:
Slow memory in the unit of the variable it guards, compared with that variable only as a deviation. History and disease move it; nothing writes the guarded variable.

**Deviation**:
How far a sensed value stands from its set point. It is its own dimension, so a set point can never become the variable it guards.

**Wall power**:
What the walls' elastic store must lose to stay on the sum of the walls. What they shed leaves as heat. What they gain past the heart's work and gravity's is muscle work, paid by the bed the schema names to pay it, or else by the receipt `chemical energy`.

**Regulated total**:
A conserved total that answers its own flows, because a boundary law reads the body, as water does through urine. Admission solves it, and the packet's value is only a guess.

**Mode**:
A discrete state of a law, such as a valve open or shut. Only a guard changes it.

**Guard**:
A crossing of a computed value, such as a valve's pressure head passing zero, that ends a step and fires a declared change: a mode transition, a stream's next draw or a hazard's event.

**Rhythm**:
A dimensionless memory of a card that its guards reset, which the card declares the phase of a rhythm. Nothing infers a rhythm from a reset, and a card that declares none adds nothing to its body's model hash. A policy names a rhythm by its phase's slot, so one policy serves every model of its basis.

**Rhythm edge**:
The accepted step end at which the selected step's own firing resets a rhythm's phase. The record seals each in that step's link. A discarded trial, a retry or a blind step's landing that a waiting input throws away gives none. Breath edges and beat edges are a rhythm's edges where the card declares that phase a rhythm.

**Rate class**:
How fast a process moves: wave, beat, reflex, minutes or hours, with the longest step its law tolerates. A step stops at the body's tightest class. It constrains scheduling and never makes an organ lane.

**Natural size**:
The size a row's values run at, which the packet may state. A row is held to its tolerance at that size, so a tiny ligand and a large water pool can both pass.

**Rung**:
One level of detail of a system. Rung 0 is its simplest working version.

**Refinement**:
Replacing a grouped region of the map with its finer subtree, earned by a failing sourced check or by a clinician's question with a sourced target, and keeping every regional total exact and every sourced check passing (I11). A refined map is a new body model, never a mid-run zoom.

## Numbers and evidence

**Parameter**:
A property of the patient's body that laws read and nothing computes, such as a vessel's stiffness, a resistance, an organ's size or a reflex gain. Each has a population range.

**Produced quantity**:
Anything the body computes from state, laws and parameters, such as a pressure, a flow, a concentration, a heart rate or a lab value. It is never stored as a fixed number and never set.
_Avoid_: output, computed value

**Target**:
A value or range that a check compares a produced quantity against, such as an anchor, a healthy range or a within-subject variation. Every target rests on the literature, and only a healthy range or a within-subject variation may also rest on an inference record, which adjusts a sourced one by a sourced shift or, for an amount no method can measure, reasons from the sourced flows into and out of it (rule 16).
_Avoid_: golden value, goal

**Anchor**:
A target a produced quantity must meet when the start state is solved, stated with its measurement method and averaging window. An anchor is never a parameter's value. Methods are named as current charting practice names them (an arterial-line pressure is charted as from the arterial blood pressure monitor); that naming follows practice and is not a law, since practice can improve.

**Anchor statistic**:
What an anchor's value summarizes: an instant, a cycle mean of the grid's samples, a cycle time mean or a window mean. An anchor on a pulsatile quantity is a cycle mean or a cycle time mean.

**Cycle time mean**:
A reading's integral over the cycle divided by its period. Admission computes it with its stage weights and an observer by integrating each accepted step; it is distinct from the cycle mean of the grid's samples.

**Cycle**:
One pass of a periodic goal from the anchor moment, on an equal grid of intervals, split into legs at located crossings. The packet states it, so the packet's hash covers it, and a cycle mean reads it. A cycle a body times for itself names its clock, whose wrap is the cycle's end.

**Leg**:
A part of one admission interval between knots, on which the modes and drives hold still; two Radau IIA stages solve it. Not a span, which is a core's step.

**Located crossing**:
A guard crossing that admission places inside an interval: its time is an unknown and its guard's root a row, the state before it ends one leg, and the reset it fires starts the next.

**Healthy range**:
The target for one reading, the central 95% of healthy adults over the averaging window their study used, matched to the patient in activity, sex, age or method wherever a source shows that one of these shifts the reading. It comes from a primary study, else a compiled source or a textbook value at its tier (section 6), else an inference record that adjusts a sourced range by a sourced shift (record 0004).
_Avoid_: normal range, normal limits, reference range

**Healthy-range set**:
Every healthy range and within-subject variation, with the source and inference records behind them, either reviewed or a synthetic test fixture. Physiology never reads it, so it is not part of the run's identity, and correcting a value in it rechecks any replay without changing the run (record 0005).
_Avoid_: normals, reference table

**Within-subject variation**:
How far one healthy adult's own reading, or the change in an amount in their body over a day, varies from one day to the next under the same conditions, as an SD from a primary study, else a compiled source or a textbook value at its tier (section 6), else an inference record that adjusts a sourced one by a sourced shift or, for an amount no method can measure, reasons from the sourced flows into and out of it. The return check allows a reading to change by up to 1.96 × √2 times it, the reference change value without its analytical part, and the certificate allows an amount to drift by up to 1.96 times it over any 24 hours (record 0004).
_Avoid_: intra-individual variation, day-to-day noise

**Snapshot**:
The value of a produced quantity at one time and site, by one method.

**Source record**:
One located claim in clinically reviewed literature: the source, the page or table, the claim, the population measured, the method and the tier (how strong the source is for that claim, section 6).
_Avoid_: evidence record

**Tier**:
How strong a source is for one claim (section 6). Primary data from the target population ranks first, then a compiled source (a reference compilation, review or consensus standard), then a textbook value, then inference. A compiled source or a textbook may support a magnitude, a range or a shape, with a capped certainty and a locator (table or page; edition and page for a textbook).

**Inference record**:
A model's inferred range for a parameter or a number of the patient's day that no source covers, for a healthy range or within-subject variation it adjusts by a sourced shift, or for the within-subject variation of an amount no method can measure, with the population, the model that made it, its reasoning, the source records it reasons from and the search that found no source. It is never a source record: it has no tier, its value displays as inferred, and a source replaces it once one covers the same value.
_Avoid_: estimate, assumed value

**Population record**:
A parameter's range in a stated population (a mean and spread, quantiles or an interval), with the source records behind it and the parameters it varies with.

**Value provenance**:
How a packet value was set: specified (cited), sampled (drawn from a population record), derived (by an identity), calibrated (fitted at admission), inferred (by a model, through an inference record) or authored (chosen inside a population record's range, with a reason). In a synthetic fixture a note stands where a source would, and a value set by hand is a fixture value. A start value admission moves is solved.

**Synthetic fixture**:
A packet or healthy-range set of obviously synthetic test values with no citations. The arena accepts only this kind.

**Validity range**:
Where a law's form is trusted, with its basis. A state outside it still publishes, and the step records the excursion.

**Developer reviewer**:
The person who reviews the software and confirms the arena's pick.

## Reading the body

**Observer**:
Anything that reads the body without changing it, such as the monitor, the chart's vital readings or a lab result. It reads each accepted step in order through a declared set of readings (a lens) and keeps its own state.

**Observation**:
A snapshot an observer takes, with its site, method, time taken and time resulted. It never writes back.
_Avoid_: finding

**Lens**:
A compiled set of readings (channels and an output grid), hashed apart from the body, so a new lens applies to any replay without changing physiology (I7).

**Channel**:
One reading in a lens, defined by the method that takes it, the produced quantity and site it reads, its window and delay, and its measurement error. A channel reports a canonical unit when its row's dimension implements `HasUnit`.

**Output grid**:
The instants a lens reads: every whole multiple of one period. No law reads it and it never cuts a step.

**Reference interval**:
A range an observer may flag a reading against, with its evidence. Physiology never reads it.

**Monitor**:
The clinician-facing observer that shows the patient's vital signs in real time as a bedside monitor does: numerics, waveforms, trends and alarms (section 6).

**Alarm limit**:
A threshold on a monitored vital that alarms when crossed. It is a monitor setting, not part of the packet.

**Chart**:
The clinicians' documentation of the patient (assessment, vitals, medication administration, labs, progress notes). It writes chart entries, never state. Simulating the documentation is part of the simulation.

**Chart entry**:
What a clinician documented about the patient. It is never state, and a note is never parsed into physiology.
_Avoid_: chart truth

## The clinical workspace

**Clinical workspace**:
The prototype in `clinical-workspace/` where clinicians chart one synthetic patient beside a bedside monitor fed a recorded run. It reads the engine's output and never builds or runs the engine.
_Avoid_: EHR, EMR

**Chart service**:
The small service that owns the chart in Postgres. It takes chart entries, amendments and device messages, stamps their times from the patient clock, and answers the monitor and the workspace, which are its clients.

**Flowsheet**:
A grid of the chart by minute of patient time, each vital with its monitor readings and its chart entries in separate rows. It is computed from the chart and stores nothing.

**Care time**:
The patient time a chart entry is about. The clinician types it, or leaves it blank for now.
_Avoid_: event time, effective time

**Charted time**:
The patient time the chart service took a chart entry. An entry charted after its care time is late by the difference.
_Avoid_: entry time, timestamp

**Amendment**:
A new version of a chart entry, written by any clinician, that names the version it replaces. The earlier versions stay in the chart.
_Avoid_: overwrite, correction

**Write id**:
The id the workspace gives each chart entry and amendment it sends. The chart keeps it on the version that write made, so the same write sent again gets the same answer and is never charted twice.
_Avoid_: idempotency key, request id

**Entry kind**:
What a chart entry is, such as a vital or a note. Every kind shares the entry's patient, author, care time, charted time, write id and versions, and each defines its own content. The chart refuses a kind it does not know.
_Avoid_: entry type, template

**Content**:
The named fields an entry kind defines and each version of an entry fills, such as a vital and its value, or a note's text. Postgres keeps each kind's content in a table of its own, with a typed column per field.
_Avoid_: body (the simulated body), payload

**Fixed field**:
A field of an entry kind's content that every amendment keeps, such as which vital a vital entry is about. The chart refuses an amendment that changes one, and so does Postgres on its own.

**Note**:
A chart entry of free text by its author. It is never parsed into physiology.

**No source**:
A device's statement that it has no channel for a vital, so it shows no number for that vital, never a zero.
_Avoid_: unavailable, N/A

**Missing**:
A second of a vital that the device's latest statement calls sourced, up to the earlier of the run's end and the second before now, with no reading of that vital in the chart. When the reading arrives later, that second shows it as late instead.
_Avoid_: gap, lost

## The software

**Layer**:
One level of the architecture in section 1.

**Contract**:
The core contract (`ng-contract`): the map, the language laws are declared in, the compiler that checks them into one body, and the solver interface. It is the only meeting point of laws and solver. Detail: `docs/architecture/solver-contract.md`.

**System crate**:
The code of one system, such as `ng-renal`: laws declared once per site class, owning no pool.
_Avoid_: organ crate

**Record crate**:
`ng-record`: the state, the ledger, the pending events and the check that accepts or refuses each step. It is the only code that changes state.

**Physiology closure**:
The crates a step's arithmetic runs through: the rows the crate table in `docs/architecture/solver-contract.md` marks yes, which are the contract, the system crates, the solver and the record crate. It admits no crate from outside the workspace.

**Fragment**:
What a system crate declares: its laws, ports, parameter slots, modes and streams, as data the contract compiles. No fragment runs during a solve.

**Scope**:
What the code's `Assembly` issues each card once while it builds an assembly: the builder its laws are declared on and the ports that grant only what the card owns at rung 0. A card outside the slice is issued fresh, or its scope takes over the builder its held stand-ins wrote to, so it keeps named holds beside its crate's laws.

**Kernel**:
One law's closed expression graph, built once at declaration from the contract's own operators. It reads no time step, solver, state store or host math.
_Avoid_: callback

**Site term**:
A named part of a kernel's graph, declared once on a site set and holding no row, that a law on a set that includes its set adds to one of its values. Compilation writes it into the law's program at each site of its set and leaves the program as it was at every other site. A refused step names the site term when the op that failed is the term's alone.

**Explicit field**:
A field with no row. Compilation writes its expression into each program that reads it, where the read stood, and names each op it writes for the field's law, so a refused step there names the field. Blood chemistry's port issues carbon dioxide's partial pressure in blood as one.

**Compiled body**:
The checked, immutable result of compiling the map and every fragment. A solver core sees only this, through the solver interface.

**Model hash**:
The hash of the compiled body, map included. A finer map or a changed law gives a new hash; parameter values are not in it.

**Solver**:
The numerical core that advances the state over one step. It sees the compiled body only through the contract's solver interface.

**Solver interface**:
The one seam between the compiled body and a solver core. Every core implements all of it, and no adapter sits between cores.
_Avoid_: adapter

**Solver core**:
One implementation behind the solver interface. The arena compares solver-A, the compiled conservation graph, and solver-B, the beat-synchronous ledger stepper.
_Avoid_: candidate A, candidate B

**Resolution**:
A solver core's declared settings: method, version, arithmetic profile, event rules, tolerances and partition policy. It is part of the run identity.

**Arithmetic profile**:
The floating-point operations a run may use: correctly rounded add, subtract, multiply, divide and square root, plus the contract's own versioned routines. It is why a replay gives identical bits.

**Extent**:
The amount a transfer moved over one step, kept as gross forward and reverse parts and produced only by summing evaluated rates. A reaction's extent counts turnovers.

**Stage witness**:
The record of each numerical stage a step used (its time, point and weight). Stages attested to the record's own `AcceptedHead` via the crate-internal `ProblemSeal` (unforgeable under `forbid(unsafe_code)`) are verified directly without redundant re-evaluation of the contract's own pure evaluator, while any unattested or mixed stage is re-evaluated on the record crate's own values before the step can be accepted.

**Stage set**:
The stages a ticket must show under its run's declared scheme, read from the ticket alone. A backward Euler ticket under 2 ns shows one whole stage. Otherwise the doubled scheme shows the doubled set, the whole ticket at weight zero and then its two halves, and the halved scheme shows the halved set, the two halves alone, except after a breakpoint, where it shows the doubled set. The doubled set's error estimate is the difference of its two ends. The halved set's is half the ticket's length times the change in slope from the first half to the second, measured from the start: the second difference of the halves when they are equal, and on an odd ticket a weighing by their lengths that reads no error on a straight line.

**Reference integrator**:
The fully coupled backward Euler core in `ng-validate`, run at three refinements, against which the accuracy gate and the split measurement measure each solver core.

**Split measurement**:
How a core that evaluates some blocks apart within a step earns trust: its split trace and the reference integrator's, on one grid of one case, are compared family by family, and the reference's own error, its distance from a run with steps twice as long, counts against the same budget. Only a split measurement qualifies a split, and no run it measures is scored.

**Split trace**:
One run's state, exchange integrals, observations and event times on a grid, drawn from admission one accepted head at a time, each kept only when the extents of the step that made it name the run, the head before it and that head. It never rests on samples a caller supplies.

**Bench integrator**:
An explicit Heun integrator that serves only as a test bench, never as a solver core (rule 8).

**Arena**:
The benchmark that runs the candidate solver cores on the same compiled body and picks one, on conservation, accuracy, replay and speed.

**Arena protocol**:
What a score spans from the 06:55 admission, how many times the arena times that span, and the error scales and minimum interval every solver core it scores declares. The certificate's sliding windows cover the span, and the arena fixes everything else: the slice, its fixture packet, the day plan and every policy. The arena has two, the pick protocol and the milestone protocol, at the same error scales and minimum interval.

**Pick protocol**:
The arena protocol every solver core is scored on, so the arena picks from its scores: 24 hours from the 06:55 admission, one 24 h window, timed twice.

**Milestone protocol**:
The arena protocol the picked solver core runs once, the run I19's check needs, on synthetic values: 48 hours from the 06:55 admission, every sliding 24 h window, timed twice. A core that fails it reopens the pick.

**Slice**:
The systems the arena runs for real: pulsatile cardiovascular, fluids, renal, a minimal nervous baroreflex, the receptor layer and the boundary port, over an arena protocol's span with synthetic values.

**Whole body**:
All 13 systems, the receptor layer and the boundary, as body ticket 01 plans them at rung 0. Its census accounts for every arrow of the coupling map, field by field.

**Assembly**:
The set of systems one compiled body holds: the slice or the whole body. Each assembly has its own census. The code's `Assembly` is the builder that issues each card's scope and compiles one body from them: it builds an assembly in this sense and is not one.

**Synthetic test assembly**:
A body a contract test compiles with synthetic values to exercise a contract interface apart from any production caller (record 0011). It is neither the slice nor the whole body, so it is no assembly in the sense above and has no census.

**Held stand-in**:
A system's laws that stand in for physiology, held by a declaration that names every route on which they supply or remove an amount, so stability bought with held support shows in the certificate. A card outside the slice stands in whole, and a card with a crate keeps only its named holds this way.
_Avoid_: stub, mock

**Coverage manifest**:
The compiled list of which conserved combinations close inside the slice and which rest on held stand-ins: each held declaration with its routes, the spaces it holds at every site, the species it holds by site set, and its validity, each route's columns, and each held pool with its own combination.

**Held support**:
What a held stand-in moves across the boundary on one route. The certificate reports, for each route, the most any window carried into and out of the body.

**Certificate**:
The automatic check that every conserved quantity balances, that charge never drifts, and that every other quantity drifts over every sliding 24 h window no further than its within-subject variation allows (record 0004). It shows stability, not accuracy.

**Window between edges**:
A window of the certificate from one rhythm edge to the first edge at least the policy's length later. Every edge from the settling time on opens one, and every earlier edge too where the policy states a rate for the stretch before it. One edge can close several, and each is judged on the values after the steps that end at its two edges. It allows each rated conserved quantity its edge rate times the window's own length. It adds a check and takes none away: every conserved quantity keeps its sliding windows of one fixed length.

**Edge rate**:
A conserved quantity's allowance between a rhythm's edges, a rate in its own units a second. A window between edges allows the rate times its whole seconds plus the rate's exact share of the rest, so a steady leak is refused at one size at any period of the rhythm.

**Settling time**:
The time from admission from which edges open windows between edges. A policy may state an edge rate for the stretch before it, and a window then takes the rate of the stretch its opening edge is in.

**Stopped rhythm**:
A stretch with no edge longer than the policy allows: from admission to the first edge, between two edges, or from the close of the last window judged to the head. The certificate names it as its own failure.

**Healthy-range check**:
The check that each reading in the lens stays inside its healthy range for what the patient is doing at that moment. With the certificate and the return check, it decides the first milestone (record 0004).
_Avoid_: health check, normal-range check

**Return check**:
The check that the patient meets the anchors again, within the change their within-subject variation allows, at the same time of day on each later day of the run, with nothing reimposed since admission. With the certificate and the healthy-range check, it decides the first milestone (record 0004).
_Avoid_: re-anchoring, daily reset

**Activity**:
What the patient is doing that a source shows shifts a reading, such as asleep or seated after a meal. A run's day is a series of activities, each from its start until the next, and a change is the instant one gives way to the next. The healthy-range check matches each window to the activity it lies in, and a window across a change, or in the time the change's shift lasts, takes the change's own range (record 0004).
_Avoid_: state, phase, mode

**Bare lens**:
A lens's readings with no window, delay or measurement error: each grid instant's value, or each grid period's time mean for a reading that integrates. The healthy-range check and the return check read a run through it and slide their own windows (record 0004).

**Whole period**:
The whole span of one activity, such as the night, when a healthy range's study averaged over it. The healthy-range check judges each whole period the run holds and counts the ones the run's start or end cuts.

**Coverage gap**:
Something a check could not judge: a reading, an activity or a change with no healthy range, an anchor with no within-subject variation or no bare reading, a morning the run did not reach, a range whose activity or change the run holds but which judged no whole window or whole period, a reading that gave no value, or a check that judged nothing at all. Each is named and blocks the verdict, and none leaves a reading unchecked silently (record 0004). It is not a missing reading in the chart. A whole period the run's start or end cuts, and a stretch of values beside a change with a range of its own that no window of their activity's range held, as at the run's start or end, are not coverage gaps: the healthy-range check counts them, names the stretch, and does not block.
_Avoid_: skipped, exempt

**Accuracy gate**:
The arena check that runs a solver core on manufactured cases with known answers and against the reference integrator, because a step can close every ledger and still be wrong.

**Slice window**:
A stretch of the slice that the accuracy gate runs against the reference integrator at three refinements, because it has no closed form. The first is admission, a posture change and a meal. The finest refinement stands for the solution, and a core may stand no further from it, on any compared value, whole-beat net or mode transition, than the coarser refinements do.

**Replay gates**:
The arena checks that pace, resuming, late events, rewinding, extra evaluations and attached observers never change physiology bits, and that a step policy moves no event further from the reference integrator than a declared tolerance.

**Throughput**:
The arena's speed evidence for one run: the wall time of each repeat of its window with full waveform, read from a wall clock the host passes in, with admission timed apart. Every repeat is kept, each must end on the same seal, and none of it enters the certificate.

**Cost line**:
One line from `tools/bench/run.py cost` that gives an assembly's cost over its first simulated minute, from one admission. It lists the rows, unknowns, columns and Jacobian nonzeros, the steps and solves, the user instructions for each simulated second, and the wall time. A solve is one trial the record asks a core for, a landing or a refused trial included. Body 26's budget is stated in the instructions, which hold to a few parts a million at any load. The wall time is reported only. The fields come in a fixed order, with units in their names.

**Numerical health**:
The arena's evidence of how hard a solver core worked for one run, beside the certificate and never in it: its refusals by reason and by refusal source, its floor faults and its validity excursions. A floor fault is the engine fault with no admissible step, a refusal at the minimum interval or past the retry budget. A faulted run reports its health up to the fault, and every repeat must report the same.
_Avoid_: health check (that is the healthy-range check)

**Day check**:
A deterministic check drawn from the contract's day table that reads one produced quantity around one event of the day plan. It compares the quantity's mean over the time of a window after the event with its mean over a baseline before it, or for a meal with a counterfactual run's same window, and reports pass, fail or not available yet. A response is a change of more than three noise floors and at least the declared tolerance. It shows that the engine's structure answers the way the table says, never clinical validity.
_Avoid_: body check, judge

**Day plan**:
The schedule day checks read around: sitting up at 07:00, meals at 07:30, 12:30 and 18:30, lying down to sleep at 23:00 and waking at 06:30, from the 06:55 admission. One plan makes both a run's boundary events and the occurrences its checks read. The slice reads no sleep, so the plan carries none and the sleep rows stay not available yet. The arena's fixture packet holds no day, so the plan's events reach the port as plain events.

**Beat**:
The accepted steps from one beat edge to the next, one cardiac cycle of a run. A day check reads each quantity as one mean per beat, timed at its end.
_Avoid_: cycle (the packet's equal-interval pass)

**Day trace**:
One mean per beat of each quantity the day checks read, folded from each accepted step while a run steps, with which of the plan's events applied. It is never rebuilt from history or taken from a previous run.

**Minute trace**:
One mean per whole minute of each row a run names, from the run's first head, with each accepted step's value held over its length. It is folded from each accepted step while the run steps, never rebuilt from history or taken from a previous run, so a day run of the body that stops at its certificate's first failure and is carried on folds one trace through both parts. The day checks read a day trace, never a minute trace.
_Avoid_: day trace (one mean per beat of what the day checks read)

**Counterfactual run**:
A run from the same start with one meal of its day plan removed. That meal's day checks read against it, so the posture change and earlier meals cancel.

**Noise floor**:
The sample standard deviation of a quantity's beat means over its baseline window.

**Declared tolerance**:
What a core's declared error scales allow a row at a value: the absolute scale times the row's natural size plus the relative scale times the value, carried through a sum, ratio or product of rows.

**Score**:
The arena's result for one solver core under one arena protocol: the run the arena timed, with its throughput and numerical health, a certificate of the history that run ended on, accuracy evidence of its solver core on every manufactured case and the first slice window at the model-default bound, replay evidence of its run identity, and the day checks of its day plan, whose fed run must end on its seal. Each part is its own result with the policy values it was judged by, so a failed part leaves the others standing. A part from another run, or from a gate that did not run, is missing evidence and never a pass.

**Policy value**:
A model default the validation crate sets for a gate and every result reports: the accuracy tolerances, a slice window's margin, distance floor, landing tolerance, grid and reference refinements, the error scales, each core's minimum interval, the certificate's closure floor (its relative part is the contract's `CLOSURE_RELATIVE`, which admission reads too; a certificate's result reports it and `InitializationProvenance` does not) and the count of last places one row update may round.

**Pulse**:
The Pulse Physiology Engine, a reference to compare against and never a pass bar (rule 6). A Pulse diff, a match to published data and clinical validity are three separate claims.
_Avoid_: oracle

**nightingale-pulse**:
The repo that holds the Pulse port, the playground, the kernel, the chart and the UX work. This repo reads it only at the commit `docs/adr/0001-native-engine-repo.md` names, and cites its records as pulse 000N.

**Atlas**:
`docs/atlas/`: one card per system and the coupling map that joins them. It is frozen, and the SRS and the contract win where it disagrees with them.

**Statechart**:
A TLA+ model in `docs/statecharts/` that TLC checks, drawn as a Mermaid chart of states and arrows. Not the chart, which is the clinicians' documentation.
_Avoid_: chart (for a statechart)

**Coupling map**:
The atlas's map of how systems affect each other: shared substrates and 38 direct couplings. Not the map of sites.

**Census**:
How the coupling map's 38 arrows stand in one assembly, the slice or the whole body, counted by the compiler. In the slice an arrow is live, an input, a sink, an anatomy relation, outside or unresolved. In the whole body it is an anatomy relation or names fields, each wired or held, and only a wired field is carried. It is live when it wires one and held when it holds every one, and every arrow is mapped, since a held field's home is its holder.

## Systems

The 13 atlas systems by id: CV cardiovascular, RS respiratory, NS nervous, RN renal, HP hepatic, GI gastrointestinal, EN endocrine, BC blood and acid-base chemistry, HC hematology and coagulation, IM immune and inflammation, FL fluid compartments and the endothelium, MT metabolism and thermoregulation, MS musculoskeletal and skin. Each has one card in `docs/atlas/`.

**Receptor layer**:
`ng-receptor`: the binding of transmitters and hormones to receptors at each site, and the effect that binding has on the laws that read it. It owns laws, like a system, but is not one of the 13.

## Learned models

**Generative physiology model**:
A learned, action-conditioned model of one patient's physiology that carries its own state through an encounter, outside the engine. The engine teaches it offline through public interfaces, and what it predicts is never a source or a target (rule 16).
_Avoid_: learned engine

**Teacher run**:
A run of the slice that a program outside the workspace makes through public interfaces, to train or judge a generative physiology model. It is a reference for the learned model, never a target.
_Avoid_: ground truth

**Named total**:
The sum of a fixed set of pools of one species that a generative physiology model carries as its state. It changes only through transfers derived from the engine's columns, so it balances by construction.

**Beat edge**:
The accepted step end at which the rhythm's phase resets, where a guard's landing puts it. A teacher run reads its state and ledger at beat edges, where both are exact.
_Avoid_: cycle boundary

**Run spec**:
The canonical text that tells one teacher run its solver core, its end, its posture events, the closed-loop rule it follows if any, and its audit variant. Its spec id, the digest of the text and the capture version, names the run's directory; the run identity in its summary names what the engine ran.
_Avoid_: run id

**Beat reading**:
One beat of a teacher run, which the driver computes once: the heart rate as one over the beat's length, the beat means of arterial pressure and filtration, and the stroke, the net water the aortic valve passed over the beat.

**Catalogue**:
The names of a compiled body's rows, columns, conserved quantities, modes and lens channels, in the order a teacher run's tables hold them. Every run directory carries one, with the model hash it names.
_Avoid_: schema (ticket 05's list of named totals), index

**Seal log**:
A course's accepted revisions in order, each with its end time and seal: from admission's revision 0 for a run, and from the revision after the checkpoint for a branch.

**Start history**:
The postures a teacher run holds from the fence until its history ends, before the posture change or the encounter a check reads.

**Response feature**:
One of four numbers that measure a posture change against a baseline: the heart-rate rise at its peak and the arterial-pressure fall at its three-beat-mean nadir within 30 s, and the heart-rate and pressure changes averaged over 240 to 300 s after.

**Feature floor**:
The smallest difference in a response feature the teacher audit reads as real: the larger of its synthetic measurement error over the root of the beats it averages and its change at a smaller step cap.
_Avoid_: noise floor (the day checks' baseline standard deviation)

**Teacher audit**:
The check, before any training data exists, that the slice on one solver core is a usable and informative teacher. Its technical gate holds the core to its pins, to itself across checkpoints, variants, prefixes and a closed loop's replay, and to every ledger and beat; its informativeness gate asks whether start histories and the slow component can show anything.
_Avoid_: validation (ticket 09's cases)

**Belief**:
A distribution over hidden traits, reduced state and counterfactual challenge responses inferred outside the engine from the observations and chart entries available up to one simulated instant, together with each next reading's or maneuver's expected information gain. It is a fourth kind of fact beside state, observations and chart entries (rule 1): it carries an untested, approximate or validated provenance label and never writes state, observations or the chart.
_Avoid_: physiology truth, chart entry, reading

**Metamer**:
Two lawful pairs of patient traits and start histories whose engine runs stay indistinguishable within observation error up to a simulated instant on the readings so far, and diverge beyond the teacher's numerical floor afterward or under a challenge.
