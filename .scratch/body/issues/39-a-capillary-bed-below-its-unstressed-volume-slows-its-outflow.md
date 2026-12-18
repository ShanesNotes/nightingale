# 39: A capillary bed below its unstressed volume slows its outflow

Type: task
Status: resolved
Blocked by: none

**What to build:** The liver bed sits just below its unstressed volume at rest with a soft wall, so its pressure rests on the abdomen's and nothing slows its outflow as it empties. In a fast the blood takes its loss there, and when the blood's water has fallen by about 175 the bed empties and the first law that divides by its water refuses. A map marks only vessel segments as veins, so a bed has no collapse branch. The fault is the circulation's and not the gut's, so this ticket owns it, and [ticket 13](13-gut-absorbs-a-meal.md) lands no change for it.

This ticket builds the collapse branch veins have, for a bed, which needs the contract to let a map mark a bed (`AnatomyBuilder::vein` and `Sites::Veins` take vessel segments only). A share of the drained pool on each sinusoid flow was tried on a prototype and declined: it stops the refusal and leaves the liver bed near empty, it edits the hepatic stand-in, and one pair of runs showed admission 1.54 times as long.

- [x] Run: a fast past a blood water loss of about 175 no longer empties the liver bed, and no law that divides by its water refuses. `a_fast_past_the_blood_water_loss_that_emptied_the_liver_bed_leaves_water_in_it` in `body_gut.rs` holds it on a synthetic water loss out of the central veins, not on hours of fasting

**Non-goals:** a change to the gut's laws, the kidney's answer to volume, which is [ticket 17](17-volume-hormones.md)'s, and the day of three meals, which is [ticket 24](24-the-synthetic-day.md)'s.

What the runs showed, each run once, every value synthetic. On the prototype of ticket 13's plan, four drinks beside a fed day's meals did not hold the blood ([ticket 17](17-volume-hormones.md)), and the plain day of three meals reached this refusal at 57,801 s from the anchor moment. On earlier forms of that body, before its chloride row and its start guesses were ruled, a drink in a fast moved the refusal later by what refilled the blood, and the share of the drained pool carried the plain day to the morning with the blood 17.7% short of its admitted water, so ticket 13 does not take the share.

## Answer

A map marks a capillary bed as collapsible (nightingale#306), and the walls give a marked bed the veins' collapse form while the whole body's map marks its liver bed (nightingale#308).
