use fac::cache;
use fac::calc::{BeaconSet, Setup, rates};
use fac::config::{Config, parse_modules};
use fac::data::Db;
use fac::graph::{Node, graph};
use fac::inserter;
use fac::save::SaveStats;
use fac::solve::solve;
use fac::workshop::{Amount, Goal, Line, Workshop};
use serde_json::Value;
use std::collections::BTreeMap;

#[test]
fn every_item_can_be_made_from_raw_materials() {
    for (space_age, items) in [(true, 291), (false, 193)] {
        let config = Config { space_age, ..Config::default() };
        let db = cache::built_in(space_age);
        assert_eq!(db.space_age, space_age);
        check_every_item(&db, &config, items);
    }
}

fn check_every_item(db: &Db, config: &Config, items: usize) {
    let (mut total, mut bad) = (0, vec![]);
    for item in db.items.keys() {
        let amount = if db.items[item].power { Amount::Megawatts(1.0) } else { Amount::PerSecond(1.0) };
        let Ok(mut w) = Workshop::single(db, config, item, amount) else { continue };
        w.expand(db, config, &[]);
        let plan = solve(db, config, &w);
        total += 1;
        if !plan.warnings.is_empty() {
            bad.push(format!("{item}: {}", plan.warnings.join("; ")));
        }
    }
    assert_eq!(total, items);
    assert!(bad.is_empty(), "{} of {total}:\n{}", bad.len(), bad.join("\n"));
}

#[test]
#[ignore = "needs a report: fac save --json > stats.json, then FAC_SAVE=stats.json"]
fn calculator_matches_save() {
    let db = cache::load(true);
    let stats: SaveStats =
        serde_json::from_str(&std::fs::read_to_string(std::env::var("FAC_SAVE").unwrap()).unwrap()).unwrap();
    let (mut machines, mut groups, mut unpowered, mut bad) = (0, 0, 0, vec![]);
    for g in stats.groups.iter().filter(|g| g.kind != "mining-drill" && g.kind != "lab") {
        let Some(recipe) = db.recipes.get(&g.recipe) else { continue };
        if g.statuses.contains_key("no_power") || g.statuses.contains_key("low_power") {
            unpowered += g.count;
            continue;
        }
        let beacons = g.beacons.split(';').filter_map(|b| {
            let (count, rest) = b.split_once('x')?;
            let (beacon, modules) = rest.trim_end_matches(']').split_once('[')?;
            let (beacon, quality) = beacon.split_once('@')?;
            Some(BeaconSet {
                beacon: beacon.into(),
                quality: quality.into(),
                count: count.parse().ok()?,
                modules: parse_modules(&db, modules, u32::MAX).ok()?,
            })
        });
        let setup = Setup {
            machine: g.machine.clone(),
            quality: g.quality.clone(),
            modules: parse_modules(&db, &g.modules, u32::MAX).unwrap(),
            beacons: beacons.collect(),
        };
        let r = rates(&db, recipe, &setup, 0.0);
        let speed = g.speed / g.count as f64;
        let productivity = g.productivity / g.count as f64;
        machines += g.count;
        groups += 1;
        if (r.crafts_per_sec * recipe.time - speed).abs() > 1e-3 * speed || (r.effect.productivity - productivity).abs() > 1e-3 {
            bad.push(format!(
                "{}x {} {} [{}] [{}]: engine {speed:.4} / {productivity:.4}, calculated {:.4} / {:.4}",
                g.count, g.machine, g.recipe, g.modules, g.beacons, r.crafts_per_sec * recipe.time, r.effect.productivity
            ));
        }
    }
    println!("machines {machines}, groups {groups}, differences {}, skipped without power {unpowered}", bad.len());
    assert!(bad.is_empty(), "{} of {groups}:\n{}", bad.len(), bad[..bad.len().min(12)].join("\n"));
}

