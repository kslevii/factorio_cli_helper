mod common;
use common::{close, db, setup, stack};
use fac::cache;
use fac::calc::{BeaconSet, ModuleStack, Setup, beacon_module_allowed, module_allowed, rates};
use fac::data::{Energy, Machine};
use fac::inserter;
use serde_json::Value;

fn stacks(value: &Value) -> Vec<ModuleStack> {
    let Some(list) = value.as_array() else { return vec![] };
    list.iter().map(|m| serde_json::from_value(m.clone()).unwrap()).collect()
}

#[test]
fn matches_engine_measurements() {
    let db = db();
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/engine_2_1_28.json")).unwrap();
    assert_eq!(cases.len(), 37);
    let mut worst = 0.0f64;
    for case in &cases {
        let text = |key: &str| case[key].as_str().unwrap_or_default().to_string();
        let machine = text("machine");
        let recipe = case["recipe"].as_str().unwrap_or("iron-plate");
        let beacons = case["bn"].as_u64().unwrap() as u32;
        assert_eq!(beacons as u64, case["want"].as_u64().unwrap());
        let setup = Setup {
            machine: machine.clone(),
            quality: text("mq"),
            modules: stacks(&case["mods"]),
            beacons: vec![BeaconSet { beacon: "beacon".into(), quality: text("bq"), count: beacons, modules: stacks(&case["bmods"]) }],
        };
        let recipe = &db.recipes[recipe];
        let got = rates(&db, recipe, &setup, 0.0);
        let what = format!("{machine} {:?} x{beacons} {:?}", setup.modules, setup.beacons);
        let number = |key: &str| case[key].as_f64().unwrap();
        let speed = got.crafts_per_sec * recipe.time;
        close(speed / number("speed"), 1.0, 1e-4, &format!("speed, {what}"));
        close(got.effect.speed, number("sb"), 2e-4, &format!("speed bonus, {what}"));
        close(got.effect.productivity, number("prod"), 2e-4, &format!("productivity, {what}"));
        close(got.effect.consumption, number("cons"), 2e-4, &format!("consumption, {what}"));
        for (a, b) in [(got.effect.speed, "sb"), (got.effect.productivity, "prod"), (got.effect.consumption, "cons")] {
            worst = worst.max((a - number(b)).abs());
        }
    }
    println!("{} samples, largest bonus difference {worst:.6}", cases.len());
}

#[test]
fn built_in_productivity_works_where_modules_do_not() {
    let db = db();
    let belt = &db.recipes["transport-belt"];
    let got = rates(&db, belt, &setup("foundry", vec![stack("productivity-module-3", 4)], 0, vec![]), 0.0);
    close(got.effect.productivity, 0.5, 1e-9, "productivity");
    close(got.effect.speed, 0.0, 1e-9, "speed");
}

#[test]
fn limits_and_research() {
    let mut db = db();
    let gear = db.recipes["iron-gear-wheel"].clone();
    let full = setup("assembling-machine-3", vec![stack("efficiency-module-3", 4)], 0, vec![]);
    let got = rates(&db, &gear, &full, 0.0);
    close(got.power, 375e3 * 0.2, 1e-6, "consumption is at least 20%");
    close(got.drain, 12.5e3, 1e-6, "modules do not change the drain");

    let slow = setup("electromagnetic-plant", vec![stack("productivity-module-3", 5)], 0, vec![]);
    db.modules.get_mut("productivity-module-3").unwrap().effect.speed = -0.5;
    close(rates(&db, &gear, &slow, 0.0).effect.speed, -0.8, 1e-9, "speed is at least 20%");

    close(rates(&db, &gear, &full, 0.3).effect.productivity, 0.3, 1e-9, "research");
    close(rates(&db, &gear, &full, 9.0).effect.productivity, 3.0, 1e-9, "productivity limit");

    let extra = setup("assembling-machine-3", vec![stack("speed-module", 9)], 0, vec![]);
    close(rates(&db, &gear, &extra, 0.0).effect.speed, 0.8, 1e-9, "slots");
}

#[test]
fn module_permissions() {
    let db = db();
    let (gear, belt, oil) = (&db.recipes["iron-gear-wheel"], &db.recipes["transport-belt"], &db.recipes["advanced-oil-processing"]);
    assert!(module_allowed(&db, gear, "assembling-machine-3", "productivity-module"));
    assert!(!module_allowed(&db, belt, "foundry", "productivity-module"));
    assert!(module_allowed(&db, belt, "foundry", "speed-module"));
    assert!(module_allowed(&db, oil, "oil-refinery", "speed-module"));
    assert!(!module_allowed(&db, oil, "oil-refinery", "quality-module"));
    assert!(!module_allowed(&db, &db.recipes["iron-plate"], "stone-furnace", "speed-module"));
    assert!(!module_allowed(&db, gear, "no-such-machine", "speed-module"));

    assert!(beacon_module_allowed(&db, "beacon", "speed-module-3"));
    assert!(beacon_module_allowed(&db, "beacon", "efficiency-module"));
    assert!(!beacon_module_allowed(&db, "beacon", "productivity-module"));
    assert!(!beacon_module_allowed(&db, "beacon", "quality-module"));
}

