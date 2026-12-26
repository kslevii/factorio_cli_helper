mod common;
use common::{close, db, plain};
use fac::config::Config;
use fac::data::{Db, Product};
use fac::graph::{Graph, Node, Total, graph, total};
use fac::solve::{Plan, solve};
use fac::workshop::{Amount, Goal, Line, Workshop};

fn run(db: &Db, goals: &[(&str, f64)], lines: Vec<Line>) -> (Plan, Graph) {
    let goals = goals.iter().map(|&(item, n)| Goal { item: item.into(), amount: Amount::PerSecond(n) }).collect();
    let plan = solve(db, &Config::default(), &Workshop { name: "test".into(), goals, lines, ..Default::default() });
    let graph = graph(&plan);
    (plan, graph)
}

fn name(plan: &Plan, node: &Node) -> String {
    match node {
        Node::Line(i) => plan.lines[*i].recipe.clone(),
        Node::Import(item) => format!("import:{item}"),
        Node::Goal(item) => format!("goal:{item}"),
        Node::Surplus(item) => format!("surplus:{item}"),
    }
}

fn links(plan: &Plan, graph: &Graph) -> Vec<(String, f64, f64)> {
    let node = |i: usize| name(plan, &graph.nodes[i]);
    graph.links.iter().map(|l| (format!("{} -> {} {}", node(l.from), node(l.to), l.item), l.rate, l.share)).collect()
}

fn check(got: &[(String, f64, f64)], want: &[(&str, f64, f64)]) {
    for (link, rate, share) in want {
        let found = got.iter().find(|l| l.0 == *link).unwrap_or_else(|| panic!("no arrow {link}: {got:#?}"));
        close(found.1, *rate, 1e-6, link);
        close(found.2, *share, 1e-6, &format!("share of {link}"));
    }
    assert_eq!(got.len(), want.len(), "{got:#?}");
}

#[test]
fn plates_are_split_between_gears_and_circuits() {
    let lines = vec![
        plain("electronic-circuit", "assembling-machine-2"),
        plain("iron-gear-wheel", "assembling-machine-2"),
        plain("copper-cable", "assembling-machine-2"),
        plain("iron-plate", "electric-furnace"),
    ];
    let (plan, graph) = run(&db(), &[("electronic-circuit", 4.0), ("iron-gear-wheel", 3.0)], lines);
    check(
        &links(&plan, &graph),
        &[
            ("iron-plate -> electronic-circuit iron-plate", 4.0, 0.4),
            ("iron-plate -> iron-gear-wheel iron-plate", 6.0, 0.6),
            ("copper-cable -> electronic-circuit copper-cable", 12.0, 1.0),
            ("import:copper-plate -> copper-cable copper-plate", 6.0, 1.0),
            ("import:iron-ore -> iron-plate iron-ore", 10.0, 1.0),
            ("electronic-circuit -> goal:electronic-circuit electronic-circuit", 4.0, 1.0),
            ("iron-gear-wheel -> goal:iron-gear-wheel iron-gear-wheel", 3.0, 1.0),
        ],
    );
}

#[test]
fn byproducts_and_shared_sources() {
    let lines = vec![plain("advanced-oil-processing", "oil-refinery"), plain("heavy-oil-cracking", "chemical-plant")];
    let (plan, graph) = run(&db(), &[("light-oil", 75.0)], lines);
    let got = links(&plan, &graph);
    let light: f64 = got.iter().filter(|l| l.0.ends_with("-> goal:light-oil light-oil")).map(|l| l.1).sum();
    close(light, 75.0, 1e-6, "light oil");
    assert_eq!(got.iter().filter(|l| l.0.ends_with("-> goal:light-oil light-oil")).count(), 2);
    assert!(got.iter().any(|l| l.0 == "advanced-oil-processing -> surplus:petroleum-gas petroleum-gas"), "{got:#?}");
}

#[test]
fn catalyst_does_not_point_at_itself() {
    let (plan, graph) = run(&db(), &[("uranium-235", 1.0)], vec![plain("kovarex-enrichment-process", "centrifuge")]);
    check(
        &links(&plan, &graph),
        &[
            ("kovarex-enrichment-process -> goal:uranium-235 uranium-235", 1.0, 1.0),
            ("import:uranium-238 -> kovarex-enrichment-process uranium-238", 3.0, 1.0),
        ],
    );
}