#[test]
fn flows_match_factoriolab() {
    let db = cache::built_in(true);
    let lab: Value = serde_json::from_str(include_str!("fixtures/factoriolab_flow.json")).unwrap();
    let mut config = Config::default();
    config.set(&db, "bonus.mining", "10%").unwrap();
    let goals = lab["goals"].as_object().unwrap();
    let machines = lab["machines"].as_object().unwrap();
    let workshop = Workshop {
        name: "lab".into(),
        goals: goals.iter().map(|(i, n)| Goal { item: i.clone(), amount: Amount::PerSecond(n.as_f64().unwrap()) }).collect(),
        lines: machines
            .iter()
            .map(|(r, m)| Line { recipe: r.clone(), machine: m[0].as_str().map(String::from), ..Default::default() })
            .collect(),
        ..Default::default()
    };
    let plan = solve(&db, &config, &workshop);
    assert!(plan.warnings.is_empty() && plan.imports.is_empty() && plan.surplus.is_empty(), "{plan:?}");

    let graph = graph(&plan);
    let name = |i: usize| match &graph.nodes[i] {
        Node::Line(l) => plan.lines[*l].recipe.clone(),
        Node::Goal(item) => format!("goal:{item}"),
        other => panic!("unexpected node {other:?}"),
    };
    let ours: BTreeMap<_, _> = graph.links.iter().map(|l| ((name(l.from), name(l.to)), l.rate)).collect();
    let theirs = lab["links"].as_array().unwrap();
    assert_eq!(ours.len(), theirs.len());
    for link in theirs {
        let (from, to, want) = (link[0].as_str().unwrap(), link[1].as_str().unwrap(), link[2].as_f64().unwrap());
        let got = ours.get(&(from.into(), to.into())).unwrap_or_else(|| panic!("no arrow {from} -> {to}"));
        assert!((got - want).abs() < 1e-6 * want.max(1.0), "{from} -> {to}: {got}, FactorioLab has {want}");
    }
    for line in plan.lines.iter().filter(|l| l.recipe != "mine:coal" && l.recipe != "pump:water") {
        let want = machines[&line.recipe][1].as_f64().unwrap();
        let got = (line.machines * 10.0 - 1e-6).ceil() / 10.0;
        assert!((got - want).abs() < 1e-6, "{}: {} machines, FactorioLab has {want}", line.recipe, line.machines);
    }
}

fn by_place<'a>(names: impl Iterator<Item = (&'a String, u32)>) -> Vec<&'a str> {
    let mut all: Vec<(u32, &str)> = names.map(|(name, order)| (order, name.as_str())).collect();
    all.sort();
    all.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn crafting_menu() {
    let oil = ["basic-oil-processing", "advanced-oil-processing", "coal-liquefaction", "heavy-oil-cracking", "light-oil-cracking"];
    let power = [
        "power:boiler", "power:steam-engine", "power:nuclear-reactor", "power:nuclear-reactor:1", "power:nuclear-reactor:2",
        "power:nuclear-reactor:3", "power:heat-exchanger", "power:steam-turbine", "power:heating-tower",
    ];
    for space_age in [true, false] {
        let db = cache::built_in(space_age);
        let made = |item: &str| !db.recipes_for(item).is_empty();
        let mut groups: Vec<(u32, &str)> = db
            .items
            .iter()
            .filter(|(name, _)| made(name))
            .map(|(_, i)| (db.groups[&i.group].order, db.groups[&i.group].title.as_str()))
            .collect();
        groups.sort();
        groups.dedup();
        let titles: Vec<&str> = groups.into_iter().map(|(_, title)| title).collect();
        let want = ["Logistics", "Production", "Intermediate products", "Space", "Combat", "Fluids"];
        assert_eq!(titles, want.into_iter().filter(|t| space_age || *t != "Space").collect::<Vec<_>>());

        let recipes = |group: &str| by_place(db.recipes.iter().filter(|(_, r)| r.group == group).map(|(n, r)| (n, r.order)));
        let fluids: Vec<&str> = recipes("intermediate-products").into_iter().filter(|r| *r != "simple-coal-liquefaction").collect();
        assert_eq!(fluids[..5], oil);
        assert!(oil.iter().all(|r| db.recipes[*r].subgroup == "fluid-recipes"));
        let buildings = if space_age { 9 } else { 8 };
        assert_eq!(recipes("production")[..buildings], power[..buildings]);
        assert_eq!(db.machines.len(), if space_age { 28 } else { 19 });

        let items = |group: &str| by_place(db.items.iter().filter(|(n, i)| i.group == group && made(n)).map(|(n, i)| (n, i.order)));
        assert_eq!(items("production")[..3], ["electricity", "heat", "repair-pack"]);
        assert_eq!(items("fluids")[..3], ["water", "steam", "steam:500"]);
        let row = |subgroup: &str| items("logistics").into_iter().filter(|i| db.items[*i].subgroup == subgroup).count();
        assert_eq!([row("storage"), row("belt"), row("terrain")], if space_age { [4, 12, 13] } else { [4, 9, 7] });
    }
}

