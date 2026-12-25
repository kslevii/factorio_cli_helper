mod common;
use common::{close, db, line, plain, setup, stack};
use fac::config::Config;
use fac::solve::{Flow, Plan, solve};
use fac::workshop::{Amount, Goal, Line, Workshop};

fn shop(goals: &[(&str, Amount)], lines: Vec<Line>) -> Workshop {
    let goals = goals.iter().map(|&(item, amount)| Goal { item: item.into(), amount }).collect();
    Workshop { name: "test".into(), goals, lines, ..Default::default() }
}

fn run(goals: &[(&str, Amount)], lines: Vec<Line>) -> Plan {
    solve(&db(), &Config::default(), &shop(goals, lines))
}

fn rate(flows: &[Flow], item: &str) -> f64 {
    flows.iter().find(|f| f.item == item).map_or(0.0, |f| f.rate)
}

fn plates(line: Line) -> Plan {
    run(&[("iron-plate", Amount::PerSecond(15.0))], vec![line])
}

#[test]
fn fifteen_plates_per_second() {
    let p3 = || vec![stack("productivity-module-3", 2)];
    let s3 = || vec![stack("speed-module-3", 2)];
    for (what, line, exact, build, ore) in [
        ("stone", plain("iron-plate", "stone-furnace"), 48.0, 48, 15.0),
        ("steel", plain("iron-plate", "steel-furnace"), 24.0, 24, 15.0),
        ("electric", plain("iron-plate", "electric-furnace"), 24.0, 24, 15.0),
        ("electric 2xP3", line("iron-plate", setup("electric-furnace", p3(), 0, vec![])), 28.5714, 29, 12.5),
        ("the same with 8 beacons 2xS3", line("iron-plate", setup("electric-furnace", p3(), 8, s3())), 4.0470, 5, 12.5),
    ] {
        let plan = plates(line);
        println!("{what}: {:.4} -> {}", plan.lines[0].machines, plan.lines[0].machines_ceil());
        close(plan.lines[0].machines, exact, 1e-4, what);
        assert_eq!(plan.lines[0].machines_ceil(), build, "{what}");
        close(rate(&plan.imports, "iron-ore"), ore, 1e-6, what);
        assert!(plan.surplus.is_empty() && plan.warnings.is_empty(), "{:?}", plan);
    }
    let plan = plates(plain("casting-iron", "foundry"));
    close(plan.lines[0].machines, 4.0, 1e-9, "foundry");
    close(rate(&plan.imports, "molten-iron"), 100.0, 1e-6, "molten iron");
}

#[test]
fn energy_and_fuel() {
    let plan = plates(plain("iron-plate", "stone-furnace"));
    close(rate(&plan.fuel, "coal"), 48.0 * 90e3 / 4e6, 1e-9, "coal");
    assert_eq!(plan.electricity, 0.0);

    let plan = plates(line("iron-plate", setup("electric-furnace", vec![stack("productivity-module-3", 2)], 0, vec![])));
    close(plan.electricity, 28.571428 * 180e3 * 2.6 + 29.0 * 6e3, 1.0, "electricity");
    assert!(plan.fuel.is_empty());

    let config = Config { fuel: "nutrients".into(), ..Default::default() };
    let mut db = db();
    let egg = db.items["coal"].clone();
    db.items.insert("biter-egg".into(), egg);
    let plan = solve(&db, &config, &shop(&[("iron-plate", Amount::PerSecond(15.0))], vec![plain("iron-plate", "stone-furnace")]));
    assert!(rate(&plan.fuel, "coal") > 0.0, "{:?}", plan.fuel);
}

#[test]
fn pollution_follows_working_machines() {
    let mut db = db();
    db.machines.get_mut("steel-furnace").unwrap().pollution = 4.0;
    db.machines.get_mut("electric-furnace").unwrap().pollution = 1.0;
    db.items.get_mut("coal").unwrap().fuel_emissions = 2.0;
    let run = |line| solve(&db, &Config::default(), &shop(&[("iron-plate", Amount::PerSecond(15.0))], vec![line]));
    close(run(plain("iron-plate", "steel-furnace")).pollution, 24.0 * 4.0 * 2.0, 1e-6, "steel furnaces");
    let p3 = line("iron-plate", setup("electric-furnace", vec![stack("productivity-module-3", 2)], 0, vec![]));
    let plan = run(p3);
    close(plan.pollution, 28.571428 * 2.6 * 1.2, 1e-4, "electric furnaces with modules");
    close(plan.lines[0].pollution, plan.pollution, 1e-9, "by line");
    close(plan.lines[0].electricity, plan.electricity, 1e-9, "electricity by line");
}

