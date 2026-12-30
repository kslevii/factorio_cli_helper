use crate::i18n::{self, Lang, tr};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// The game has no items for them. One unit is a megajoule, so a rate per second is a power in megawatts.
pub const ELECTRICITY: &str = "electricity";
pub const HEAT: &str = "heat";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Db {
    pub game_version: String,
    // No serde default on purpose, like in `translations`.
    pub space_age: bool,
    pub items: BTreeMap<String, Item>,
    pub recipes: BTreeMap<String, Recipe>,
    pub machines: BTreeMap<String, Machine>,
    pub modules: BTreeMap<String, Module>,
    pub beacons: BTreeMap<String, Beacon>,
    pub belts: BTreeMap<String, Belt>,
    // No serde default on purpose, like in `translations`.
    pub inserters: BTreeMap<String, Inserter>,
    pub qualities: BTreeMap<String, Quality>,
    // No serde default on purpose, like in `translations`.
    pub groups: BTreeMap<String, Group>,
    // No serde default on purpose: an old cache must be rejected, not loaded without titles.
    pub translations: BTreeMap<Lang, Titles>,
}

pub type Titles = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Item {
    pub title: String,
    pub fluid: bool,
    pub fuel_value: f64,
    pub fuel_categories: Vec<String>,
    pub fuel_emissions: f64,
    pub power: bool,
    pub group: String,
    pub subgroup: String,
    pub order: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Group {
    pub title: String,
    pub order: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RecipeKind {
    #[default]
    Craft,
    Mining,
    Pump,
    Power,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Recipe {
    pub title: String,
    pub kind: RecipeKind,
    pub categories: Vec<String>,
    pub time: f64,
    pub inputs: Vec<Ingredient>,
    pub outputs: Vec<Product>,
    pub allow_productivity: bool,
    pub allow_speed: bool,
    pub allow_consumption: bool,
    pub max_productivity: f64,
    pub emissions: f64,
    pub group: String,
    pub subgroup: String,
    pub order: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Ingredient {
    pub item: String,
    pub amount: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Product {
    pub item: String,
    pub amount: f64,
    pub bonus_amount: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum Energy {
    Electric { drain: f64 },
    Burner { categories: Vec<String>, effectivity: f64 },
    #[default]
    None,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Machine {
    pub title: String,
    pub speed: f64,
    pub categories: Vec<String>,
    pub module_slots: u32,
    pub power: f64,
    pub pollution: f64,
    pub energy: Energy,
    pub allowed_effects: Vec<String>,
    pub base_effect: Effect,
    pub uses_modules: bool,
    pub uses_beacons: bool,
    pub quality_speed: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub speed: f64,
    pub productivity: f64,
    pub consumption: f64,
    pub pollution: f64,
    pub quality: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Module {
    pub title: String,
    pub category: String,
    pub tier: u32,
    pub effect: Effect,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Beacon {
    pub title: String,
    pub module_slots: u32,
    pub power: f64,
    pub effectivity: f64,
    pub effectivity_per_level: f64,
    pub profile: Vec<f64>,
    pub count_same_type: bool,
    pub allowed_effects: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Belt {
    pub title: String,
    pub speed: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Inserter {
    pub title: String,
    pub swing: f64,
    pub hand: u32,
    pub max_hand: u32,
    pub bulk: bool,
    pub belt_stack: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Quality {
    pub title: String,
    pub level: u32,
    pub module_multiplier: f64,
    pub beacon_power_multiplier: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Item,
    Recipe,
    Machine,
    Module,
    Belt,
    Inserter,
}

impl Kind {
    fn table(self) -> &'static str {
        match self {
            Kind::Item => "items",
            Kind::Recipe => "recipes",
            Kind::Machine => "machines",
            Kind::Module => "modules",
            Kind::Belt => "belts",
            Kind::Inserter => "inserters",
        }
    }
}

const CRAFTERS: [&str; 3] = ["assembling-machine", "furnace", "rocket-silo"];
// For these items the simplest recipe is available only on another planet.
const USUAL_RECIPE: [(&str, &str); 2] =
    [("heavy-oil", "advanced-oil-processing"), ("nutrients", "nutrients-from-bioflux")];
const EFFECTS: [&str; 5] = ["speed", "productivity", "consumption", "pollution", "quality"];

impl Db {
    pub fn from_dump(dump: &Value, locales: &[(Lang, PathBuf)], version: &str) -> Result<Db> {
        let mut all = BTreeMap::new();
        for (lang, dir) in locales {
            all.insert(*lang, i18n::with(*lang, || Db::read_dump(dump, dir, version))?);
        }
        let mut db = all.remove(&Lang::En).context("no folder with English titles")?;
        for (lang, mut other) in all {
            let titles = db.translations.entry(lang).or_default();
            for (table, name, title) in other.titles() {
                titles.entry(table.into()).or_default().insert(name.clone(), title.clone());
            }
        }
        Ok(db)
    }

    fn read_dump(dump: &Value, locale_dir: &Path, version: &str) -> Result<Db> {
        if !dump["recipe"].is_object() {
            bail!("the dump has no recipes: this is not data-raw-dump.json");
        }
        let names = Names::load(locale_dir)?;
        let mut db = Db { game_version: version.into(), ..Default::default() };
        db.read_items(dump, &names);
        db.read_qualities(dump, &names);
        db.read_recipes(dump, &names);
        db.read_machines(dump, &names);
        db.read_mining(dump, &names);
        db.read_pumps(dump, &names);
        db.read_power(dump, &names);
        db.read_modules_and_beacons(dump, &names);
        for (name, p) in protos(dump, "transport-belt") {
            if !hidden(p) {
                // Tiles per tick, a tile holds 8 items on two lanes.
                let speed = num(&p["speed"], 0.0) * 480.0;
                db.belts.insert(name.clone(), Belt { title: names.entity(name), speed });
            }
        }
        db.read_inserters(dump, &names);
        db.read_menu(dump, &names);
        Ok(db)
    }

    fn read_inserters(&mut self, dump: &Value, names: &Names) {
        let research = |kind: &str| -> u32 {
            let effects = protos(dump, "technology").flat_map(|(_, p)| list(&p["effects"]));
            effects.filter(|e| e["type"] == kind).map(|e| num(&e["modifier"], 0.0) as u32).sum()
        };
        let (normal, bulk) = (research("inserter-stack-size-bonus"), research("bulk-inserter-capacity-bonus"));
        for (name, p) in protos(dump, "inserter") {
            let turn = num(&p["rotation_speed"], 0.0);
            if hidden(p) || turn <= 0.0 {
                continue;
            }
            let is_bulk = p["bulk"] == true;
            let own = 1 + num(&p["stack_size_bonus"], 0.0) as u32;
            self.inserters.insert(
                name.clone(),
                Inserter {
                    title: names.entity(name),
                    // Half a turn there and half a turn back. The engine skips the last tick of each, measured.
                    swing: 2.0 * ((0.5 / turn - 1e-9).ceil() - 1.0).max(1.0),
                    // The technology that unlocks bulk inserters gives them +1 as well.
                    hand: own + is_bulk as u32,
                    max_hand: own + if is_bulk { bulk.max(1) } else { normal },
                    bulk: is_bulk,
                    belt_stack: num(&p["max_belt_stack_size"], 1.0) as u32,
                },
            );
        }
    }

    fn read_items(&mut self, dump: &Value, names: &Names) {
        let Some(types) = dump.as_object() else { return };
        for (kind, group) in types {
            for (name, p) in group.as_object().into_iter().flatten() {
                let fluid = kind == "fluid";
                if !fluid && p.get("stack_size").is_none() || hidden(p) || p["parameter"] == true {
                    continue;
                }
                let mut fuel_categories = strings(&p["fuel_categories"]);
                if fuel_categories.is_empty() {
                    fuel_categories.extend(p["fuel_category"].as_str().map(String::from));
                }
                let title = if fluid { names.get("fluid", name) } else { names.get("item", name) };
                // Fluids have a fuel_value too, but only machines with a fluid energy source burn them.
                let fuel_value = if fluid { 0.0 } else { energy(&p["fuel_value"]) };
                let fuel_emissions = num(&p["fuel_emissions_multiplier"], 1.0);
                let item = Item { title, fluid, fuel_value, fuel_categories, fuel_emissions, ..Default::default() };
                self.items.insert(name.clone(), item);
            }
        }
    }

    fn read_menu(&mut self, dump: &Value, names: &Names) {
        let order = |kind: &str, name: &str| dump[kind][name]["order"].as_str().unwrap_or("").to_string();
        let place = |subgroup: &str, own: &str| -> Place {
            let group = dump["item-subgroup"][subgroup]["group"].as_str().unwrap_or("other");
            [order("item-group", group), group.into(), order("item-subgroup", subgroup), subgroup.into(), own.into()]
        };
        let power = |own: String| -> Place {
            [order("item-group", "production"), "production".into(), String::new(), "power".into(), own]
        };

        let mut items: BTreeMap<String, Place> = BTreeMap::new();
        for (kind, group) in dump.as_object().into_iter().flatten() {
            for (name, p) in group.as_object().into_iter().flatten() {
                let fluid = kind == "fluid";
                if self.items.get(name).is_none_or(|i| i.fluid != fluid) || !fluid && p.get("stack_size").is_none() {
                    continue;
                }
                let subgroup = p["subgroup"].as_str().unwrap_or(if fluid { "fluid" } else { "other" });
                items.insert(name.clone(), place(subgroup, p["order"].as_str().unwrap_or("")));
            }
        }
        for (name, item) in &self.items {
            let found = if item.power { Some(power(name.clone())) } else { items.get(before_colon(name)).cloned() };
            items.extend(found.map(|p| (name.clone(), p)));
        }

        let mut recipes: BTreeMap<String, Place> = BTreeMap::new();
        for (name, r) in &self.recipes {
            let main = items.get(&r.outputs[0].item).cloned().unwrap_or_else(|| {
                let hidden = &dump["item"][&r.outputs[0].item];
                place(hidden["subgroup"].as_str().unwrap_or("other"), hidden["order"].as_str().unwrap_or(""))
            });
            let found = match r.kind {
                RecipeKind::Mining | RecipeKind::Pump => main,
                RecipeKind::Power => {
                    let building = r.categories[0].trim_start_matches("power:");
                    power(items.get(building).map_or(String::new(), |p| p[2..].join(" ")))
                }
                RecipeKind::Craft => {
                    let p = &dump["recipe"][before_colon(name)];
                    let own = p["order"].as_str().unwrap_or(&main[4]).to_string();
                    let [a, b, c, d, _] = p["subgroup"].as_str().map_or(main, |s| place(s, ""));
                    [a, b, c, d, own]
                }
            };
            recipes.insert(name.clone(), found);
        }

        let groups: BTreeSet<(&String, &String)> = items.values().chain(recipes.values()).map(|p| (&p[0], &p[1])).collect();
        for (i, (_, name)) in groups.into_iter().enumerate() {
            self.groups.insert(name.clone(), Group { title: names.get("item-group", name), order: i as u32 });
        }
        for (i, (name, [_, group, _, subgroup, _])) in in_order(items).into_iter().enumerate() {
            if let Some(item) = self.items.get_mut(&name) {
                (item.group, item.subgroup, item.order) = (group, subgroup, i as u32);
            }
        }
        for (i, (name, [_, group, _, subgroup, _])) in in_order(recipes).into_iter().enumerate() {
            if let Some(recipe) = self.recipes.get_mut(&name) {
                (recipe.group, recipe.subgroup, recipe.order) = (group, subgroup, i as u32);
            }
        }
    }

    fn read_qualities(&mut self, dump: &Value, names: &Names) {
        for (name, p) in protos(dump, "quality") {
            if name == "quality-unknown" {
                continue;
            }
            let level = num(&p["level"], 0.0);
            let default = num(&p["default_multiplier"], 1.0 + 0.3 * level);
            self.qualities.insert(
                name.clone(),
                Quality {
                    title: names.get("quality", name),
                    level: level as u32,
                    module_multiplier: default,
                    beacon_power_multiplier: num(&p["beacon_power_usage_multiplier"], 1.0),
                },
            );
        }
        self.qualities.entry("normal".into()).or_insert_with(|| Quality {
            title: names.get("quality", "normal"),
            level: 0,
            module_multiplier: 1.0,
            beacon_power_multiplier: 1.0,
        });
    }

    fn read_recipes(&mut self, dump: &Value, names: &Names) {
        for (name, p) in protos(dump, "recipe") {
            let barrel = matches!(p["subgroup"].as_str(), Some("fill-barrel" | "empty-barrel"));
            if hidden(p) || p["parameter"] == true || barrel {
                continue;
            }
            let mut outputs: Vec<Product> = list(&p["results"]).filter_map(product).collect();
            if outputs.is_empty() {
                continue;
            }
            let main = p["main_product"].as_str().filter(|m| !m.is_empty()).unwrap_or(name);
            if let Some(i) = outputs.iter().position(|o| o.item == main) {
                outputs[..=i].rotate_right(1);
            }
            let inputs = list(&p["ingredients"])
                .filter_map(|i| {
                    Some(Ingredient { item: i["name"].as_str()?.into(), amount: num(&i["amount"], 0.0) })
                })
                .collect();
            let mut categories = strings(&p["categories"]);
            if categories.is_empty() {
                categories.push(p["category"].as_str().unwrap_or("crafting").into());
                categories.extend(strings(&p["additional_categories"]));
            }
            self.recipes.insert(
                name.clone(),
                Recipe {
                    title: names.get("recipe", name),
                    kind: RecipeKind::Craft,
                    categories,
                    time: num(&p["energy_required"], 0.5),
                    inputs,
                    outputs,
                    allow_productivity: p["allow_productivity"].as_bool().unwrap_or(false),
                    allow_speed: p["allow_speed"].as_bool().unwrap_or(true),
                    allow_consumption: p["allow_consumption"].as_bool().unwrap_or(true),
                    max_productivity: num(&p["maximum_productivity"], 3.0),
                    emissions: num(&p["emissions_multiplier"], 1.0),
                    ..Default::default()
                },
            );
        }
    }

    fn read_machines(&mut self, dump: &Value, names: &Names) {
        for kind in CRAFTERS {
            for (name, p) in protos(dump, kind) {
                if hidden(p) {
                    continue;
                }
                let quality_speed = protos(dump, "quality")
                    .filter(|(q, _)| self.qualities.contains_key(*q))
                    .map(|(q, proto)| {
                        let common = num(&proto["default_multiplier"], 1.0 + 0.3 * num(&proto["level"], 0.0));
                        let speed = num(&proto["crafting_machine_speed_multiplier"], common);
                        (q.clone(), num(&p["crafting_speed_quality_multiplier"][q.as_str()], speed))
                    })
                    .collect();
                let mut m = machine(p, names.entity(name));
                m.speed = num(&p["crafting_speed"], 1.0);
                m.categories = strings(&p["crafting_categories"]);
                m.quality_speed = quality_speed;
                self.machines.insert(name.clone(), m);
            }
        }
    }

    fn read_mining(&mut self, dump: &Value, names: &Names) {
        for (name, p) in protos(dump, "mining-drill") {
            if hidden(p) {
                continue;
            }
            let mut m = machine(p, names.entity(name));
            m.speed = num(&p["mining_speed"], 1.0);
            for c in strings(&p["resource_categories"]) {
                if p.get("input_fluid_box").is_some() {
                    m.categories.push(format!("mining:{c}:fluid"));
                }
                m.categories.push(format!("mining:{c}"));
            }
            if p.get("allowed_effects").is_none() {
                m.allowed_effects = EFFECTS.map(String::from).to_vec();
            }
            // Without an explicit drain the game uses 1/30 of the power for crafting machines and 0 for drills.
            if let Energy::Electric { drain } = &mut m.energy {
                *drain = energy(&p["energy_source"]["drain"]);
            }
            self.machines.insert(name.clone(), m);
        }
        for (name, p) in protos(dump, "resource") {
            let minable = &p["minable"];
            if hidden(p) || !minable.is_object() {
                continue;
            }
            let mut outputs: Vec<Product> = list(&minable["results"]).filter_map(product).collect();
            if let (true, Some(item)) = (outputs.is_empty(), minable["result"].as_str()) {
                let amount = num(&minable["count"], 1.0);
                outputs.push(Product { item: item.into(), amount, bonus_amount: amount });
            }
            if outputs.is_empty() {
                continue;
            }
            let mut category = format!("mining:{}", p["category"].as_str().unwrap_or("basic-solid"));
            let mut inputs = vec![];
            if let Some(fluid) = minable["required_fluid"].as_str() {
                category += ":fluid";
                // Measured on engine 2.1.28: with fluid_amount = 10 one ore takes 1 unit.
                inputs.push(Ingredient { item: fluid.into(), amount: num(&minable["fluid_amount"], 0.0) / 10.0 });
            }
            self.recipes.insert(
                format!("mine:{name}"),
                Recipe {
                    title: tr!("Mining: {resource}", resource = names.entity(name)),
                    kind: RecipeKind::Mining,
                    categories: vec![category],
                    time: num(&minable["mining_time"], 1.0),
                    inputs,
                    outputs,
                    allow_productivity: true,
                    allow_speed: true,
                    allow_consumption: true,
                    max_productivity: 1e6,
                    emissions: 1.0,
                    ..Default::default()
                },
            );
        }
    }

    fn read_pumps(&mut self, dump: &Value, names: &Names) {
        for (name, p) in protos(dump, "offshore-pump") {
            if hidden(p) {
                continue;
            }
            let mut m = machine(p, names.entity(name));
            m.speed = num(&p["pumping_speed"], 20.0) * 60.0;
            m.categories = vec!["offshore-pump".into()];
            m.module_slots = 0;
            m.uses_modules = false;
            m.uses_beacons = false;
            self.machines.insert(name.clone(), m);
        }
        let fluids: BTreeSet<&str> = protos(dump, "tile").filter_map(|(_, t)| t["fluid"].as_str()).collect();
        for fluid in fluids {
            self.recipes.insert(
                format!("pump:{fluid}"),
                Recipe {
                    title: tr!("Pump: {fluid}", fluid = names.get("fluid", fluid)),
                    kind: RecipeKind::Pump,
                    categories: vec!["offshore-pump".into()],
                    time: 1.0,
                    inputs: vec![],
                    outputs: vec![Product { item: fluid.into(), amount: 1.0, bonus_amount: 0.0 }],
                    ..Default::default()
                },
            );
        }
    }

    fn read_power(&mut self, dump: &Value, names: &Names) {
        let heat = |fluid: &str| {
            let p = &dump["fluid"][fluid];
            (p["heat_capacity"].as_str().map_or(1e3, |_| energy(&p["heat_capacity"])), num(&p["default_temperature"], 15.0))
        };
        let boilers: Vec<(&String, &Value, &str, &str, f64)> = protos(dump, "boiler")
            .filter(|(_, p)| !hidden(p) && p["mode"] == "output-to-separate-pipe")
            .filter_map(|(name, p)| {
                let (cold, hot) = (p["fluid_box"]["filter"].as_str()?, p["output_fluid_box"]["filter"].as_str()?);
                Some((name, p, cold, hot, p["target_temperature"].as_f64()?))
            })
            .collect();

        // Engines need steam from boilers and turbines from heat exchangers. The coldest one keeps the name of the fluid.
        let mut steam: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
        for (.., hot, t) in &boilers {
            steam.entry(hot).or_default().push(*t);
        }
        for (fluid, all) in &mut steam {
            all.sort_by(f64::total_cmp);
            all.dedup();
            for t in &all[1..] {
                let item = self.items.get(*fluid).cloned().unwrap_or_default();
                self.items.insert(format!("{fluid}:{t}"), Item { title: format!("{} {t}°C", item.title), ..item });
            }
        }
        let steam_at = |fluid: &str, t: f64| if steam[fluid][0] == t { fluid.to_string() } else { format!("{fluid}:{t}") };

        let mut hotter = vec![];
        for (name, r) in &self.recipes {
            for p in list(&dump["recipe"][name.as_str()]["results"]) {
                let (Some(fluid), Some(t)) = (p["name"].as_str(), p["temperature"].as_f64()) else { continue };
                if steam.get(fluid).is_some_and(|all| all[1..].contains(&t)) {
                    let mut r = Recipe { title: format!("{}, {t}°C", r.title), ..r.clone() };
                    r.outputs.iter_mut().filter(|o| o.item == fluid).for_each(|o| o.item = steam_at(fluid, t));
                    hotter.push((format!("{name}:{t}"), r));
                }
            }
        }
        self.recipes.extend(hotter);

        for &(name, p, cold, hot, t) in &boilers {
            let ((capacity, start), (steam_capacity, _)) = (heat(cold), heat(hot));
            let power = energy(&p["energy_consumption"]);
            let used = power / ((t - start) * capacity);
            let mut inputs = vec![(cold.to_string(), used)];
            if p["energy_source"]["type"] == "heat" {
                inputs.push((HEAT.into(), power / 1e6));
            }
            let title = self.add_power_machine(name, p, names, true);
            self.add_power_recipe(name, name, &title, 1.0, inputs, vec![(steam_at(hot, t), used * capacity / steam_capacity)]);
        }
        for (name, p) in protos(dump, "generator") {
            let found = p["fluid_box"]["filter"].as_str().and_then(|f| steam.get_key_value(f));
            let Some((fluid, all)) = found.filter(|_| !hidden(p) && p["burns_fluid"] != true) else { continue };
            let limit = num(&p["maximum_temperature"], 0.0);
            let t = all.iter().copied().rev().find(|t| *t <= limit).unwrap_or(all[0]);
            let (capacity, start) = heat(fluid);
            let used = num(&p["fluid_usage_per_tick"], 0.0) * 60.0;
            let watts = used * (t.min(limit) - start) * capacity * num(&p["effectivity"], 1.0);
            let title = self.add_power_machine(name, p, names, false);
            let outputs = vec![(ELECTRICITY.into(), watts / 1e6)];
            self.add_power_recipe(name, name, &title, 1.0, vec![(steam_at(fluid, t), used)], outputs);
        }
        let burnt = |item: &str| {
            dump.as_object().into_iter().flat_map(|kinds| kinds.values()).find_map(|kind| kind[item]["burnt_result"].as_str())
        };
        for (name, p) in protos(dump, "reactor") {
            if hidden(p) {
                continue;
            }
            let megawatts = energy(&p["consumption"]) / 1e6;
            let (mut time, mut inputs, mut left) = (1.0, vec![], vec![]);
            // A cell that leaves a burnt one is an ingredient and not a fuel, so both ends of its chain can be calculated.
            let categories = strings(&p["energy_source"]["fuel_categories"]);
            let mut cells = self.items.iter().filter(|(_, i)| i.fuel_categories.iter().any(|c| categories.contains(c)));
            if let Some((cell, value, result)) = cells.find_map(|(n, i)| Some((n.clone(), i.fuel_value, burnt(n)?))) {
                time = value * num(&p["energy_source"]["effectivity"], 1.0) / 1e6 / megawatts;
                inputs.push((cell, 1.0));
                left.push((result.to_string(), 1.0));
            }
            let title = self.add_power_machine(name, p, names, inputs.is_empty());
            let bonus = num(&p["neighbour_bonus"], 1.0);
            // Four neighbours leave no free side for the inserters.
            for n in 0..=if bonus > 0.0 { 3 } else { 0 } {
                let (recipe, title) = match n {
                    0 => (name.clone(), title.clone()),
                    1 => (format!("{name}:{n}"), tr!("{reactor}, {n} neighbour", reactor = title, n = n)),
                    _ => (format!("{name}:{n}"), tr!("{reactor}, {n} neighbours", reactor = title, n = n)),
                };
                let mut outputs = vec![(HEAT.to_string(), megawatts * time * (1.0 + n as f64 * bonus))];
                outputs.extend(left.clone());
                self.add_power_recipe(name, &recipe, &title, time, inputs.clone(), outputs);
            }
        }
    }

    fn add_power_machine(&mut self, name: &str, p: &Value, names: &Names, burns_fuel: bool) -> String {
        let mut m = machine(p, names.entity(name));
        if !burns_fuel {
            (m.energy, m.power) = (Energy::None, 0.0);
        }
        m.speed = 1.0;
        m.categories = vec![format!("power:{name}")];
        m.uses_modules = false;
        m.uses_beacons = false;
        // Measured on engine 2.1.28: quality changes the power of these buildings, not only the speed.
        m.quality_speed = self.qualities.iter().map(|(q, x)| (q.clone(), x.module_multiplier)).collect();
        let title = m.title.clone();
        self.machines.insert(name.into(), m);
        title
    }

    fn add_power_recipe(
        &mut self,
        building: &str,
        name: &str,
        title: &str,
        time: f64,
        inputs: Vec<(String, f64)>,
        outputs: Vec<(String, f64)>,
    ) {
        for (item, title) in [(ELECTRICITY, tr!("Electricity")), (HEAT, tr!("Heat"))] {
            if inputs.iter().chain(&outputs).any(|(name, _)| name == item) {
                self.items.insert(item.into(), Item { title, power: true, ..Default::default() });
            }
        }
        self.recipes.insert(
            format!("power:{name}"),
            Recipe {
                title: format!("{title}: {}", self.title(&outputs[0].0)),
                kind: RecipeKind::Power,
                categories: vec![format!("power:{building}")],
                time,
                inputs: inputs.into_iter().map(|(item, amount)| Ingredient { item, amount }).collect(),
                outputs: outputs.into_iter().map(|(item, amount)| Product { item, amount, bonus_amount: 0.0 }).collect(),
                emissions: 1.0,
                ..Default::default()
            },
        );
    }

    fn read_modules_and_beacons(&mut self, dump: &Value, names: &Names) {
        for (name, p) in protos(dump, "module") {
            if hidden(p) {
                continue;
            }
            self.modules.insert(
                name.clone(),
                Module {
                    title: names.get("item", name),
                    category: p["category"].as_str().unwrap_or_default().into(),
                    tier: num(&p["tier"], 1.0) as u32,
                    effect: effect(&p["effect"]),
                },
            );
        }
        for (name, p) in protos(dump, "beacon") {
            if hidden(p) {
                continue;
            }
            let mut profile: Vec<f64> = list(&p["profile"]).filter_map(Value::as_f64).collect();
            if profile.is_empty() {
                profile.push(1.0);
            }
            self.beacons.insert(
                name.clone(),
                Beacon {
                    title: names.entity(name),
                    module_slots: num(&p["module_slots"], 0.0) as u32,
                    power: energy(&p["energy_usage"]),
                    effectivity: num(&p["distribution_effectivity"], 1.0),
                    effectivity_per_level: num(&p["distribution_effectivity_bonus_per_quality_level"], 0.0),
                    profile,
                    count_same_type: p["beacon_counter"] == "same_type",
                    allowed_effects: strings(&p["allowed_effects"]),
                },
            );
        }
    }

    fn titles(&mut self) -> Vec<(&'static str, &String, &mut String)> {
        let mut all = vec![];
        all.extend(self.items.iter_mut().map(|(name, x)| ("items", name, &mut x.title)));
        all.extend(self.recipes.iter_mut().map(|(name, x)| ("recipes", name, &mut x.title)));
        all.extend(self.machines.iter_mut().map(|(name, x)| ("machines", name, &mut x.title)));
        all.extend(self.modules.iter_mut().map(|(name, x)| ("modules", name, &mut x.title)));
        all.extend(self.beacons.iter_mut().map(|(name, x)| ("beacons", name, &mut x.title)));
        all.extend(self.belts.iter_mut().map(|(name, x)| ("belts", name, &mut x.title)));
        all.extend(self.inserters.iter_mut().map(|(name, x)| ("inserters", name, &mut x.title)));
        all.extend(self.qualities.iter_mut().map(|(name, x)| ("qualities", name, &mut x.title)));
        all.extend(self.groups.iter_mut().map(|(name, x)| ("groups", name, &mut x.title)));
        all
    }

    pub fn localized(&self, lang: Lang) -> Db {
        let mut db = self.clone();
        let titles = std::mem::take(&mut db.translations).remove(&lang).unwrap_or_default();
        for (table, name, title) in db.titles() {
            if let Some(translated) = titles.get(table).and_then(|t| t.get(name)) {
                title.clone_from(translated);
            }
        }
        db
    }

    pub fn title(&self, name: &str) -> String {
        self.items
            .get(name)
            .map(|x| &x.title)
            .or_else(|| self.recipes.get(name).map(|x| &x.title))
            .or_else(|| self.machines.get(name).map(|x| &x.title))
            .or_else(|| self.modules.get(name).map(|x| &x.title))
            .or_else(|| self.belts.get(name).map(|x| &x.title))
            .or_else(|| self.beacons.get(name).map(|x| &x.title))
            .cloned()
            .unwrap_or_else(|| name.to_string())
    }

    pub fn search(&self, kind: Kind, query: &str) -> Vec<String> {
        let all: Vec<(&str, &str)> = match kind {
            Kind::Item => {
                let used: BTreeSet<&str> = self
                    .recipes
                    .values()
                    .flat_map(|r| {
                        let outputs = r.outputs.iter().map(|x| x.item.as_str());
                        outputs.chain(r.inputs.iter().map(|x| x.item.as_str()))
                    })
                    .collect();
                self.items
                    .iter()
                    .filter(|(name, _)| used.contains(name.as_str()))
                    .map(|(name, x)| (name.as_str(), x.title.as_str()))
                    .collect()
            }
            Kind::Recipe => self.recipes.iter().map(|(n, x)| (n.as_str(), x.title.as_str())).collect(),
            Kind::Machine => self.machines.iter().map(|(n, x)| (n.as_str(), x.title.as_str())).collect(),
            Kind::Module => self.modules.iter().map(|(n, x)| (n.as_str(), x.title.as_str())).collect(),
            Kind::Belt => self.belts.iter().map(|(n, x)| (n.as_str(), x.title.as_str())).collect(),
            Kind::Inserter => self.inserters.iter().map(|(n, x)| (n.as_str(), x.title.as_str())).collect(),
        };
        let others: Vec<_> = self.translations.values().filter_map(|t| t.get(kind.table())).collect();
        let query = normalize(query);
        let stems: Vec<String> = query.split_whitespace().map(stem).collect();
        let mut found: Vec<(u8, usize, &str)> = all
            .into_iter()
            .filter_map(|(name, title)| {
                let title = normalize(title);
                let length = title.chars().count();
                let others = others.iter().filter_map(|t| t.get(name)).map(|t| normalize(t));
                let texts = [(normalize(name), length), (title, length)];
                let texts = texts.into_iter().chain(others.map(|t| (t.clone(), t.chars().count())));
                let (score, length) = texts.filter_map(|(t, n)| Some((score(&t, &query, &stems)?, n))).min()?;
                Some((score, length, name))
            })
            .collect();
        found.sort();
        found.into_iter().map(|(_, _, name)| name.to_string()).collect()
    }

    pub fn recipes_for(&self, item: &str) -> Vec<String> {
        let mut found: Vec<(&String, &Recipe)> = self.makers(item).collect();
        found.sort_by_cached_key(|(name, r)| {
            let rank = match r.kind {
                _ if *name == item || USUAL_RECIPE.contains(&(item, name.as_str())) => 0,
                RecipeKind::Mining => 1,
                // Oceans of heavy oil and ammonia exist only on some planets.
                RecipeKind::Pump if item == "water" => 2,
                RecipeKind::Power => 3,
                RecipeKind::Craft => 4,
                RecipeKind::Pump => 5,
            };
            let place = if r.kind == RecipeKind::Power { r.order } else { 0 };
            let missing = r.inputs.iter().filter(|i| !self.is_made(&i.item)).count();
            let byproduct = r.outputs[0].item != item;
            let cost = r.inputs.iter().map(|i| i.amount).sum::<f64>() / r.net(item);
            let sizes = (r.outputs.len(), r.inputs.len());
            (self.needs_itself(r, item), rank, place, missing, byproduct, sizes, (cost * 1e6) as u64, name.to_string())
        });
        found.into_iter().map(|(name, _)| name.clone()).collect()
    }

    fn makers<'a>(&'a self, item: &'a str) -> impl Iterator<Item = (&'a String, &'a Recipe)> {
        // Nobody builds a reactor for the sake of its used cells.
        let waste = move |r: &Recipe| r.kind == RecipeKind::Power && r.outputs[0].item != item;
        self.recipes.iter().filter(move |(_, r)| r.net(item) > 0.0 && !waste(r))
    }

    fn is_made(&self, item: &str) -> bool {
        self.makers(item).next().is_some()
    }

    fn needs_itself(&self, recipe: &Recipe, item: &str) -> bool {
        recipe.inputs.iter().filter(|i| i.item != item).any(|input| {
            let mut makers = self.makers(&input.item).peekable();
            makers.peek().is_some() && makers.all(|(_, r)| r.inputs.iter().any(|i| i.item == item))
        })
    }

    pub fn machines_for(&self, recipe: &str) -> Vec<String> {
        let Some(recipe) = self.recipes.get(recipe) else { return vec![] };
        let mut found: Vec<(&String, &Machine)> = self
            .machines
            .iter()
            .filter(|(_, m)| m.categories.iter().any(|c| recipe.categories.contains(c)))
            .collect();
        found.sort_by(|a, b| a.1.speed.total_cmp(&b.1.speed).then(a.0.cmp(b.0)));
        found.into_iter().map(|(name, _)| name.clone()).collect()
    }
}

impl Recipe {
    fn net(&self, item: &str) -> f64 {
        let made: f64 = self.outputs.iter().filter(|o| o.item == item).map(|o| o.amount).sum();
        let used: f64 = self.inputs.iter().filter(|i| i.item == item).map(|i| i.amount).sum();
        made - used
    }
}

struct Names(BTreeMap<String, BTreeMap<String, String>>);

impl Names {
    fn load(dir: &Path) -> Result<Names> {
        let mut all = BTreeMap::new();
        for kind in ["item", "fluid", "recipe", "entity", "quality", "item-group"] {
            let path = dir.join(format!("{kind}-locale.json"));
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let json: Value = serde_json::from_str(&text).with_context(|| format!("cannot parse {}", path.display()))?;
            let map = json["names"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                .collect();
            all.insert(kind.to_string(), map);
        }
        Ok(Names(all))
    }

    fn get(&self, kind: &str, name: &str) -> String {
        self.0.get(kind).and_then(|m| m.get(name)).cloned().unwrap_or_else(|| name.to_string())
    }

    fn entity(&self, name: &str) -> String {
        self.get("entity", name)
    }
}

type Place = [String; 5];

fn in_order(places: BTreeMap<String, Place>) -> Vec<(String, Place)> {
    let mut all: Vec<(String, Place)> = places.into_iter().collect();
    all.sort_by(|a, b| a.1.cmp(&b.1));
    all
}

fn before_colon(name: &str) -> &str {
    name.split_once(':').map_or(name, |(base, _)| base)
}

fn protos<'a>(dump: &'a Value, kind: &str) -> impl Iterator<Item = (&'a String, &'a Value)> {
    dump[kind].as_object().into_iter().flatten()
}

fn hidden(p: &Value) -> bool {
    p["hidden"] == true
}

// Empty Lua tables arrive as `{}`.
fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn strings(v: &Value) -> Vec<String> {
    list(v).filter_map(|x| x.as_str().map(String::from)).collect()
}

fn num(v: &Value, default: f64) -> f64 {
    v.as_f64().unwrap_or(default)
}

fn energy(v: &Value) -> f64 {
    let Some(text) = v.as_str() else { return 0.0 };
    let digits = text.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let mut unit = text[digits.len()..].chars();
    let scale = match (unit.next(), unit.next()) {
        (Some('k' | 'K'), Some(_)) => 1e3,
        (Some('M'), Some(_)) => 1e6,
        (Some('G'), Some(_)) => 1e9,
        (Some('T'), Some(_)) => 1e12,
        (Some('P'), Some(_)) => 1e15,
        _ => 1.0,
    };
    digits.trim().parse::<f64>().unwrap_or(0.0) * scale
}

fn effect(v: &Value) -> Effect {
    // Factorio 1.1 nests the values: speed = {bonus = 0.2}.
    let get = |k: &str| v[k].as_f64().or_else(|| v[k]["bonus"].as_f64()).unwrap_or(0.0);
    Effect {
        speed: get("speed"),
        productivity: get("productivity"),
        consumption: get("consumption"),
        pollution: get("pollution"),
        quality: get("quality"),
    }
}

fn product(p: &Value) -> Option<Product> {
    let amount = p["amount"]
        .as_f64()
        .unwrap_or_else(|| (num(&p["amount_min"], 0.0) + num(&p["amount_max"], num(&p["amount_min"], 0.0))) / 2.0);
    let shared = &p["shared_probability"];
    let chance = if shared.is_object() {
        num(&shared["max"], 1.0) - num(&shared["min"], 0.0)
    } else {
        num(&p["independent_probability"], num(&p["probability"], 1.0))
    };
    let extra = num(&p["extra_count_fraction"], 0.0);
    let ignored = num(&p["ignored_by_productivity"], num(&p["ignored_by_stats"], 0.0));
    Some(Product {
        item: p["name"].as_str()?.into(),
        amount: chance * (amount + extra),
        bonus_amount: chance * ((amount - ignored).max(0.0) + extra),
    })
}

fn machine(p: &Value, title: String) -> Machine {
    let power = energy(["energy_usage", "energy_consumption", "consumption"].iter().find_map(|k| p.get(k)).unwrap_or(&Value::Null));
    let source = &p["energy_source"];
    let energy_kind = match source["type"].as_str() {
        Some("electric") => Energy::Electric {
            drain: if source.get("drain").is_some() { energy(&source["drain"]) } else { power / 30.0 },
        },
        Some("burner") => {
            let mut categories = strings(&source["fuel_categories"]);
            if categories.is_empty() {
                categories.push(source["fuel_category"].as_str().unwrap_or("chemical").into());
            }
            Energy::Burner { categories, effectivity: num(&source["effectivity"], 1.0) }
        }
        _ => Energy::None,
    };
    let receiver = &p["effect_receiver"];
    Machine {
        title,
        module_slots: num(&p["module_slots"], 0.0) as u32,
        power: if energy_kind == Energy::None { 0.0 } else { power },
        pollution: num(&source["emissions_per_minute"]["pollution"], 0.0),
        energy: energy_kind,
        allowed_effects: strings(&p["allowed_effects"]),
        base_effect: effect(&receiver["base_effect"]),
        uses_modules: receiver["uses_module_effects"].as_bool().unwrap_or(true),
        uses_beacons: receiver["uses_beacon_effects"].as_bool().unwrap_or(true),
        ..Default::default()
    }
}

fn normalize(text: &str) -> String {
    let lower = text.to_lowercase().replace('ё', "е");
    let spaced: String = lower.chars().map(|c| if c.is_alphanumeric() || c == ':' { c } else { ' ' }).collect();
    spaced
        .split_whitespace()
        .map(|w| if w.starts_with("пластин") { w.replacen("пластин", "плит", 1) } else { w.to_string() })
        .collect::<Vec<_>>()
        .join(" ")
}

fn stem(word: &str) -> String {
    let len = word.chars().count();
    let cut = match len {
        0..=3 => 0,
        4 | 5 => 1,
        _ => 2,
    };
    word.chars().take(len - cut).collect()
}

fn score(text: &str, query: &str, stems: &[String]) -> Option<u8> {
    if text == query {
        Some(0)
    } else if text.starts_with(query) {
        Some(1)
    } else if text.contains(query) {
        Some(2)
    } else if stems.iter().all(|s| text.split_whitespace().any(|w| w.starts_with(s.as_str()))) {
        Some(3)
    } else {
        None
    }
}
