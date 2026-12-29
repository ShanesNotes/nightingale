# 04: The day

Type: research
Status: open
Blocked by: 01
Data: day.carbohydrate.intake.daily, day.cl.intake.mars520_9g, day.energy.intake.daily, day.fat.intake.daily, day.fiber.intake.daily, day.k.intake.daily, day.k.intake.mars520_9g, day.meal.breakfast.energy_share, day.meal.breakfast.time, day.meal.dinner.energy_share, day.meal.dinner.time, day.meal.lunch.energy_share, day.meal.lunch.time, day.meal.main_meals.energy_share, day.meal.snacks.energy_share, day.na.intake.daily, day.na.intake.mars520_9g, day.protein.intake.daily, day.room.humidity.mars_ward, day.room.temperature.comfort_pmv_clothed, day.room.temperature.functional_tnz, day.room.temperature.mars_ward, day.sugars.intake.daily, day.water.intake.beverages.20_50, day.water.intake.food_and_fluids, day.water.intake.food_and_fluids.range, day.water.intake.moisture_food.20_50, day.water.intake.plain_beverage.men, day.water.intake.total_dietary.men, day.water.oxidation.food, day.water.oxidation.food.range

**Question:** What are the numbers of the day the reference man lives (record 0004), so that water, energy and ion balance close?

- [ ] Water intake closes over 24 h with urine as a produced quantity
- [ ] Energy intake equals expenditure from the bed sum and the schedule, and macronutrient shares stay sourced
- [ ] Sleep, posture, meals, drinks and room conditions are sourced, or carry an inference record naming its search

## Notes

- **Sourced daily intake (WWEIA/NHANES 2017 to March 2020, Table 1, males 30 to 39 y, n = 535):** energy `2688 +/- 70.3 kcal/d`, protein `101.2 +/- 2.92 g/d`, carbohydrate `304 +/- 8.7 g/d`, sugars `130 +/- 7.0 g/d`, fiber `19.3 +/- 0.83 g/d`, fat `106.5 +/- 3.62 g/d`, Na `4375 +/- 100.6 mg/d`, K `2988 +/- 80.0 mg/d`. At `4/4/9 kcal/g`, protein + carbohydrate + fat give `2579.3 kcal/d`; the `109 kcal/d` residual matches alcohol suppressed in 30 to 39 y (`14.9 g/d` in males 20+).
- **Controlled Na/K/Cl intake (Birukov 2016, Mars520 9 g/d salt phase, 60 d, n = 6 healthy men):** Na `3278.7 +/- 510.5 mg/d`, K `4233.4 +/- 650.2 mg/d`, Cl `5006.2 +/- 907.0 mg/d` (molar Cl/Na ratio `0.99`).
- **Water intake divergence:** ICRP 89 Table 2.30 (`2600 mL/d` food and fluids, range `2000 to 3000`, plus `300 mL/d` oxidation, range `200 to 400`, totaling `2900 mL/d`) balances ICRP 89 losses (`1600` urine + `690` insensible + `500` sweat + `110` faeces). Drewnowski 2013 (NHANES 2005 to 2010 US men, n = 7614) reports `3779 +/- 26 mL/d` total dietary water excluding metabolic water (`1179 mL/d` higher) and `1153 +/- 23 mL/d` plain beverage water; adults 20 to 50 y (n = 8389) take `2940 +/- 20 mL/d` from beverages and `590 +/- 5 mL/d` from food moisture.
- **Meal schedule (Kant and Graubard 2015, NHANES 1971 to 2010 regression, predicted US men 2007 to 2010):** breakfast `7:59 +/- 3 min` (`16.4 +/- 0.3%`), lunch `12:37 +/- 3 min` (`24.2 +/- 0.5%`), dinner `18:23 +/- 5 min` (`36.2 +/- 0.5%`), main meals `77 +/- 0.4%`, snacks `23 +/- 0.4%`. The regression `n` reflects the pooled 1971 to 2010 sample (footnote a of Tables 3 and 4).
- **Energy expenditure gap:** WWEIA mean intake (`2688 kcal/d`) sits below ICRP 89 reference TEE (`2800 kcal/d`, Table 2.29 p. 24) and Schulz and Schoeller inactive males (`12.0 +/- 2.54 MJ/d` = `2868 kcal/d`, ICRP 89 Table 4.7 p. 78) by `112 to 180 kcal/d`.
- **Room conditions and gaps:** Kingma 2014 models a clothed (1 clo) seated male at `v_air = 0.1 m/s` and `RH <= 50%` with functional TNZ `14.8 to 24.5 degC` and Fanger PMV comfort `21.5 to 25.1 degC`; Birukov 2016 reports controlled ward bounds `18 to 25 degC` and `30 to 85%` RH. Still unsourced in the store: sleep duration/timing with SD or CI (Walch 2016 reports only outlier-filter peaks `23:00`, `07:00`, `8 h`; Toften 2022 full text absent), daily posture time budget with spread, thermoneutral RH/air-speed distributions, daytime clothing clo distribution, and sleeper bedding.

From [research 12](12-law-forms-heat.md): the store's searches found no source for a sleeper's bedding. One abstract outside the store (J Therm Biol 117:103713) measures duvets of 3.81 to 8.93 clo, and research 12's dry loss row takes bedding as its one insulation value.
