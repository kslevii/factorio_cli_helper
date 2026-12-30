use fac::cache;
use fac::config::Config;
use fac::data::{Db, Energy, Kind, RecipeKind};
use fac::i18n::{self, Lang};
use fac::save;
use fac::workshop::Amount;
use serde_json::{Value, json};

fn dump() -> Value {
    json!({
        "item": {
            "iron-plate": {"stack_size": 100}, "iron-ore": {"stack_size": 50}, "uranium-ore": {"stack_size": 50},
            "copper-plate": {"stack_size": 100}, "uranium-235": {"stack_size": 100}, "uranium-238": {"stack_size": 100},
            "used-cell": {"stack_size": 50}, "glass": {"stack_size": 50}, "gear": {"stack_size": 100}, "ice": {"stack_size": 50},
            "coal": {"stack_size": 50, "fuel_value": "4MJ", "fuel_categories": ["chemical"]},
            "wood": {"stack_size": 100, "fuel_value": "2MJ", "fuel_category": "chemical"},
            "secret": {"stack_size": 1, "hidden": true}
        },
        "fluid": {"water": {}, "acid": {}, "hot": {}, "cold": {}, "petroleum": {}, "crude": {}, "light": {}},
        "quality": {"normal": {"level": 0}, "rare": {"level": 2}, "legendary": {"level": 5, "default_multiplier": 3.0}},
        "recipe": {
            "iron-plate": {"categories": ["smelting"], "energy_required": 3.2, "allow_productivity": true,
                "ingredients": [{"type": "item", "name": "iron-ore", "amount": 1}],
                "results": [{"type": "item", "name": "iron-plate", "amount": 1}]},
            "copper-plate": {"categories": ["smelting"], "ingredients": {},
                "results": [{"name": "copper-plate", "amount": 1}]},
            "gear": {"category": "crafting", "additional_categories": ["pressing"],
                "ingredients": [{"name": "iron-plate", "amount": 2}],
                "results": [{"name": "gear", "amount_min": 1, "amount_max": 3, "probability": 0.5}]},
            "kovarex": {"categories": ["centrifuging"],
                "ingredients": [{"name": "uranium-235", "amount": 40}, {"name": "uranium-238", "amount": 5}],
                "results": [{"name": "uranium-235", "amount": 41, "ignored_by_productivity": 40},
                            {"name": "uranium-238", "amount": 2, "ignored_by_stats": 2}]},
            "uranium-processing": {"categories": ["centrifuging"],
                "ingredients": [{"name": "uranium-ore", "amount": 10}],
                "results": [{"name": "uranium-235", "amount": 1, "independent_probability": 0.007},
                            {"name": "uranium-238", "amount": 1, "shared_probability": {"min": 0.007, "max": 1.0}}]},
            "reprocessing": {"categories": ["centrifuging"], "ingredients": [{"name": "used-cell", "amount": 5}],
                "results": [{"name": "uranium-238", "amount": 3}]},
            "glass-from-cells": {"ingredients": [{"name": "used-cell", "amount": 1}], "results": [{"name": "glass", "amount": 1}]},
            "glass-from-ore": {"ingredients": [{"name": "iron-ore", "amount": 9}, {"name": "water", "amount": 9}],
                "results": [{"name": "glass", "amount": 1}, {"name": "copper-plate", "amount": 1}]},
            "make-hot": {"ingredients": [{"name": "acid", "amount": 1}, {"name": "coal", "amount": 1}, {"name": "crude", "amount": 1}],
                "results": [{"name": "hot", "amount": 50}]},
            "cooling": {"ingredients": [{"name": "hot", "amount": 10}], "results": [{"name": "cold", "amount": 10}]},
            "science": {"main_product": "gear",
                "ingredients": [{"name": "cold", "amount": 6}],
                "results": [{"name": "hot", "amount": 3}, {"name": "gear", "amount": 1}]},
            "reheat": {"ingredients": [{"name": "cold", "amount": 6}], "results": [{"name": "hot", "amount": 6}]},
            "cracking": {"ingredients": [{"name": "light", "amount": 30}, {"name": "water", "amount": 30}],
                "results": [{"name": "petroleum", "amount": 20}]},
            "advanced-oil": {"ingredients": [{"name": "crude", "amount": 100}],
                "results": [{"name": "light", "amount": 45}, {"name": "petroleum", "amount": 55}]},
            "basic-oil": {"ingredients": [{"name": "crude", "amount": 100}],
                "results": [{"name": "petroleum", "amount": 45}]},
            "melting": {"ingredients": [{"name": "ice", "amount": 1}], "results": [{"name": "water", "amount": 20}]},
            "scrap-recycling": {"categories": ["recycling"], "ingredients": [{"name": "coal", "amount": 1}],
                "results": [{"name": "ice", "amount": 0, "extra_count_fraction": 0.25}]},
            "gear-recycling": {"hidden": true, "ingredients": [], "results": [{"name": "iron-plate", "amount": 1}]},
            "water-barrel": {"subgroup": "fill-barrel", "ingredients": [], "results": [{"name": "gear", "amount": 1}]},
            "parameter-0": {"parameter": true, "results": [{"name": "gear", "amount": 1}]},
            "recipe-unknown": {"ingredients": {}}
        },
        "furnace": {
            "electric-furnace": {"crafting_speed": 2, "crafting_categories": ["smelting"], "module_slots": 2,
                "energy_usage": "180kW", "energy_source": {"type": "electric", "emissions_per_minute": {"pollution": 1}},
                "allowed_effects": ["speed", "productivity"]},
            "stone-furnace": {"crafting_speed": 1, "crafting_categories": ["smelting"], "energy_usage": "90kW",
                "energy_source": {"type": "burner", "fuel_categories": ["chemical"], "effectivity": 1},
                "effect_receiver": {"uses_module_effects": false, "uses_beacon_effects": false}}
        },
        "assembling-machine": {
            "foundry": {"crafting_speed": 4, "crafting_categories": ["pressing"], "energy_usage": "2.5MW",
                "energy_source": {"type": "electric", "drain": "10kW"},
                "effect_receiver": {"base_effect": {"productivity": 0.5}}, "allowed_effects": {}}
        },
        "mining-drill": {
            "big": {"mining_speed": 2.5, "resource_categories": ["basic-solid"], "energy_usage": "300kW",
                "energy_source": {"type": "electric", "emissions_per_minute": {"pollution": 40, "spores": 7}}, "input_fluid_box": {}, "module_slots": 4},
            "burner": {"mining_speed": 0.25, "resource_categories": ["basic-solid"], "energy_usage": "150kW",
                "energy_source": {"type": "burner"}, "allowed_effects": {}}
        },
        "resource": {
            "iron-ore": {"minable": {"mining_time": 1, "result": "iron-ore"}},
            "uranium-ore": {"minable": {"mining_time": 2, "result": "uranium-ore", "fluid_amount": 10, "required_fluid": "acid"}},
            "crude": {"category": "basic-fluid", "minable": {"mining_time": 1, "results": [{"name": "crude", "amount": 10}]}}
        },
        "offshore-pump": {"offshore-pump": {"pumping_speed": 20, "energy_source": {"type": "void"}, "energy_usage": "60kW"}},
        "tile": {"water": {"fluid": "water"}, "deepwater": {"fluid": "water"}, "grass": {}},
        "module": {"speed-module-3": {"category": "speed", "tier": 3, "effect": {"speed": 0.5, "consumption": 0.7}}},
        "beacon": {"beacon": {"module_slots": 2, "energy_usage": "480kW", "distribution_effectivity": 1.5,
            "distribution_effectivity_bonus_per_quality_level": 0.2, "beacon_counter": "same_type",
            "profile": [1, 0.7], "allowed_effects": ["speed"]}},
        "transport-belt": {"transport-belt": {"speed": 0.03125}},
        "inserter": {
            "inserter": {"rotation_speed": 0.014},
            "stack-inserter": {"rotation_speed": 0.04, "bulk": true, "stack_size_bonus": 4, "max_belt_stack_size": 4}
        },
        "technology": {
            "bulk-inserter": {"effects": [{"type": "unlock-recipe"}, {"type": "bulk-inserter-capacity-bonus", "modifier": 1}]},
            "inserter-capacity-bonus-2": {"effects": [{"type": "inserter-stack-size-bonus", "modifier": 1},
                {"type": "bulk-inserter-capacity-bonus", "modifier": 2}]}
        }
    })
}