#[test]
fn pollution_matches_engine() {
    let base = db();
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/pollution_2_1_28.json")).unwrap();
    assert_eq!(cases.len(), 28);
    for case in &cases {
        let number = |key: &str| case[key].as_f64().unwrap();
        let name = case["machine"].as_str().unwrap();
        let mut db = base.clone();
        let mut machine = db.machines.get(name).cloned().unwrap_or_else(|| Machine {
            speed: 1.0,
            ..base.machines["assembling-machine-3"].clone()
        });
        machine.pollution = number("base");
        db.machines.insert(name.into(), machine);
        let mut recipe = db.recipes["iron-gear-wheel"].clone();
        recipe.emissions = number("recipe_emissions");
        let mut setup = setup(name, stacks(&case["modules"]), number("beacons") as u32, stacks(&case["beacon_modules"]));
        setup.quality = case["quality"].as_str().unwrap().into();
        let got = rates(&db, &recipe, &setup, 0.0).pollution * number("fuel_emissions");
        close(got, number("per_minute"), 1e-3, &format!("pollution, {case}"));
    }
}

#[test]
fn inserters_match_engine_measurements() {
    let db = cache::built_in(true);
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/inserters_2_1_28.json")).unwrap();
    assert_eq!(cases.len(), 564);
    for case in &cases {
        let text = |key: &str| case[key].as_str().unwrap();
        let number = |key: &str| case[key].as_u64().unwrap() as u32;
        let (hand, from, to) = (number("hand"), text("from"), text("to"));
        let inserter = &db.inserters[text("inserter")];
        let belt = [from, to].into_iter().find_map(|name| db.belts.get(name)).map_or(15.0, |b| b.speed);
        let speed = inserter::speed(inserter, hand, belt, number("stack"));
        let (got, tolerance) = match (from, to) {
            ("chest", "chest") => (60.0 * hand as f64 / inserter.swing, 0.005),
            ("chest", _) => (speed.to_belt, 0.03),
            _ => (speed.from_belt, 0.13),
        };
        close(got / case["rate"].as_f64().unwrap(), 1.0, tolerance, &case.to_string());
    }
}

#[test]
fn power_matches_engine_measurements() {
    let db = cache::built_in(true);
    let measured: Value = serde_json::from_str(include_str!("fixtures/power_2_1_28.json")).unwrap();
    let run = |recipe: &str, quality: &str| {
        let machine = db.machines_for(recipe)[0].clone();
        let setup = Setup { machine: machine.clone(), quality: quality.into(), modules: vec![], beacons: vec![] };
        let rates = rates(&db, &db.recipes[recipe], &setup, 0.0);
        let fuel = match &db.machines[&machine].energy {
            Energy::Burner { effectivity, .. } => rates.power / effectivity / 1e6,
            _ => {
                let burnt = db.recipes[recipe].inputs.iter().map(|i| i.amount * db.items[&i.item].fuel_value).sum::<f64>();
                burnt * rates.crafts_per_sec / 1e6
            }
        };
        let made = db.recipes[recipe].outputs[0].amount * rates.crafts_per_sec;
        (db.recipes[recipe].outputs[0].item.clone(), made, fuel, rates.pollution)
    };
    let with_neighbours = |machine: &str, n: u64| if n > 0 { format!("power:{machine}:{n}") } else { format!("power:{machine}") };

    let cases = measured["machines"].as_array().unwrap();
    assert_eq!(cases.len(), 40);
    for case in cases {
        let (machine, quality) = (case["machine"].as_str().unwrap(), case["quality"].as_str().unwrap());
        let (item, made, fuel, _) = run(&with_neighbours(machine, case["neighbours"].as_u64().unwrap_or(0)), quality);
        assert_eq!(item, case["item"].as_str().unwrap());
        close(made / case["rate"].as_f64().unwrap(), 1.0, 1e-4, &format!("made, {case}"));
        if let Some(want) = case["fuel"].as_f64() {
            close(fuel / want, 1.0, 1e-4, &format!("fuel, {case}"));
        }
    }
    for (quality, want) in measured["heat_of_six_reactors"].as_object().unwrap() {
        let heat = |n| run(&with_neighbours("nuclear-reactor", n), quality).1;
        close((4.0 * heat(2) + 2.0 * heat(3)) / want.as_f64().unwrap(), 1.0, 1e-4, quality);
    }
    for (machine, want) in measured["pollution_of_five_qualities"].as_object().unwrap() {
        let all: f64 = db.qualities.keys().map(|q| run(&with_neighbours(machine, 0), q).3).sum();
        close(all / want.as_f64().unwrap(), 1.0, 1e-4, machine);
    }
    let boiler = &db.recipes["power:boiler"];
    let steam_from_water = boiler.outputs[0].amount / boiler.inputs[0].amount;
    close(measured["steam"].as_f64().unwrap() / measured["water"].as_f64().unwrap(), steam_from_water, 1e-3, "steam from water");
}