#[test]
fn circuit_chain() {
    let lines = vec![
        plain("electronic-circuit", "assembling-machine-2"),
        plain("copper-cable", "assembling-machine-2"),
        plain("iron-plate", "steel-furnace"),
    ];
    let plan = run(&[("electronic-circuit", Amount::PerSecond(3.0))], lines);
    close(plan.lines[0].machines, 2.0, 1e-9, "circuits");
    close(plan.lines[1].machines, 3.0, 1e-9, "cable");
    close(plan.lines[2].machines, 4.8, 1e-9, "plates");
    close(rate(&plan.imports, "copper-plate"), 4.5, 1e-9, "copper");
    close(rate(&plan.imports, "iron-ore"), 3.0, 1e-9, "ore");
    assert_eq!(plan.imports.len(), 2);
    assert_eq!(plan.lines[0].inputs[0].item, "iron-plate");
}

#[test]
fn oil_with_cracking() {
    let lines = || {
        vec![
            plain("light-oil-cracking", "chemical-plant"),
            plain("advanced-oil-processing", "oil-refinery"),
            plain("heavy-oil-cracking", "chemical-plant"),
        ]
    };
    let plan = run(&[("petroleum-gas", Amount::PerSecond(97.5))], lines());
    let [light, oil, heavy] = &plan.lines[..] else { panic!() };
    close(oil.machines, 5.0, 1e-6, "refineries");
    close(heavy.machines, 0.625 * 2.0, 1e-6, "heavy cracking");
    close(light.machines, 2.125 * 2.0, 1e-6, "light cracking");
    close(rate(&plan.imports, "crude-oil"), 100.0, 1e-6, "crude oil");
    close(rate(&plan.imports, "water"), 50.0 + 0.625 * 30.0 + 2.125 * 30.0, 1e-6, "water");
    assert!(plan.surplus.is_empty() && plan.warnings.is_empty(), "{plan:?}");

    let plan = run(&[("petroleum-gas", Amount::PerSecond(55.0))], lines()[1..2].to_vec());
    close(rate(&plan.surplus, "light-oil"), 45.0, 1e-6, "light");
    close(rate(&plan.surplus, "heavy-oil"), 25.0, 1e-6, "heavy");

    let plan = run(&[("petroleum-gas", Amount::PerSecond(55.0)), ("heavy-oil", Amount::PerSecond(25.0))], lines());
    close(rate(&plan.imports, "crude-oil"), 100.0, 1e-6, "crude oil for two goals");
    close(rate(&plan.surplus, "light-oil"), 45.0, 1e-6, "light with two goals");
}

#[test]
fn kovarex_loop() {
    let plan = run(&[("uranium-235", Amount::PerSecond(0.1))], vec![plain("kovarex-enrichment-process", "centrifuge")]);
    close(plan.lines[0].machines, 6.0, 1e-9, "centrifuges");
    close(rate(&plan.imports, "uranium-238"), 0.3, 1e-9, "uranium-238");
    assert_eq!(plan.imports.len(), 1);
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);

    let boosted = line("kovarex-enrichment-process", setup("centrifuge", vec![stack("productivity-module-3", 2)], 0, vec![]));
    let plan = run(&[("uranium-235", Amount::PerSecond(0.1))], vec![boosted]);
    close(plan.lines[0].machines, 6.0 / 1.2 / 0.7, 1e-9, "centrifuges with modules");
}

