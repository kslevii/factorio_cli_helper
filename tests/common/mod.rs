#![allow(dead_code, clippy::approx_constant)]
use fac::calc::{BeaconSet, ModuleStack, Setup};
use fac::data::*;
use fac::workshop::Line;

const ALL: &[&str] = &["consumption", "speed", "productivity", "pollution", "quality"];
const NO_PRODUCTIVITY: &[&str] = &["speed", "consumption", "pollution"];

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

struct M<'a> {
    name: &'a str,
    speed: f64,
    categories: &'a [&'a str],
    slots: u32,
    kw: f64,
}

fn machine(db: &mut Db, m: M, change: impl Fn(&mut Machine)) {
    let power = m.kw * 1e3;
    let mut machine = Machine {
        title: m.name.into(),
        speed: m.speed,
        categories: strings(m.categories),
        module_slots: m.slots,
        power,
        energy: Energy::Electric { drain: power / 30.0 },
        allowed_effects: strings(ALL),
        uses_modules: true,
        uses_beacons: true,
        quality_speed: db.qualities.iter().map(|(k, q)| (k.clone(), 1.0 + 0.3 * q.level as f64)).collect(),
        ..Default::default()
    };
    change(&mut machine);
    db.machines.insert(m.name.into(), machine);
}

fn recipe(db: &mut Db, name: &str, category: &str, time: f64, inputs: &[(&str, f64)], outputs: &[(&str, f64, f64)]) {
    db.recipes.insert(
        name.into(),
        Recipe {
            title: name.into(),
            categories: vec![category.into()],
            time,
            inputs: inputs.iter().map(|&(item, amount)| Ingredient { item: item.into(), amount }).collect(),
            outputs: outputs
                .iter()
                .map(|&(item, amount, catalyst)| Product { item: item.into(), amount, bonus_amount: amount - catalyst })
                .collect(),
            allow_productivity: true,
            allow_speed: true,
            allow_consumption: true,
            max_productivity: 3.0,
            emissions: 1.0,
            ..Default::default()
        },
    );
}

