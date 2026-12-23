use fac::cache;
use fac::calc::{BeaconSet, Setup, rates};
use fac::config::{Config, home, parse_modules};
use fac::data::Db;
use fac::graph::{Node, graph};
use fac::save::SaveStats;
use fac::solve::solve;
use fac::workshop::{Amount, Goal, Line, Workshop};
use serde_json::Value;
use std::collections::BTreeMap;

#[test]
#[ignore = "reads data.json from FAC_HOME, made by fac sync"]
fn every_item_can_be_made_from_raw_materials() {
    for (space_age, least) in [(true, 250), (false, 150)] {
        let config = Config { space_age, ..Config::default() };
        check_every_item(&cache::load(&config).unwrap(), &config, least);
    }
}

fn check_every_item(db: &Db, config: &Config, least: usize) {
    let (mut total, mut bad) = (0, vec![]);
    for item in db.items.keys() {
        let Ok(mut w) = Workshop::single(db, config, item, Amount::PerSecond(1.0)) else { continue };
        w.expand(db, config, &[]);
        let plan = solve(db, config, &w);
        total += 1;
        if !plan.warnings.is_empty() {
            bad.push(format!("{item}: {}", plan.warnings.join("; ")));
        }
    }
    println!("space age {}: {total} items", config.space_age);
    assert!(total > least, "only {total} calculated");
    assert!(bad.is_empty(), "{} of {total}:\n{}", bad.len(), bad.join("\n"));
}

#[test]
#[ignore = "needs a report: fac save --json > stats.json, then FAC_SAVE=stats.json"]
fn calculator_matches_save() {
    let db: Db = serde_json::from_str(&std::fs::read_to_string(home().join("data.json")).unwrap()).unwrap();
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
#[ignore = "reads data.json from FAC_HOME, made by fac sync"]
fn flows_match_factoriolab() {
    let db: Db = serde_json::from_str(&std::fs::read_to_string(home().join("data.json")).unwrap()).unwrap();
    let lab: Value = serde_json::from_str(include_str!("fixtures/factoriolab_flow.json")).unwrap();
    let mut config = Config::default();
    config.set(&db, "bonus.mining", "10%").unwrap();
    let goals = lab["goals"].as_object().unwrap();
    let machines = lab["machines"].as_object().unwrap();
    let workshop = Workshop {
        name: "lab".into(),
        fuel: None,
        goals: goals.iter().map(|(i, n)| Goal { item: i.clone(), amount: Amount::PerSecond(n.as_f64().unwrap()) }).collect(),
        lines: machines
            .iter()
            .map(|(r, m)| Line { recipe: r.clone(), machine: m[0].as_str().map(String::from), ..Default::default() })
            .collect(),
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