#[test]
fn recipes_of_power_and_steam() {
    let (full, base) = (cache::built_in(true), cache::built_in(false));
    let reactors = ["power:nuclear-reactor", "power:nuclear-reactor:1", "power:nuclear-reactor:2", "power:nuclear-reactor:3"];
    for db in [&full, &base] {
        assert_eq!(db.recipes_for("electricity"), ["power:steam-engine", "power:steam-turbine"]);
        assert_eq!(db.recipes_for("heat")[..4], reactors);
        assert_eq!(db.recipes_for("uranium-238"), ["uranium-processing", "nuclear-fuel-reprocessing"]);
        assert!(db.recipes_for("depleted-uranium-fuel-cell").is_empty());
        assert_eq!(db.recipes_for("petroleum-gas"), ["basic-oil-processing", "light-oil-cracking", "advanced-oil-processing", "coal-liquefaction"]);
    }
    assert_eq!(full.recipes_for("steam"), ["power:boiler", "acid-neutralisation"]);
    assert_eq!(base.recipes_for("steam"), ["power:boiler"]);
    assert_eq!(full.recipes_for("steam:500"), ["power:heat-exchanger", "acid-neutralisation:500"]);
    assert_eq!((full.recipes_for("heat").len(), base.recipes_for("heat").len()), (5, 4));
    assert_eq!(full.recipes_for("water"), ["pump:water", "ice-melting", "steam-condensation"]);
}

fn plant(space_age: bool, goal: (&str, Amount), lines: &[&str]) -> (Db, Workshop) {
    let lines = lines.iter().map(|r| Line::new(r)).collect();
    let goals = vec![Goal { item: goal.0.into(), amount: goal.1 }];
    (cache::built_in(space_age), Workshop { goals, lines, ..Default::default() })
}

fn near(got: f64, want: f64, what: &str) {
    assert!((got - want).abs() <= 6e-3 * want.abs().max(1e-3), "{what}: {got}, not {want}");
}

