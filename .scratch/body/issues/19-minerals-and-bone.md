# 19: Minerals and bone

Type: task
Status: open
Blocked by: 13, 15, 17, `.scratch/research/issues/15-law-forms-slow-books.md`

**What to build:** Calcium, phosphate and magnesium are species with a fast partner pool in bone and cells. Meals deliver them, the gut absorbs a share of each, the kidney excretes them, and parathyroid hormone holds calcium. Phosphate and magnesium return after a load through the kidney's saturable reclaim. This is pass 2: until it lands, the three are held stores with balanced flows. If research 06 keeps total calcium and phosphate in the lens, it is pass 1 and joins ticket 24's blockers.

**Releases:** the minerals' held stores with balanced flows: absorption, bone and cell exchange, and excretion.

A fed body refuses charge after a meal until this ticket gives calcium and magnesium a way out by the kidney: the meal pairs them with chloride, filtration keeps them back and passes their chloride, and the urine carries that charge. Ticket 13 claims no charge check on a fed body.

- [ ] Tests: each exchange and excretion law matches its form at stated points
- [ ] Run: each book closes over a synthetic day, and a meal's phosphate moves into cells with insulin
- [ ] Run: a meal with the kidney's reclaim alone and no bone bed. The bone bed stays only if total calcium and phosphate leave their healthy ranges without it (record 0002)
- [ ] The certificate passes on the whole body, and the body's trace is updated with one sentence on why it moved
- [ ] Cost: unknowns and rows before and after, and wall time for each simulated second against ticket 26's budget

**Non-goals:** bone remodeling, calcitriol as a moving hormone, and calcitonin.

From [research 15](../../research/issues/15-law-forms-slow-books.md): ticket 01 gives magnesium no bone bed cells, so [ticket 03](03-whole-body-lists.md) lists them or this ticket drops magnesium's bone pool. PTH moves only calcium's reclaim threshold, and if a meal takes phosphate out of its healthy range, PTH's effect on phosphate's threshold is the first term to add.

From [research 14](../../research/issues/14-law-forms-volume-and-acid.md): the acid balance counts calcium as its whole amount until this ticket's row states ionized calcium, and as its ionized amount after. It counts magnesium as its whole amount, because no row states magnesium's ionized share.

From [research 13](../../research/issues/13-law-forms-gut-and-fuels.md): a meal's minerals leave the stomach with every other species by its emptying row. Its fecal exit, as [ticket 13](13-gut-absorbs-a-meal.md) builds it, is a declared share of what the stomach empties of water, sodium and potassium, with chloride paired (research 13 line 39), and the minerals' fecal exits stay held until this ticket, which states their form and what each mineral declares. Research 13 states insulin's receptor effect `E_ins`, which phosphate's uptake into cells reads, in the interstitium of the muscle and fat beds and at the liver bed. [research 15](../../research/issues/15-law-forms-slow-books.md)'s phosphate row reads that effect in every bed's cells, so this ticket limits phosphate's uptake with insulin to those beds or states the effect in the others.

A finding of the plan review, for this ticket's run to settle: [research 13](../../research/issues/13-law-forms-gut-and-fuels.md)'s fecal exit leaves in a fixed proportion to absorption, so the share of a meal's calcium or magnesium that is absorbed is `f_i` at any load, and the saturable term changes only how long the lumen takes to empty. [research 15](../../research/issues/15-law-forms-slow-books.md) chose the saturable term so that the share falls as the load rises. If the run cannot show that fall, the minerals' exit needs a term that does not follow absorption, such as the onward flow first order in the lumen's contents that research 13 names as the competing form.

Ticket 13 replaced that exit for water and the salts by a declared share of what the stomach empties (research 13 line 39), and the minerals' exits stay held until this ticket states their form. A declared share of what the stomach empties also fixes the absorbed share at any load, since what is absorbed is what empties less that share (algebra on the form, not a run), so the check above stands for whichever form this ticket states.

From [ticket 29](29-the-charge-default.md): a meal that brings calcium or magnesium with phosphate moves the sum of fixed charges, which the certificate holds at the closure floor until [ticket 18](18-acid-loop.md) changes that rule. Until ticket 18 lands, this ticket's meals pair each cation with chloride, as ticket 01 says.

From [ticket 03](03-whole-body-lists.md)'s Answer: magnesium may sit in cells, and `Tissue::Bone` names the bone bed, so magnesium keeps its bone pool.