#[test]
fn fuel_comes_from_own_mine_or_from_outside() {
    let coal = 24.0 * 90e3 / 4e6;
    let furnace = || plain("iron-plate", "steel-furnace");
    let (plan, graph) = run(&db(), &[("iron-plate", 15.0)], vec![furnace()]);
    assert!(plan.imports.iter().all(|f| f.item != "coal"), "fuel is shown apart from the imports");
    check(
        &links(&plan, &graph),
        &[
            ("import:coal -> iron-plate coal", coal, 1.0),
            ("import:iron-ore -> iron-plate iron-ore", 15.0, 1.0),
            ("iron-plate -> goal:iron-plate iron-plate", 15.0, 1.0),
        ],
    );

    let mut db = db();
    let mut mine = db.recipes["mine:iron-ore"].clone();
    mine.outputs = vec![Product { item: "coal".into(), amount: 1.0, bonus_amount: 1.0 }];
    db.recipes.insert("mine:coal".into(), mine);
    let lines = vec![furnace(), plain("mine:coal", "electric-mining-drill")];
    let (plan, graph) = run(&db, &[("iron-plate", 15.0), ("coal", 1.0)], lines);
    close(plan.lines[1].machines, (1.0 + coal) / 0.5, 1e-6, "drills also dig for the furnaces");
    assert!(plan.lines[0].inputs.iter().all(|f| f.item == "iron-ore"), "{:?}", plan.lines[0].inputs);
    close(plan.fuel[0].rate, coal, 1e-9, "fuel in the summary");
    check(
        &links(&plan, &graph),
        &[
            ("mine:coal -> iron-plate coal", coal, coal / (1.0 + coal)),
            ("mine:coal -> goal:coal coal", 1.0, 1.0 / (1.0 + coal)),
            ("import:iron-ore -> iron-plate iron-ore", 15.0, 1.0),
            ("iron-plate -> goal:iron-plate iron-plate", 15.0, 1.0),
        ],
    );
}

fn shop(db: &Db, goals: &[(&str, f64)], lines: Vec<Line>) -> Plan {
    run(db, goals, lines).0
}

fn total_links(total: &Total) -> Vec<(String, f64, f64)> {
    let node = |i: usize| match &total.graph.nodes[i] {
        Node::Line(g) => total.groups[*g].recipe.clone(),
        Node::Import(item) => format!("import:{item}"),
        Node::Goal(item) => format!("goal:{item}"),
        Node::Surplus(item) => format!("surplus:{item}"),
    };
    let links = total.graph.links.iter();
    links.map(|l| (format!("{} -> {} {}", node(l.from), node(l.to), l.item), l.rate, l.share)).collect()
}

#[test]
fn shops_feed_each_other() {
    let db = db();
    let smelter = shop(&db, &[("iron-plate", 30.0)], vec![plain("iron-plate", "electric-furnace")]);
    let gears = shop(&db, &[("iron-gear-wheel", 4.0)], vec![plain("iron-gear-wheel", "assembling-machine-2")]);
    let circuits = shop(&db, &[("electronic-circuit", 2.0)], vec![plain("electronic-circuit", "assembling-machine-2")]);
    let total = total([("Smelting", &smelter), ("Gears", &gears), ("Circuits", &circuits)]);
    check(
        &total_links(&total),
        &[
            ("iron-plate -> iron-gear-wheel iron-plate", 8.0, 8.0 / 30.0),
            ("iron-plate -> electronic-circuit iron-plate", 2.0, 2.0 / 30.0),
            ("iron-plate -> goal:iron-plate iron-plate", 20.0, 20.0 / 30.0),
            ("import:iron-ore -> iron-plate iron-ore", 30.0, 1.0),
            ("import:copper-cable -> electronic-circuit copper-cable", 6.0, 1.0),
            ("iron-gear-wheel -> goal:iron-gear-wheel iron-gear-wheel", 4.0, 1.0),
            ("electronic-circuit -> goal:electronic-circuit electronic-circuit", 2.0, 1.0),
        ],
    );
}

fn missing(total: &Total, item: &str) -> f64 {
    total.graph.links.iter().filter(|l| l.item == item).map(|l| l.missing).sum()
}

#[test]
fn shortage_between_shops_leads_from_the_makers() {
    let db = db();
    let smelter = shop(&db, &[("iron-plate", 5.0)], vec![plain("iron-plate", "electric-furnace")]);
    let gears = shop(&db, &[("iron-gear-wheel", 4.0)], vec![plain("iron-gear-wheel", "assembling-machine-2")]);
    let total = total([("Smelting", &smelter), ("Gears", &gears)]);
    check(
        &total_links(&total),
        &[
            ("iron-plate -> iron-gear-wheel iron-plate", 8.0, 1.0),
            ("import:iron-ore -> iron-plate iron-ore", 5.0, 1.0),
            ("iron-gear-wheel -> goal:iron-gear-wheel iron-gear-wheel", 4.0, 1.0),
        ],
    );
    close(missing(&total, "iron-plate"), 3.0, 1e-6, "missing plates");
    close(missing(&total, "iron-ore"), 0.0, 1e-9, "nobody mines the ore");
}