struct Locale(std::path::PathBuf);

impl Drop for Locale {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn db(test: &str) -> Db {
    read(test, &dump())
}

fn read(test: &str, dump: &Value) -> Db {
    let dir = Locale(std::env::temp_dir().join(format!("fac-test-{}-{test}", std::process::id())));
    let write = |lang: Lang, kind: &str, names: Value| {
        let folder = dir.0.join(lang.code());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{kind}-locale.json")), json!({"names": names}).to_string()).unwrap();
    };
    write(Lang::En, "item", json!({"iron-plate": "Iron plate", "copper-plate": "Copper plate", "iron-ore": "Iron ore",
        "gear": "Green gear", "secret": "Secret", "wood": "Wood"}));
    write(Lang::En, "entity", json!({"iron-ore": "Iron ore", "electric-furnace": "Electric furnace"}));
    write(Lang::En, "fluid", json!({"water": "Water", "acid": "Acid", "steam": "Steam"}));
    write(Lang::En, "item-group", json!({"goods": "Goods", "liquids": "Liquids"}));
    write(Lang::Ru, "item", json!({"iron-plate": "Железная плита", "copper-plate": "Медная плита", "iron-ore": "Железная руда",
        "gear": "Зелёная шестерня", "secret": "Секрет", "wood": "Древесина"}));
    write(Lang::Ru, "entity", json!({"iron-ore": "Железная руда", "electric-furnace": "Электрическая печь"}));
    write(Lang::Ru, "fluid", json!({"water": "Вода", "steam": "Пар"}));
    write(Lang::Ru, "item-group", json!({"goods": "Товары"}));
    let folders = Lang::ALL.map(|lang| (lang, dir.0.join(lang.code())));
    Db::from_dump(dump, &folders, "2.1.28").unwrap()
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

#[test]
fn skips_service_recipes() {
    let db = db("skip");
    for name in ["gear-recycling", "water-barrel", "parameter-0", "recipe-unknown"] {
        assert!(!db.recipes.contains_key(name), "{name}");
    }
    assert!(db.recipes.contains_key("scrap-recycling"));
    assert!(!db.items.contains_key("secret"));
}

#[test]
fn reads_products_and_categories() {
    let db = db("products");
    let gear = &db.recipes["gear"];
    assert_eq!(gear.categories, ["crafting", "pressing"]);
    close(gear.time, 0.5);
    close(gear.outputs[0].amount, 1.0);
    let kovarex = &db.recipes["kovarex"].outputs;
    close(kovarex[0].bonus_amount, 1.0);
    close(kovarex[1].bonus_amount, 0.0);
    let uranium = &db.recipes["uranium-processing"].outputs;
    close(uranium[0].amount, 0.007);
    close(uranium[1].amount, 0.993);
    close(db.recipes["scrap-recycling"].outputs[0].amount, 0.25);
    assert!(db.recipes["copper-plate"].inputs.is_empty());
    assert_eq!(db.recipes["science"].outputs[0].item, "gear", "the main product comes first");
}

#[test]
fn reads_machines() {
    let db = db("machines");
    let furnace = &db.machines["electric-furnace"];
    assert_eq!(furnace.energy, Energy::Electric { drain: 6000.0 });
    close(furnace.quality_speed["rare"], 1.6);
    close(furnace.quality_speed["legendary"], 3.0);
    let foundry = &db.machines["foundry"];
    assert_eq!(foundry.energy, Energy::Electric { drain: 10e3 });
    close(foundry.power, 2.5e6);
    close(foundry.base_effect.productivity, 0.5);
    assert!(foundry.allowed_effects.is_empty());
    assert!(!db.machines["stone-furnace"].uses_modules);
    let drill = &db.machines["big"];
    assert_eq!(drill.energy, Energy::Electric { drain: 0.0 });
    assert!(drill.quality_speed.is_empty());
    assert_eq!(drill.allowed_effects.len(), 5);
    assert!(db.machines["burner"].allowed_effects.is_empty());
    close(furnace.pollution, 1.0);
    close(drill.pollution, 40.0);
    close(db.machines["burner"].pollution, 0.0);
    close(db.recipes["melting"].emissions, 1.0);
    close(db.recipes["mine:uranium-ore"].emissions, 1.0);
    close(db.belts["transport-belt"].speed, 15.0);
    close(db.qualities["rare"].module_multiplier, 1.6);
    assert!(db.beacons["beacon"].count_same_type);
}

#[test]
fn reads_fuel_in_both_forms() {
    let db = db("fuel");
    close(db.items["coal"].fuel_value, 4e6);
    assert_eq!(db.items["coal"].fuel_categories, ["chemical"]);
    assert_eq!(db.items["wood"].fuel_categories, ["chemical"]);
}

#[test]
fn reads_inserters_and_their_research() {
    let db = db("inserters");
    let read = |name: &str| {
        let i = &db.inserters[name];
        (i.swing, i.hand, i.max_hand, i.belt_stack)
    };
    assert_eq!(read("inserter"), (70.0, 1, 2, 1));
    assert_eq!(read("stack-inserter"), (24.0, 6, 8, 4));

}

#[test]
fn items_in_the_hand_follow_research() {
    let (full, base) = (cache::built_in(true), cache::built_in(false));
    let mut config = Config::default();
    let hands = |db: &Db, config: &Config, names: [&str; 3]| {
        names.map(|name| db.inserters.get(name).map_or(0, |i| config.inserter_hand(i)))
    };
    let names = ["fast-inserter", "bulk-inserter", "stack-inserter"];
    assert_eq!(hands(&full, &config, names), [1, 2, 6]);
    assert_eq!(hands(&base, &config, names), [1, 2, 0]);

    config.set(&full, "inserter_hand", "3").unwrap();
    config.set(&full, "bulk_inserter_hand", "4").unwrap();
    assert_eq!((config.research.inserter, config.research.bulk_inserter), (2, 3));
    assert_eq!(hands(&full, &config, names), [3, 4, 8]);

    config.set(&full, "inserter_hand", "4").unwrap();
    config.set(&full, "bulk_inserter_hand", "12").unwrap();
    assert_eq!(hands(&full, &config, names), [4, 12, 16]);
    assert_eq!(hands(&base, &config, names), [3, 12, 0]);

    for (db, key, value, limits) in [
        (&full, "inserter_hand", "5", "from 1 to 4"),
        (&full, "inserter_hand", "0", "from 1 to 4"),
        (&full, "inserter_hand", "2.5", "from 1 to 4"),
        (&base, "inserter_hand", "4", "from 1 to 3"),
        (&full, "bulk_inserter_hand", "1", "from 2 to 12"),
        (&base, "bulk_inserter_hand", "13", "from 2 to 12"),
    ] {
        let error = config.set(db, key, value).unwrap_err().to_string();
        assert_eq!(error, format!("items in the hand must be {limits}"), "{key} {value}");
    }
    config.set(&full, "inserter_hand", "-").unwrap();
    config.set(&full, "bulk_inserter_hand", "").unwrap();
    assert_eq!(hands(&full, &config, names), [1, 2, 6]);
}

#[test]
fn default_inserter_is_a_setting() {
    let (full, base) = (cache::built_in(true), cache::built_in(false));
    let mut config = Config::default();
    assert_eq!(config.set(&full, "inserter", "nosuch").unwrap_err().to_string(), "no inserter \"nosuch\"");
    config.set(&full, "inserter", "stack inserter").unwrap();
    assert_eq!(config.inserter, "stack-inserter");
    assert!(config.problems(&full).is_empty());
    assert_eq!(config.problems(&base), ["inserter: no inserter \"stack-inserter\""]);
    config.set(&full, "inserter", "-").unwrap();
    assert_eq!(config.inserter, "inserter");
}

#[test]
fn builds_mining_and_pumps() {
    let db = db("mining");
    let uranium = &db.recipes["mine:uranium-ore"];
    assert_eq!(uranium.kind, RecipeKind::Mining);
    close(uranium.time, 2.0);
    close(uranium.inputs[0].amount, 1.0);
    assert_eq!(db.machines_for("mine:uranium-ore"), ["big"], "the burner drill has no pipe input");
    assert_eq!(db.machines_for("mine:iron-ore"), ["burner", "big"]);
    close(db.recipes["mine:crude"].outputs[0].amount, 10.0);
    assert_eq!(db.recipes["pump:water"].kind, RecipeKind::Pump);
    close(db.machines["offshore-pump"].speed, 1200.0);
}

#[test]
fn orders_recipes() {
    let db = db("orders");
    assert_eq!(db.recipes_for("iron-ore"), ["mine:iron-ore"]);
    assert_eq!(db.recipes_for("water")[0], "pump:water");
    assert_eq!(db.recipes_for("petroleum")[0], "basic-oil");
    assert_eq!(db.recipes_for("uranium-235"), ["uranium-processing", "kovarex"]);
    assert_eq!(db.recipes_for("glass"), ["glass-from-ore", "glass-from-cells"], "nothing makes used cells");
    assert_eq!(db.recipes_for("uranium-238"), ["uranium-processing", "reprocessing"]);
    assert_eq!(db.recipes_for("hot"), ["make-hot", "reheat", "science"]);
}

#[test]
fn places_in_the_crafting_menu() {
    let mut dump = dump();
    dump["item-group"] = json!({"goods": {"order": "b"}, "liquids": {"order": "a"}, "other": {"order": "z"}});
    dump["item-subgroup"] = json!({
        "parts": {"group": "goods", "order": "a"}, "plates": {"group": "goods", "order": "b"},
        "oil": {"group": "goods", "order": "c"}, "fluid": {"group": "liquids", "order": "a"}
    });
    for (kind, name, subgroup, order) in [
        ("item", "gear", "parts", "z"), ("item", "iron-plate", "plates", "b"), ("item", "copper-plate", "plates", "a"),
        ("item", "iron-ore", "plates", "c"), ("fluid", "petroleum", "", "a"), ("fluid", "crude", "", "b"),
        ("recipe", "cracking", "oil", "b"), ("recipe", "basic-oil", "oil", "a"), ("recipe", "copper-plate", "", "x"),
    ] {
        let p = dump[kind][name].as_object_mut().unwrap();
        p.insert("order".into(), order.into());
        if !subgroup.is_empty() {
            p.insert("subgroup".into(), subgroup.into());
        }
    }
    dump["item"]["hidden-part"] = json!({"stack_size": 5, "hidden": true, "subgroup": "plates", "order": "a2"});
    dump["recipe"]["hidden-part"] = json!({"ingredients": [], "results": [{"name": "hidden-part", "amount": 1}]});
    let db = read("menu", &dump);
    let groups: Vec<(&str, &str, u32)> = db.groups.iter().map(|(n, g)| (n.as_str(), g.title.as_str(), g.order)).collect();
    assert_eq!(groups, [("goods", "Goods", 1), ("liquids", "Liquids", 0), ("other", "other", 2)]);
    assert_eq!(db.localized(Lang::Ru).groups["goods"].title, "Товары");

    let mut items: Vec<&str> = ["iron-plate", "copper-plate", "gear", "petroleum", "crude", "coal"].to_vec();
    items.sort_by_key(|i| db.items[*i].order);
    assert_eq!(items, ["petroleum", "crude", "gear", "copper-plate", "iron-plate", "coal"]);
    let mut recipes: Vec<&str> = db.recipes.iter().filter(|(_, r)| r.group == "goods").map(|(n, _)| n.as_str()).collect();
    recipes.sort_by_key(|r| db.recipes[*r].order);
    let place = |r: &str| db.recipes[r].subgroup.as_str();
    assert_eq!(recipes, ["gear", "science", "hidden-part", "iron-plate", "mine:iron-ore", "copper-plate", "basic-oil", "cracking"]);
    assert_eq!(["gear", "copper-plate", "cracking"].map(place), ["parts", "plates", "oil"]);
}

#[test]
fn menu_without_groups() {
    let db = db("no-menu");
    assert_eq!(db.groups.keys().collect::<Vec<_>>(), ["other"]);
    assert!(db.items.values().all(|i| i.group == "other") && db.recipes.values().all(|r| r.group == "other"));
}

#[test]
fn reads_power_buildings() {
    let mut dump = dump();
    let electric = json!({"type": "electric", "usage_priority": "secondary-output"});
    dump["fluid"]["water"] = json!({"heat_capacity": "2kJ", "default_temperature": 15});
    dump["fluid"]["steam"] = json!({"heat_capacity": "0.2kJ", "default_temperature": 15});
    dump["item"]["cell"] = json!({"stack_size": 50, "fuel_value": "8GJ", "fuel_category": "nuclear", "burnt_result": "used-cell"});
    dump["recipe"]["neutralisation"] = json!({"ingredients": [{"name": "acid", "amount": 100}],
        "results": [{"name": "steam", "amount": 1000, "temperature": 500}]});
    dump["boiler"] = json!({
        "boiler": {"mode": "output-to-separate-pipe", "target_temperature": 165, "energy_consumption": "1.8MW",
            "fluid_box": {"filter": "water"}, "output_fluid_box": {"filter": "steam"},
            "energy_source": {"type": "burner", "fuel_categories": ["chemical"], "emissions_per_minute": {"pollution": 30}}},
        "exchanger": {"mode": "output-to-separate-pipe", "target_temperature": 500, "energy_consumption": "9.7MW",
            "fluid_box": {"filter": "water"}, "output_fluid_box": {"filter": "steam"}, "energy_source": {"type": "heat"}},
        "kettle": {"target_temperature": 90, "energy_consumption": "1MW", "fluid_box": {"filter": "water"}, "energy_source": {"type": "void"}},
        "secret": {"hidden": true, "mode": "output-to-separate-pipe", "target_temperature": 300,
            "fluid_box": {"filter": "water"}, "output_fluid_box": {"filter": "steam"}}
    });
    dump["generator"] = json!({
        "engine": {"maximum_temperature": 165, "fluid_usage_per_tick": 0.5, "fluid_box": {"filter": "steam"}, "energy_source": electric},
        "turbine": {"maximum_temperature": 600, "fluid_usage_per_tick": 1, "effectivity": 0.5, "fluid_box": {"filter": "steam"}, "energy_source": electric},
        "diesel": {"burns_fluid": true, "maximum_temperature": 15, "fluid_usage_per_tick": 1, "fluid_box": {"filter": "steam"}, "energy_source": electric}
    });
    dump["reactor"] = json!({
        "reactor": {"consumption": "40MW", "neighbour_bonus": 0.5, "energy_source": {"type": "burner", "fuel_categories": ["nuclear"]}},
        "tower": {"consumption": "20MW", "neighbour_bonus": 0, "energy_source": {"type": "burner", "fuel_categories": ["chemical"], "effectivity": 2.5}}
    });
    let db = read("power", &dump);
    let flows = |name: &str| {
        let r = &db.recipes[name];
        let inputs: Vec<(&str, f64)> = r.inputs.iter().map(|i| (i.item.as_str(), i.amount)).collect();
        let outputs: Vec<(&str, f64)> = r.outputs.iter().map(|o| (o.item.as_str(), o.amount)).collect();
        (r.time, inputs, outputs)
    };
    assert_eq!(flows("power:boiler"), (1.0, vec![("water", 6.0)], vec![("steam", 60.0)]));
    assert_eq!(flows("power:exchanger"), (1.0, vec![("water", 10.0), ("heat", 9.7)], vec![("steam:500", 100.0)]));
    assert_eq!(flows("power:engine"), (1.0, vec![("steam", 30.0)], vec![("electricity", 0.9)]));
    assert_eq!(flows("power:turbine"), (1.0, vec![("steam:500", 60.0)], vec![("electricity", 2.91)]));
    assert_eq!(flows("power:reactor"), (200.0, vec![("cell", 1.0)], vec![("heat", 8000.0), ("used-cell", 1.0)]));
    assert_eq!(flows("power:reactor:3").2[0], ("heat", 20000.0));
    assert_eq!(flows("power:tower"), (1.0, vec![], vec![("heat", 20.0)]));
    assert_eq!(flows("neutralisation:500").2, [("steam:500", 1000.0)]);
    for name in ["power:kettle", "power:secret", "power:diesel", "power:tower:1", "power:reactor:4", "neutralisation:165"] {
        assert!(!db.recipes.contains_key(name), "{name}");
    }

    let boiler = &db.machines["boiler"];
    assert_eq!(boiler.energy, Energy::Burner { categories: vec!["chemical".into()], effectivity: 1.0 });
    assert_eq!((boiler.power, boiler.pollution, boiler.quality_speed["legendary"]), (1.8e6, 30.0, 3.0));
    for name in ["exchanger", "engine", "turbine", "reactor"] {
        assert_eq!((&db.machines[name].energy, db.machines[name].power), (&Energy::None, 0.0), "{name}");
    }
    let russian = db.localized(Lang::Ru);
    for (name, en, ru) in [
        ("electricity", "Electricity", "Электричество"),
        ("steam:500", "Steam 500°C", "Пар 500°C"),
        ("power:engine", "engine: Electricity", "engine: Электричество"),
        ("power:reactor", "reactor: Heat", "reactor: Тепло"),
        ("power:reactor:1", "reactor, 1 neighbour: Heat", "reactor, 1 сосед: Тепло"),
        ("power:reactor:2", "reactor, 2 neighbours: Heat", "reactor, 2 соседа: Тепло"),
        ("neutralisation:500", "neutralisation, 500°C", "neutralisation, 500°C"),
    ] {
        assert_eq!((db.title(name).as_str(), russian.title(name).as_str()), (en, ru));
    }
    assert!(db.items["heat"].power && !db.items["heat"].fluid && db.items["steam:500"].fluid);
}

#[test]
fn amounts_of_power() {
    let read = |text: &str| text.parse::<Amount>().map(|a| (a.to_string(), a.label())).map_err(|e| e.to_string());
    for (text, file, screen) in [
        ("40MW", "40MW", "40 MW"), ("40 mw", "40MW", "40 MW"), ("40МВт", "40MW", "40 MW"), ("40000kW", "40MW", "40 MW"),
        ("1.2GW", "1200MW", "1.2 GW"), ("1,2ГВт", "1200MW", "1.2 GW"), ("500 кВт", "0.5MW", "500 kW"),
        ("2.01GW", "2010MW", "2.01 GW"), ("4.02GW", "4020MW", "4.02 GW"), ("2.1kW", "0.0021MW", "2.1 kW"),
    ] {
        assert_eq!(read(text), Ok((file.into(), screen.into())), "{text}");
        assert_eq!(read(file).unwrap().0, file);
    }
    assert!(read("500W").unwrap_err().starts_with("cannot read the amount"));

    let db = cache::built_in(false);
    let check = |item: &str, amount: &str| {
        let error = amount.parse::<Amount>().unwrap().check(&db, item).err();
        error.map_or(String::new(), |e| e.to_string())
    };
    for amount in ["40/s", "40", "60/m", "1b"] {
        assert_eq!(check("electricity", amount), "\"Electricity\" is power, its amount is set in megawatts, for example 10MW");
    }
    for item in ["electricity", "heat"] {
        assert_eq!((check(item, "40MW"), check(item, "40x")), (String::new(), String::new()));
    }
    assert_eq!(check("iron-plate", "40MW"), "\"Iron plate\" is not power, its amount is set per second, for example 15/s");
    assert_eq!(check("water", "40MW"), "\"Water\" is not power, its amount is set per second, for example 15/s");
    assert_eq!(check("water", "1b"), "\"Water\" is a fluid, its amount is set per second, for example 100/s");
    assert_eq!(check("iron-plate", "1b"), "");
}

#[test]
fn raw_materials_are_mined_or_have_no_recipe() {
    for space_age in [true, false] {
        let db = cache::built_in(space_age);
        let mut config = Config { space_age, ..Config::default() };
        for (item, raw) in [
            ("coal", true), ("water", true), ("crude-oil", true), ("stone", true), ("wood", true),
            ("heavy-oil", false), ("sulfuric-acid", false), ("copper-cable", false), ("stone-brick", false),
            ("steam", false), ("electricity", false), ("heat", false),
        ] {
            assert_eq!(config.is_raw(&db, item), raw, "{item}, Space Age: {space_age}");
        }
        config.recipes.insert("water".into(), "ice-melting".into());
        assert_eq!(config.is_raw(&db, "water"), !space_age);
    }
}

#[test]
fn titles_follow_the_language() {
    let db = db("titles");
    let (english, russian) = (db.localized(Lang::En), db.localized(Lang::Ru));
    for (name, en, ru) in [
        ("iron-plate", "Iron plate", "Железная плита"),
        ("electric-furnace", "Electric furnace", "Электрическая печь"),
        ("mine:iron-ore", "Mining: Iron ore", "Добыча: Железная руда"),
        ("pump:water", "Pump: Water", "Насос: Вода"),
        ("foundry", "foundry", "foundry"),
    ] {
        assert_eq!((db.title(name).as_str(), english.title(name).as_str(), russian.title(name).as_str()), (en, en, ru));
    }
}

#[test]
fn searches_in_russian_and_english() {
    let db = db("search");
    assert_eq!(db.search(Kind::Item, "iron plates")[0], "iron-plate");
    assert_eq!(db.search(Kind::Machine, "electric"), ["electric-furnace"]);
    assert_eq!(db.search(Kind::Item, "iron-plate")[0], "iron-plate");
    assert_eq!(db.search(Kind::Item, "железная пластина"), ["iron-plate"]);
    assert_eq!(db.search(Kind::Item, "ПЛАСТИНА"), ["copper-plate", "iron-plate"]);
    assert_eq!(db.search(Kind::Item, "зеленая"), ["gear"]);
    assert_eq!(db.search(Kind::Item, "руды железной"), ["iron-ore"]);
    assert_eq!(db.search(Kind::Machine, "печь"), ["electric-furnace"]);
    assert!(db.search(Kind::Item, "древесина").is_empty());
    assert!(db.search(Kind::Item, "секрет").is_empty());
}

#[test]
fn summarizes_save() {
    let db = db("save");
    let titles = "surface:nauvis\tNauvis\nstatus:full_output\tFull output\nentity:pole\tPole\n";
    let group = |surface: &str, modules: &str, count: u32, speed: f64, statuses: Value| {
        json!({"surface": surface, "machine": "electric-furnace", "kind": "furnace", "quality": "normal",
            "recipe": "iron-plate", "modules": modules, "beacons": "8xbeacon@normal[2xspeed-module-3@normal]",
            "count": count, "speed": speed, "productivity": 0.0, "yield": count, "statuses": statuses})
    };
    let stats = save::parse(
        json!({
            "tick": 216000, "samples": 10, "rockets": 1,
            "research": {"done": 1, "total": 2},
            "bonuses": {"mining": 0.1, "inserter": 1, "bulk_inserter": 3, "recipes": {"iron-plate": 0.5}}, "lab": {"speed": 0, "productivity": 0},
            "groups": [
                group("nauvis", "2xspeed-module-3@normal", 3, 12.0, json!({"working": 15, "full_output": 15})),
                group("nauvis", "", 1, 2.0, json!({"full_output": 10}))
            ],
            "surfaces": [
                {"name": "empty", "items": {}, "fluids": {}, "power": {"input": {}, "output": {}}, "buildings": {}},
                {"name": "nauvis", "evolution": 0.25,
                 "items": {"iron-plate": {"made": 60, "used": 120, "made_total": 1000, "used_total": 900},
                           "gear": {"made": 60, "used": 61, "made_total": 1, "used_total": 1}},
                 "fluids": {}, "power": {"input": {"pole": 1000}, "output": {}}, "buildings": {"pole": 4}}
            ]
        }),
        titles,
    )
    .unwrap();
    assert_eq!((stats.bonuses.inserter, stats.bonuses.bulk_inserter), (1, 3));
    let s = save::summary(&db, &stats);
    assert_eq!(s.play_seconds, 3600);
    assert_eq!(s.surfaces.len(), 1, "an empty surface is not shown");
    let nauvis = &s.surfaces[0];
    assert_eq!(nauvis.title, "Nauvis");
    close(nauvis.power_used, 60_000.0);
    assert_eq!(nauvis.buildings[0].title, "Pole");
    let row = &nauvis.machines[0];
    assert_eq!((row.count, row.mixed, row.modules.as_str(), row.beacons.as_str()), (4, true, "2xS3", "8:2xS3"));
    close(row.max_rate, 14.0 / 3.2 * 1.5);
    close(row.rate, 12.0 / 3.2 * 1.5 / 2.0);
    close(row.working, 15.0 / 40.0);
    assert_eq!(row.reason.as_deref(), Some("Full output"));
    let deficit = |item: &str| nauvis.flows.iter().find(|f| f.item == item).unwrap().deficit;
    assert!(deficit("iron-plate"));
    assert!(!deficit("gear"), "a difference of 1 per minute is not a deficit");
    let text = save::render(&db, "test", &stats, 1);
    assert!(text.contains("=== Nauvis ===") && text.contains("... and 1 more"));
    let russian = i18n::with(Lang::Ru, || save::summary(&db.localized(Lang::Ru), &stats));
    assert_eq!((s.bonuses[0].title.as_str(), russian.bonuses[0].title.as_str()), ("Mining", "Добыча"));
    assert_eq!(russian.surfaces[0].machines[0].machine_title, "Электрическая печь");
}

#[test]
fn empty_lua_tables_are_lists() {
    let stats = save::parse(json!({"tick": 0, "samples": 10, "groups": {}, "surfaces": {}}), "").unwrap();
    assert!(stats.groups.is_empty() && stats.surfaces.is_empty());
    assert!(save::parse(json!({"tick": 0}), "").is_err());
}