pub fn db() -> Db {
    let mut db = Db { game_version: "2.1.28".into(), ..Default::default() };
    for (name, level, beacon_power) in
        [("normal", 0, 1.0), ("uncommon", 1, 5.0 / 6.0), ("rare", 2, 4.0 / 6.0), ("epic", 3, 0.5), ("legendary", 5, 1.0 / 6.0)]
    {
        db.qualities.insert(
            name.into(),
            Quality {
                title: name.into(),
                level,
                module_multiplier: 1.0 + 0.3 * level as f64,
                beacon_power_multiplier: beacon_power,
            },
        );
    }

    let effect = |speed, productivity, consumption, pollution, quality| Effect { speed, productivity, consumption, pollution, quality };
    for (name, category, tier, effect) in [
        ("speed-module", "speed", 1, effect(0.2, 0.0, 0.5, 0.0, -0.01)),
        ("speed-module-2", "speed", 2, effect(0.3, 0.0, 0.6, 0.0, -0.015)),
        ("speed-module-3", "speed", 3, effect(0.5, 0.0, 0.7, 0.0, -0.025)),
        ("efficiency-module", "efficiency", 1, effect(0.0, 0.0, -0.3, 0.0, 0.0)),
        ("efficiency-module-2", "efficiency", 2, effect(0.0, 0.0, -0.4, 0.0, 0.0)),
        ("efficiency-module-3", "efficiency", 3, effect(0.0, 0.0, -0.5, 0.0, 0.0)),
        ("productivity-module", "productivity", 1, effect(-0.05, 0.04, 0.4, 0.05, 0.0)),
        ("productivity-module-2", "productivity", 2, effect(-0.1, 0.06, 0.6, 0.07, 0.0)),
        ("productivity-module-3", "productivity", 3, effect(-0.15, 0.1, 0.8, 0.1, 0.0)),
        ("quality-module", "quality", 1, effect(-0.05, 0.0, 0.0, 0.0, 0.01)),
    ] {
        db.modules.insert(name.into(), Module { title: name.into(), category: category.into(), tier, effect });
    }

    db.beacons.insert(
        "beacon".into(),
        Beacon {
            title: "beacon".into(),
            module_slots: 2,
            power: 480e3,
            effectivity: 1.5,
            effectivity_per_level: 0.2,
            profile: vec![1.0, 0.7071, 0.5773, 0.5, 0.4472, 0.4082, 0.3779, 0.3535, 0.3333, 0.3162, 0.3015, 0.2886],
            count_same_type: true,
            allowed_effects: strings(NO_PRODUCTIVITY),
        },
    );
    db.belts.insert("transport-belt".into(), Belt { title: "transport-belt".into(), speed: 15.0 });

    let burner = |m: &mut Machine| {
        m.energy = Energy::Burner { categories: vec!["chemical".into()], effectivity: 1.0 };
        m.allowed_effects = strings(NO_PRODUCTIVITY);
        (m.uses_modules, m.uses_beacons) = (false, false);
    };
    let half = |m: &mut Machine| m.base_effect.productivity = 0.5;
    let keep = |_: &mut Machine| {};
    machine(&mut db, M { name: "stone-furnace", speed: 1.0, categories: &["smelting"], slots: 0, kw: 90.0 }, burner);
    machine(&mut db, M { name: "steel-furnace", speed: 2.0, categories: &["smelting"], slots: 0, kw: 90.0 }, burner);
    machine(&mut db, M { name: "electric-furnace", speed: 2.0, categories: &["smelting"], slots: 2, kw: 180.0 }, keep);
    machine(&mut db, M { name: "assembling-machine-2", speed: 0.75, categories: &["crafting"], slots: 2, kw: 150.0 }, keep);
    machine(&mut db, M { name: "assembling-machine-3", speed: 1.25, categories: &["crafting"], slots: 4, kw: 375.0 }, keep);
    machine(&mut db, M { name: "foundry", speed: 4.0, categories: &["metallurgy"], slots: 4, kw: 2500.0 }, half);
    machine(&mut db, M { name: "electromagnetic-plant", speed: 2.0, categories: &["electromagnetics"], slots: 5, kw: 2000.0 }, half);
    machine(&mut db, M { name: "oil-refinery", speed: 1.0, categories: &["oil-processing"], slots: 3, kw: 420.0 }, |m| {
        m.allowed_effects.retain(|e| e != "quality")
    });
    machine(&mut db, M { name: "chemical-plant", speed: 1.0, categories: &["chemistry"], slots: 3, kw: 210.0 }, keep);
    machine(&mut db, M { name: "centrifuge", speed: 1.0, categories: &["centrifuging"], slots: 2, kw: 350.0 }, keep);
    machine(&mut db, M { name: "electric-mining-drill", speed: 0.5, categories: &["mining:basic-solid"], slots: 3, kw: 90.0 }, |m| {
        m.quality_speed.clear()
    });

    for (name, fluid) in [
        ("iron-ore", false), ("iron-plate", false), ("copper-plate", false), ("copper-cable", false), ("electronic-circuit", false),
        ("iron-gear-wheel", false), ("transport-belt", false), ("uranium-235", false), ("uranium-238", false), ("molten-iron", true),
        ("crude-oil", true), ("water", true), ("heavy-oil", true), ("light-oil", true), ("petroleum-gas", true),
    ] {
        db.items.insert(name.into(), Item { title: name.into(), fluid, ..Default::default() });
    }
    for (name, category, joules) in [("coal", "chemical", 4e6), ("nutrients", "nutrients", 2e6), ("wood", "chemical", 2e6)] {
        db.items.insert(
            name.into(),
            Item { title: name.into(), fuel_value: joules, fuel_categories: vec![category.into()], ..Default::default() },
        );
    }

    let db_ = &mut db;
    recipe(db_, "iron-plate", "smelting", 3.2, &[("iron-ore", 1.0)], &[("iron-plate", 1.0, 0.0)]);
    recipe(db_, "casting-iron", "metallurgy", 3.2, &[("molten-iron", 20.0)], &[("iron-plate", 2.0, 0.0)]);
    recipe(db_, "iron-gear-wheel", "crafting", 0.5, &[("iron-plate", 2.0)], &[("iron-gear-wheel", 1.0, 0.0)]);
    recipe(db_, "copper-cable", "crafting", 0.5, &[("copper-plate", 1.0)], &[("copper-cable", 2.0, 0.0)]);
    recipe(db_, "electronic-circuit", "crafting", 0.5, &[("iron-plate", 1.0), ("copper-cable", 3.0)], &[("electronic-circuit", 1.0, 0.0)]);
    recipe(db_, "transport-belt", "metallurgy", 0.5, &[("iron-plate", 1.0), ("iron-gear-wheel", 1.0)], &[("transport-belt", 2.0, 0.0)]);
    recipe(
        db_, "advanced-oil-processing", "oil-processing", 5.0,
        &[("water", 50.0), ("crude-oil", 100.0)],
        &[("heavy-oil", 25.0, 0.0), ("light-oil", 45.0, 0.0), ("petroleum-gas", 55.0, 0.0)],
    );
    recipe(db_, "heavy-oil-cracking", "chemistry", 2.0, &[("water", 30.0), ("heavy-oil", 40.0)], &[("light-oil", 30.0, 0.0)]);
    recipe(db_, "light-oil-cracking", "chemistry", 2.0, &[("water", 30.0), ("light-oil", 30.0)], &[("petroleum-gas", 20.0, 0.0)]);
    recipe(
        db_, "kovarex-enrichment-process", "centrifuging", 60.0,
        &[("uranium-235", 40.0), ("uranium-238", 5.0)],
        &[("uranium-235", 41.0, 40.0), ("uranium-238", 2.0, 2.0)],
    );
    recipe(db_, "mine:iron-ore", "mining:basic-solid", 1.0, &[], &[("iron-ore", 1.0, 0.0)]);
    recipe(db_, "pump:water", "offshore-pump", 1.0, &[], &[("water", 1200.0, 0.0)]);
    db.recipes.get_mut("mine:iron-ore").unwrap().kind = RecipeKind::Mining;
    db.recipes.get_mut("pump:water").unwrap().kind = RecipeKind::Pump;
    db.recipes.get_mut("transport-belt").unwrap().allow_productivity = false;
    db
}

pub fn stack(name: &str, count: u32) -> ModuleStack {
    ModuleStack { name: name.into(), quality: "normal".into(), count }
}

pub fn setup(machine: &str, modules: Vec<ModuleStack>, beacons: u32, beacon_modules: Vec<ModuleStack>) -> Setup {
    let set = BeaconSet { beacon: "beacon".into(), quality: "normal".into(), count: beacons, modules: beacon_modules };
    Setup { machine: machine.into(), quality: "normal".into(), modules, beacons: if beacons > 0 { vec![set] } else { vec![] } }
}

pub fn line(recipe: &str, setup: Setup) -> Line {
    Line {
        recipe: recipe.into(),
        machine: Some(setup.machine),
        quality: Some(setup.quality),
        modules: Some(setup.modules),
        beacons: Some(setup.beacons),
    }
}

pub fn plain(recipe: &str, machine: &str) -> Line {
    line(recipe, setup(machine, vec![], 0, vec![]))
}

pub fn close(got: f64, want: f64, tolerance: f64, what: &str) {
    assert!((got - want).abs() <= tolerance, "{what}: got {got}, expected {want}");
}