#[test]
fn shortage_is_split_between_makers_and_consumers() {
    let db = db();
    let smelter = |rate: f64, machine: &str| shop(&db, &[("iron-plate", rate)], vec![plain("iron-plate", machine)]);
    let gears = shop(&db, &[("iron-gear-wheel", 4.0)], vec![plain("iron-gear-wheel", "assembling-machine-2")]);
    let circuits = shop(&db, &[("electronic-circuit", 2.0)], vec![plain("electronic-circuit", "assembling-machine-2")]);
    let find = |total: &Total, link: &str| -> Vec<(f64, f64)> {
        total_links(total).into_iter().filter(|l| l.0 == link).map(|l| (l.1, l.2)).collect()
    };

    let one = smelter(5.0, "electric-furnace");
    let hungry = total([("Smelting", &one), ("Gears", &gears), ("Circuits", &circuits)]);
    let [(to_gears, gear_share)] = find(&hungry, "iron-plate -> iron-gear-wheel iron-plate")[..] else { panic!("{hungry:#?}") };
    let [(to_circuits, circuit_share)] = find(&hungry, "iron-plate -> electronic-circuit iron-plate")[..] else { panic!("{hungry:#?}") };
    close(to_gears, 8.0, 1e-6, "gears");
    close(gear_share, 0.8, 1e-6, "share of the gears");
    close(to_circuits, 2.0, 1e-6, "circuits");
    close(circuit_share, 0.2, 1e-6, "share of the circuits");
    close(missing(&hungry, "iron-plate"), 5.0, 1e-6, "missing plates");

    let (steel, stone) = (smelter(4.0, "steel-furnace"), smelter(2.0, "stone-furnace"));
    let two = total([("Steel", &steel), ("Stone", &stone), ("Gears", &gears)]);
    let mut rates: Vec<f64> = find(&two, "iron-plate -> iron-gear-wheel iron-plate").iter().map(|l| l.0).collect();
    rates.sort_by(f64::total_cmp);
    close(rates[0], 8.0 / 3.0, 1e-6, "stone furnaces");
    close(rates[1], 16.0 / 3.0, 1e-6, "steel furnaces");
    close(missing(&two, "iron-plate"), 2.0, 1e-6, "missing plates");
}

#[test]
fn shortage_leads_from_machines_that_work_for_their_own_shop() {
    let db = db();
    let own = shop(
        &db,
        &[("electronic-circuit", 6.0)],
        vec![plain("electronic-circuit", "assembling-machine-2"), plain("iron-plate", "electric-furnace")],
    );
    let gears = shop(&db, &[("iron-gear-wheel", 4.0)], vec![plain("iron-gear-wheel", "assembling-machine-2")]);
    let total = total([("Circuits", &own), ("Gears", &gears)]);
    let got = total_links(&total);
    let rate = |link: &str| got.iter().find(|l| l.0 == link).map(|l| l.1);
    close(rate("iron-plate -> iron-gear-wheel iron-plate").unwrap(), 8.0, 1e-6, "gears");
    close(rate("iron-plate -> electronic-circuit iron-plate").unwrap(), 6.0, 1e-6, "circuits");
    assert_eq!(rate("import:iron-plate -> iron-gear-wheel iron-plate"), None);
    close(missing(&total, "iron-plate"), 8.0, 1e-6, "missing plates");
}

#[test]
fn same_machines_merge_and_fuels_stay_apart() {
    let db = db();
    let plates = |machine: &str, fuel: Option<&str>| {
        let goals = vec![Goal { item: "iron-plate".into(), amount: Amount::PerSecond(15.0) }];
        let lines = vec![plain("iron-plate", machine)];
        solve(&db, &Config::default(), &Workshop { name: "test".into(), fuel: fuel.map(String::from), goals, lines, ..Default::default() })
    };
    let shops = [plates("steel-furnace", None), plates("steel-furnace", Some("wood")), plates("stone-furnace", Some("nutrients"))];
    let coal = 24.0 * 90e3 / 4e6;
    assert_eq!(shops[1].fuel.len(), 1);
    assert_eq!(shops[1].fuel[0].item, "wood");
    close(shops[1].fuel[0].rate, 2.0 * coal, 1e-9, "wood");
    assert_eq!(shops[2].fuel[0].item, "coal");

    let total = total([("A", &shops[0]), ("B", &shops[1]), ("C", &shops[2])]);
    assert_eq!(total.groups.len(), 2);
    assert_eq!((total.groups[0].build, total.groups[0].shops.len()), (48, 2));
    close(total.groups[0].machines, 48.0, 1e-9, "machines");
    let got = total_links(&total);
    let rate = |link: &str| got.iter().filter(|l| l.0 == link).map(|l| l.1).sum::<f64>();
    close(rate("import:coal -> iron-plate coal"), coal + 2.0 * coal, 1e-9, "coal");
    close(rate("import:wood -> iron-plate wood"), 2.0 * coal, 1e-9, "wood");
    close(rate("iron-plate -> goal:iron-plate iron-plate"), 45.0, 1e-9, "plates");
}

#[test]
fn total_of_one_shop_is_the_same() {
    let lines = vec![
        plain("advanced-oil-processing", "oil-refinery"),
        plain("heavy-oil-cracking", "chemical-plant"),
        plain("light-oil-cracking", "chemical-plant"),
    ];
    let (plan, graph) = run(&db(), &[("light-oil", 75.0)], lines);
    let mut one = links(&plan, &graph);
    let mut all = total_links(&total([("Oil", &plan)]));
    one.sort_by(|a, b| a.0.cmp(&b.0));
    all.sort_by(|a, b| a.0.cmp(&b.0));
    let all: Vec<_> = all.iter().map(|l| (l.0.as_str(), l.1, l.2)).collect();
    check(&one, &all);
}