#[test]
fn power_plants() {
    let config = Config::default();
    let check = |space_age, goal, lines: &[&str], machines: &[f64], fuel: f64, pollution: f64, imports: &[(&str, f64)]| {
        let (db, w) = plant(space_age, goal, lines);
        let plan = solve(&db, &config, &w);
        assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
        for (line, want) in plan.lines.iter().zip(machines) {
            near(line.machines, *want, &line.recipe);
        }
        near(plan.fuel.iter().map(|f| f.rate).sum(), fuel, "fuel");
        near(plan.pollution, pollution, "pollution");
        assert_eq!(plan.imports.len(), imports.len(), "{:?}", plan.imports);
        for (item, rate) in imports {
            near(plan.imports.iter().find(|f| f.item == *item).unwrap().rate, *rate, item);
        }
        plan
    };
    let (engines, turbines) = (["power:steam-engine", "power:boiler", "pump:water"], ["power:steam-turbine", "power:heat-exchanger", "pump:water"]);
    let with = |more: &[&'static str]| -> Vec<&'static str> { turbines.iter().chain(more).copied().collect() };
    let megawatts = |n| ("electricity", Amount::Megawatts(n));
    for space_age in [true, false] {
        let plan = check(space_age, megawatts(40.0), &engines, &[44.44, 22.22, 0.111], 10.0, 666.7, &[]);
        assert_eq!((plan.electricity, plan.lines[0].machines_ceil(), plan.lines[1].machines_ceil()), (0.0, 45, 23));
        near(plan.electricity_made, 40e6, "electricity made");
        check(space_age, megawatts(10.0), &engines, &[11.11, 5.56], 2.5, 166.7, &[]);
        check(space_age, ("electricity", Amount::Machines(40.0)), &engines[..1], &[40.0], 0.0, 0.0, &[("steam", 1200.0)]);
        check(space_age, ("electricity", Amount::Machines(40.0)), &engines[..2], &[40.0, 20.0], 9.0, 600.0, &[("water", 120.0)]);
        check(space_age, megawatts(10.0), &turbines[..1], &[1.718], 0.0, 0.0, &[("steam:500", 103.1)]);
        check(space_age, megawatts(40.0), &turbines[..2], &[6.873, 4.0], 0.0, 0.0, &[("water", 41.24), ("heat", 40.0)]);
        let plan = check(space_age, megawatts(40.0), &with(&["power:nuclear-reactor"]), &[6.873, 4.0, 0.0344, 1.0], 0.0, 0.0, &[("uranium-fuel-cell", 0.005)]);
        assert_eq!(plan.surplus.len(), 1);
        assert_eq!(plan.surplus[0].item, "depleted-uranium-fuel-cell");
        near(plan.surplus[0].rate, 0.005, "burnt cells");
        check(space_age, megawatts(480.0), &with(&["power:nuclear-reactor:2"]), &[82.47, 48.0, 0.412, 4.0], 0.0, 0.0, &[("uranium-fuel-cell", 0.02)]);
        check(space_age, megawatts(10.0), &["power:steam-turbine", "power:boiler"], &[1.718, 0.0], 0.0, 0.0, &[("steam:500", 103.1)]);

        let drills = [engines.as_slice(), &["mine:coal"]].concat();
        let plan = check(space_age, megawatts(40.0), &drills, &[44.44, 22.22, 0.111, 20.0], 10.0, 866.7, &[]);
        near(plan.electricity, 1.8e6, "electricity used");
        near(plan.electricity_made, 40e6, "electricity made");
    }
    check(true, megawatts(40.0), &with(&["power:heating-tower"]), &[6.873, 4.0, 0.0344, 1.0], 4.0, 100.0, &[]);
    check(true, megawatts(10.0), &["power:steam-turbine", "acid-neutralisation:500"], &[1.718], 0.0, 0.206, &[("sulfuric-acid", 10.31), ("calcite", 0.1031)]);

    let (db, mut w) = plant(true, megawatts(40.0), &engines);
    w.fuel = Some("solid-fuel".into());
    w.lines[0].quality = Some("legendary".into());
    let plan = solve(&db, &config, &w);
    near(plan.fuel[0].rate, 3.333, "solid fuel");
    near(plan.lines[0].machines, 17.78, "legendary engines");
    near(plan.lines[0].inputs[0].rate, 1333.3, "steam");
    w.lines[1].quality = Some("legendary".into());
    let plan = solve(&db, &config, &w);
    near(plan.lines[1].machines, 8.889, "legendary boilers");
    near(plan.pollution, 666.7, "pollution");
}

#[test]
fn reactors_are_not_built_for_used_cells() {
    for space_age in [true, false] {
        let (db, mut w) = plant(space_age, ("uranium-238", Amount::PerSecond(1.0)), &["nuclear-fuel-reprocessing"]);
        let config = Config { space_age, ..Config::default() };
        w.expand(&db, &config, &[]);
        let plan = solve(&db, &config, &w);
        assert_eq!((plan.lines.len(), plan.imports.len()), (1, 1));
        near(plan.lines[0].machines, 20.0, "centrifuges");
        near(plan.imports[0].rate, 1.667, &plan.imports[0].item);
    }
}

#[test]
fn cracking_next_to_oil_processing() {
    for space_age in [true, false] {
        let gas = ("petroleum-gas", Amount::PerSecond(100.0));
        let (db, mut w) = plant(space_age, gas, &["advanced-oil-processing"]);
        let config = Config { space_age, ..Config::default() };
        near(solve(&db, &config, &w).lines[0].machines, 9.09, "refineries alone");
        w.lines.push(Line::new("light-oil-cracking"));
        let plan = solve(&db, &config, &w);
        near(plan.lines[0].machines, 5.88, "refineries");
        near(plan.lines[1].machines, 3.53, "cracking");
        assert!(plan.surplus.iter().all(|f| f.item == "heavy-oil"), "{:?}", plan.surplus);

        let (_, mut liquefaction) = plant(space_age, gas, &["coal-liquefaction"]);
        liquefaction.expand(&db, &config, &[]);
        assert!(liquefaction.lines.iter().any(|l| l.recipe == "power:boiler"));
    }
}

#[test]
fn inserters_at_each_machine() {
    let (db, config) = (cache::built_in(true), Config::default());
    let count_with = |own: Option<&str>, recipe: &str, machine: &str, rate: f64| {
        let item = db.recipes[recipe].outputs[0].item.clone();
        let workshop = Workshop {
            goals: vec![Goal { item, amount: Amount::PerSecond(rate) }],
            lines: vec![Line { recipe: recipe.into(), machine: Some(machine.into()), ..Default::default() }],
            inserter: own.map(String::from),
            ..Default::default()
        };
        let chosen = inserter::chosen(&db, &config, &workshop).unwrap();
        let count = inserter::count(&db, &config, chosen, &solve(&db, &config, &workshop).lines[0]).unwrap();
        (count.input, count.output, count.total)
    };
    let count = |recipe: &str, machine: &str, rate: f64| count_with(None, recipe, machine, rate);
    assert_eq!(count("iron-plate", "steel-furnace", 30.0), (1, 1, 96));
    assert_eq!(count("copper-cable", "assembling-machine-2", 6.0), (2, 4, 12));
    assert_eq!(count("mine:iron-ore", "electric-mining-drill", 30.0), (0, 0, 0));
    let (input, output, _) = count("mine:iron-ore", "burner-mining-drill", 1.0);
    assert_eq!((input, output), (1, 0));
    assert_eq!(count_with(Some("fast-inserter"), "copper-cable", "assembling-machine-2", 6.0), (1, 2, 6));
    assert_eq!(count("sulfuric-acid", "chemical-plant", 50.0), (7, 0, 7));
    assert_eq!(count("power:boiler", "boiler", 60.0), (1, 0, 1));
    assert_eq!(count("power:nuclear-reactor", "nuclear-reactor", 40.0), (1, 1, 2));
    assert_eq!(count("power:steam-turbine", "steam-turbine", 5.82), (0, 0, 0));
    assert_eq!(count("power:heat-exchanger", "heat-exchanger", 100.0), (0, 0, 0));
}

#[test]
fn inserter_of_a_workshop() {
    let (full, base) = (cache::built_in(true), cache::built_in(false));
    let workshop = |own: Option<&str>| Workshop { inserter: own.map(String::from), ..Default::default() };
    let config = |name: &str| Config { inserter: name.into(), ..Default::default() };
    for (db, own, setting, want) in [
        (&full, None, "fast-inserter", "fast-inserter"),
        (&full, Some("bulk-inserter"), "fast-inserter", "bulk-inserter"),
        (&full, Some("stack-inserter"), "fast-inserter", "stack-inserter"),
        (&base, Some("stack-inserter"), "fast-inserter", "fast-inserter"),
        (&base, Some("stack-inserter"), "stack-inserter", "inserter"),
        (&full, None, "nope", "inserter"),
    ] {
        assert_eq!(inserter::chosen(db, &config(setting), &workshop(own)), Some(want), "{own:?} {setting}");
    }
}