#[test]
fn loop_that_cannot_feed_itself() {
    let mut db = db();
    for (name, from, to) in [("a-to-b", "a", "b"), ("b-to-a", "b", "a")] {
        let mut recipe = db.recipes["iron-gear-wheel"].clone();
        recipe.inputs[0] = fac::data::Ingredient { item: from.into(), amount: 2.0 };
        recipe.outputs[0].item = to.into();
        db.recipes.insert(name.into(), recipe);
    }
    let lines = vec![plain("a-to-b", "assembling-machine-3"), plain("b-to-a", "assembling-machine-3")];
    let plan = solve(&db, &Config::default(), &shop(&[("a", Amount::PerSecond(1.0))], lines.clone()));
    println!("{:?} {:?}", plan.imports, plan.warnings);
    close(plan.imports.iter().map(|f| f.rate).sum(), 1.0, 1e-6, "imports");
    assert_eq!(plan.warnings.len(), 1);
    assert!(plan.warnings[0].contains("cannot sustain itself"));

    let mut product = db.recipes["iron-gear-wheel"].clone();
    product.inputs[0] = fac::data::Ingredient { item: "b".into(), amount: 4.0 };
    product.outputs[0].item = "product".into();
    db.recipes.insert("product".into(), product);
    let lines = [vec![plain("product", "assembling-machine-3")], lines].concat();
    let plan = solve(&db, &Config::default(), &shop(&[("product", Amount::PerSecond(1.0))], lines));
    assert!(plan.lines[0].machines > 0.0);
    assert_eq!(plan.warnings, ["b: the workshop cannot sustain itself, 4/s short"]);
}

#[test]
fn goals_in_belts_and_machines() {
    let furnace = || vec![plain("iron-plate", "stone-furnace")];
    let plan = run(&[("iron-plate", Amount::Belts(2.0))], furnace());
    close(plan.lines[0].machines, 96.0, 1e-9, "2 belts");
    let plan = run(&[("iron-plate", Amount::PerMinute(900.0))], furnace());
    close(rate(&plan.outputs, "iron-plate"), 15.0, 1e-9, "900 per minute");
    let plan = run(&[("iron-plate", Amount::Machines(10.0))], furnace());
    close(plan.lines[0].machines, 10.0, 1e-9, "10 machines");
    close(rate(&plan.outputs, "iron-plate"), 3.125, 1e-9, "output of 10 machines");
    let plan = run(&[("uranium-235", Amount::Machines(6.0))], vec![plain("kovarex-enrichment-process", "centrifuge")]);
    close(rate(&plan.outputs, "uranium-235"), 0.1, 1e-9, "net output of the loop");

    let plan = run(&[("iron-plate", Amount::PerSecond(5.0)), ("iron-plate", Amount::PerSecond(10.0))], furnace());
    close(plan.lines[0].machines, 48.0, 1e-9, "sum of goals");
    assert_eq!(plan.outputs.len(), 1);
}

#[test]
fn mining_with_research() {
    let mut config = Config::default();
    config.research.mining = 0.2;
    let lines = vec![plain("iron-plate", "stone-furnace"), plain("mine:iron-ore", "electric-mining-drill")];
    let plan = solve(&db(), &config, &shop(&[("iron-plate", Amount::PerSecond(15.0))], lines));
    close(plan.lines[1].machines, 25.0, 1e-9, "drills");
    assert!(plan.imports.is_empty(), "{:?}", plan.imports);
}

#[test]
fn cheaper_recipe_wins() {
    let lines = vec![plain("iron-plate", "stone-furnace"), plain("casting-iron", "foundry")];
    let plan = run(&[("iron-plate", Amount::PerSecond(15.0))], lines);
    close(plan.lines[0].machines, 0.0, 1e-9, "smelting");
    close(plan.lines[1].machines, 4.0, 1e-9, "casting");
}

#[test]
fn odd_input_does_not_panic() {
    assert!(run(&[], vec![]).lines.is_empty());
    let plan = run(&[("iron-plate", Amount::PerSecond(15.0)), ("copper-plate", Amount::Machines(3.0))], vec![]);
    close(rate(&plan.imports, "iron-plate"), 15.0, 1e-9, "without a recipe everything is imported");
    assert_eq!(plan.warnings.len(), 2);

    let plan = run(&[("iron-plate", Amount::PerSecond(f64::NAN))], vec![plain("iron-plate", "stone-furnace")]);
    assert_eq!(plan.lines[0].machines, 0.0);

    let mut db = db();
    db.recipes.get_mut("copper-cable").unwrap().categories = vec!["nobody".into()];
    let lines = vec![plain("no-such-recipe", "stone-furnace"), Line::new("copper-cable"), plain("iron-plate", "stone-furnace")];
    let plan = solve(&db, &Config::default(), &shop(&[("iron-plate", Amount::PerSecond(1.0))], lines));
    assert_eq!(plan.lines.len(), 3);
    assert_eq!(plan.warnings.len(), 2, "{:?}", plan.warnings);
    close(plan.lines[2].machines, 3.2, 1e-9, "the valid line");

    db.recipes.get_mut("iron-plate").unwrap().time = 0.0;
    db.items.clear();
    let plan = solve(&db, &Config::default(), &shop(&[("iron-plate", Amount::PerSecond(1.0))], vec![plain("iron-plate", "stone-furnace")]));
    assert_eq!(plan.lines[0].machines, 0.0);
    assert!(plan.electricity.is_finite());
}

#[test]
fn returned_coolant_is_topped_up() {
    use fac::data::{Ingredient, Item, Product, Recipe};
    let mut db = db();
    for name in ["cold", "hot", "raw", "chip"] {
        db.items.insert(name.into(), Item { title: name.into(), ..Default::default() });
    }
    let category = db.machines["assembling-machine-2"].categories[0].clone();
    let mut add = |name: &str, inputs: &[(&str, f64)], outputs: &[(&str, f64)]| {
        let recipe = Recipe {
            title: name.into(),
            categories: vec![category.clone()],
            time: 1.0,
            inputs: inputs.iter().map(|&(i, amount)| Ingredient { item: i.into(), amount }).collect(),
            outputs: outputs.iter().map(|&(i, amount)| Product { item: i.into(), amount, bonus_amount: 0.0 }).collect(),
            allow_speed: true,
            max_productivity: 3.0,
            ..Default::default()
        };
        db.recipes.insert(name.into(), recipe);
    };
    add("chip", &[("cold", 10.0)], &[("chip", 1.0), ("hot", 5.0)]);
    add("cold", &[("hot", 1.0)], &[("cold", 1.0)]);
    add("hot", &[("raw", 1.0)], &[("hot", 1.0)]);

    let config = Config::default();
    let mut w = Workshop::single(&db, &config, "chip", Amount::PerSecond(1.0)).unwrap();
    w.expand(&db, &config, &[]);
    let plan = solve(&db, &config, &w);
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    assert_eq!(plan.imports.len(), 1);
    assert_eq!(plan.imports[0].item, "raw");
    assert!((plan.imports[0].rate - 5.0).abs() < 1e-6, "{}", plan.imports[0].rate);
}

#[test]
fn settings_without_space_age() {
    let mut db = db();
    let mut config = Config::default();
    config.set(&db, "belt_stack", "4").unwrap();
    config.set(&db, "bonus.iron-plate", "50%").unwrap();
    config.recipes.insert("iron-plate".into(), "casting-on-another-planet".into());
    config.prefer.push("cryogenic-plant".into());
    config.drill = "big-mining-drill".into();
    db.space_age = true;
    close(config.belt_rate(&db), 60.0, 1e-9, "stacks of 4");
    close(config.research_productivity("iron-plate", &db.recipes["iron-plate"]), 0.5, 1e-9, "bonus");
    assert_eq!(config.problems(&db).iter().filter(|p| p.contains("cryogenic") || p.contains("another-planet")).count(), 2);

    config.set(&db, "space_age", "off").unwrap();
    assert!(!config.space_age && config.set(&db, "space_age", "maybe").is_err());
    db.space_age = false;
    close(config.belt_rate(&db), 15.0, 1e-9, "no stacks");
    close(config.research_productivity("iron-plate", &db.recipes["iron-plate"]), 0.0, 1e-9, "no bonus");
    assert!(!config.problems(&db).iter().any(|p| p.contains("cryogenic") || p.contains("another-planet")));
    assert_eq!(config.machine_for(&db, "mine:iron-ore").as_deref(), Some("electric-mining-drill"));

    let lines = vec![Line::new("casting-on-another-planet"), plain("iron-plate", "stone-furnace")];
    let plan = solve(&db, &config, &shop(&[("iron-plate", Amount::PerSecond(1.0))], lines));
    assert_eq!(plan.warnings, ["casting-on-another-planet: no such recipe without Space Age"]);
    close(plan.lines[1].machines, 3.2, 1e-9, "other lines still work");
    config.set(&db, "space_age", "").unwrap();
    assert!(config.space_age);
}
