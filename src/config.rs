use crate::calc::{self, BeaconSet, ModuleStack, Setup};
use crate::data::{Db, Inserter, Item, Kind, Recipe, RecipeKind};
use crate::i18n::tr;
use crate::inserter;
use crate::save::Bonuses;
use crate::workshop::Amount;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const ANY: &str = "*";

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    Second,
    Minute,
    Belt,
    Machine,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub space_age: bool,
    pub unit: Unit,
    pub furnace: String,
    pub assembler: String,
    pub drill: String,
    pub belt: String,
    pub belt_stack: u32,
    pub inserter: String,
    pub fuel: String,
    pub prefer: Vec<String>,
    pub factorio: Option<PathBuf>,
    pub modules: BTreeMap<String, String>,
    pub beacons: BTreeMap<String, String>,
    pub recipes: BTreeMap<String, String>,
    pub research: Bonuses,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            space_age: true,
            unit: Unit::Second,
            furnace: "steel-furnace".into(),
            assembler: "assembling-machine-2".into(),
            drill: "electric-mining-drill".into(),
            belt: "transport-belt".into(),
            belt_stack: 1,
            inserter: "inserter".into(),
            fuel: "coal".into(),
            prefer: vec![],
            factorio: None,
            modules: BTreeMap::new(),
            beacons: BTreeMap::new(),
            recipes: BTreeMap::new(),
            research: Bonuses::default(),
        }
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("FAC_HOME").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/fac")
    })
}

pub fn write_file(path: &std::path::Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| tr!("cannot create folder {path}", path = dir.display()))?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).with_context(|| tr!("cannot write {path}", path = tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| tr!("cannot write {path}", path = path.display()))
}

impl Config {
    pub fn path() -> PathBuf {
        home().join("config.toml")
    }

    pub fn load() -> Result<Config> {
        let path = Config::path();
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).with_context(|| tr!("error in {path}", path = path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e).with_context(|| tr!("cannot read {path}", path = path.display())),
        }
    }

    pub fn save(&self) -> Result<()> {
        write_file(&Config::path(), &toml::to_string_pretty(self)?)
    }

    pub fn belt_rate(&self, db: &Db) -> f64 {
        self.belt_speed(db) * self.stack_on_belt(db) as f64
    }

    pub fn belt_speed(&self, db: &Db) -> f64 {
        db.belts.get(&self.belt).map_or(15.0, |b| b.speed)
    }

    pub fn stack_on_belt(&self, db: &Db) -> u32 {
        if db.space_age { self.belt_stack.max(1) } else { 1 }
    }

    pub fn inserter_hand(&self, inserter: &Inserter) -> u32 {
        let bonus = if inserter.bulk { self.research.bulk_inserter } else { self.research.inserter };
        (inserter.hand - inserter.bulk as u32 + bonus).clamp(inserter.hand, inserter.max_hand)
    }

    pub fn default_amount(&self, item: &Item) -> Amount {
        match self.unit {
            Unit::Machine => Amount::Machines(1.0),
            _ if item.power => Amount::Megawatts(10.0),
            Unit::Minute if item.fluid => Amount::PerMinute(6000.0),
            Unit::Minute => Amount::PerMinute(60.0),
            _ if item.fluid => Amount::PerSecond(100.0),
            Unit::Second => Amount::PerSecond(1.0),
            Unit::Belt => Amount::Belts(1.0),
        }
    }

    pub fn recipe_for(&self, db: &Db, item: &str) -> Option<String> {
        let own = self.recipes.get(item).filter(|r| {
            db.recipes.get(*r).is_some_and(|r| r.outputs.iter().any(|o| o.item == item))
        });
        own.cloned().or_else(|| db.recipes_for(item).into_iter().next())
    }

    pub fn is_raw(&self, db: &Db, item: &str) -> bool {
        let kind = self.recipe_for(db, item).map(|r| db.recipes[&r].kind);
        matches!(kind, None | Some(RecipeKind::Mining | RecipeKind::Pump))
    }

    pub fn machine_for(&self, db: &Db, recipe: &str) -> Option<String> {
        let can = db.machines_for(recipe);
        let default = Config::default();
        self.prefer
            .iter()
            .chain([&self.furnace, &self.assembler, &self.drill])
            .chain([&default.furnace, &default.assembler, &default.drill])
            .find(|m| can.contains(m))
            .cloned()
            .or_else(|| can.into_iter().next())
    }

    pub fn default_setup(&self, db: &Db, recipe: &str, machine: &str) -> Setup {
        let pick = |map: &BTreeMap<String, String>| {
            map.get(machine).or_else(|| map.get(ANY)).cloned().unwrap_or_default()
        };
        let modules = parse_modules(db, &pick(&self.modules), u32::MAX).unwrap_or_default();
        let beacons = match db.machines.get(machine) {
            Some(m) if m.uses_beacons => parse_beacons(db, &pick(&self.beacons)).unwrap_or_default(),
            _ => vec![],
        };
        Setup {
            machine: machine.into(),
            quality: "normal".into(),
            modules: fit_modules(db, recipe, machine, &modules),
            beacons,
        }
    }

    pub fn research_productivity(&self, recipe_name: &str, recipe: &Recipe) -> f64 {
        match recipe.kind {
            RecipeKind::Mining => self.research.mining,
            // Only the expansion has research that raises the productivity of a recipe.
            RecipeKind::Craft if !self.space_age => 0.0,
            RecipeKind::Craft => self.research.recipes.get(recipe_name).copied().unwrap_or(0.0),
            RecipeKind::Pump | RecipeKind::Power => 0.0,
        }
    }

    pub fn problems(&self, db: &Db) -> Vec<String> {
        let mut out = vec![];
        for (key, name) in [("furnace", &self.furnace), ("assembler", &self.assembler), ("drill", &self.drill)] {
            if !db.machines.contains_key(name) {
                out.push(tr!("{key}: no machine \"{name}\"", key = key, name = name));
            }
        }
        // These settings may name expansion content on purpose, they work again once it is back.
        let (prefer, recipes) = if self.space_age { (&self.prefer[..], Some(&self.recipes)) } else { (&[][..], None) };
        for name in prefer {
            if !db.machines.contains_key(name) {
                out.push(tr!("{key}: no machine \"{name}\"", key = "prefer", name = name));
            }
        }
        if !db.belts.contains_key(&self.belt) {
            out.push(tr!("belt: no belt \"{name}\"", name = self.belt));
        }
        if !db.inserters.contains_key(&self.inserter) {
            out.push(tr!("inserter: no inserter \"{name}\"", name = self.inserter));
        }
        if !db.items.get(&self.fuel).is_some_and(|i| i.fuel_value > 0.0) {
            out.push(tr!("fuel: \"{name}\" is not a fuel", name = self.fuel));
        }
        for (machine, text) in &self.modules {
            if let Err(e) = parse_modules(db, text, u32::MAX) {
                out.push(format!("modules.{machine}: {e}"));
            }
        }
        for (machine, text) in &self.beacons {
            if let Err(e) = parse_beacons(db, text) {
                out.push(format!("beacons.{machine}: {e}"));
            }
        }
        for (item, recipe) in recipes.into_iter().flatten() {
            if !db.recipes.get(recipe).is_some_and(|r| r.outputs.iter().any(|o| &o.item == item)) {
                out.push(tr!("recipes.{item}: recipe \"{recipe}\" does not make this item", item = item, recipe = recipe));
            }
        }
        out
    }

    pub fn set(&mut self, db: &Db, key: &str, value: &str) -> Result<()> {
        let value = value.trim();
        let clear = value.is_empty() || value == "-";
        let (head, tail) = key.split_once('.').map_or((key, None), |(a, b)| (a, Some(b)));
        let default = Config::default();
        let machine_with = |category: &str, what: String| -> Result<String> {
            let name = find_one(db, Kind::Machine, value)?;
            if !db.machines[&name].categories.iter().any(|c| c.starts_with(category)) {
                bail!(tr!("\"{machine}\" does not fit: {what} is needed", machine = db.title(&name), what = what));
            }
            Ok(name)
        };
        let share = || -> Result<f64> {
            let n: f64 = value.trim_end_matches('%').trim().replace(',', ".").parse()
                .map_err(|_| anyhow!(tr!("a percentage is needed, for example 30%")))?;
            if !n.is_finite() || n < 0.0 {
                bail!(tr!("the percentage cannot be negative"));
            }
            Ok(n / 100.0)
        };
        match (head, tail) {
            ("space_age", None) => {
                self.space_age = match value.to_lowercase().as_str() {
                    "" | "-" | "on" | "yes" | "true" | "1" => true,
                    "off" | "no" | "false" | "0" => false,
                    _ => bail!(tr!("on or off is needed")),
                }
            }
            ("unit", None) => {
                self.unit = match value.to_lowercase().as_str() {
                    "" | "-" | "second" => Unit::Second,
                    "minute" => Unit::Minute,
                    "belt" => Unit::Belt,
                    "machine" => Unit::Machine,
                    _ => bail!(tr!("second, minute, belt or machine is needed")),
                }
            }
            ("furnace", None) if clear => self.furnace = default.furnace,
            ("furnace", None) => self.furnace = machine_with("smelting", tr!("a furnace"))?,
            ("assembler", None) if clear => self.assembler = default.assembler,
            ("assembler", None) => self.assembler = machine_with("crafting", tr!("an assembling machine"))?,
            ("drill", None) if clear => self.drill = default.drill,
            ("drill", None) => self.drill = machine_with("mining:", tr!("a mining drill"))?,
            ("belt", None) if clear => self.belt = default.belt,
            ("belt", None) => self.belt = find_one(db, Kind::Belt, value)?,
            ("belt_stack", None) if clear => self.belt_stack = 1,
            ("belt_stack", None) => match value.parse() {
                Ok(n @ 1..=4) => self.belt_stack = n,
                _ => bail!(tr!("the stack height must be from 1 to 4")),
            },
            ("inserter", None) if clear => self.inserter = default.inserter,
            ("inserter", None) => self.inserter = find_one(db, Kind::Inserter, value)?,
            ("inserter_hand", None) if clear => self.research.inserter = default.research.inserter,
            ("bulk_inserter_hand", None) if clear => self.research.bulk_inserter = default.research.bulk_inserter,
            ("inserter_hand" | "bulk_inserter_hand", None) => {
                let bulk = head == "bulk_inserter_hand";
                let plain = inserter::plain(db, bulk).with_context(|| tr!("no inserter \"{query}\"", query = head))?;
                let hand = value.parse().unwrap_or(0);
                if !(plain.hand..=plain.max_hand).contains(&hand) {
                    bail!(tr!("items in the hand must be from {min} to {max}", min = plain.hand, max = plain.max_hand));
                }
                let bonus = hand - plain.hand + bulk as u32;
                *(if bulk { &mut self.research.bulk_inserter } else { &mut self.research.inserter }) = bonus;
            }
            ("fuel", None) if clear => self.fuel = default.fuel,
            ("fuel", None) => {
                let name = find_one(db, Kind::Item, value)?;
                if db.items[&name].fuel_value <= 0.0 {
                    bail!(tr!("\"{item}\" is not a fuel", item = db.title(&name)));
                }
                self.fuel = name;
            }
            ("prefer", None) => {
                self.prefer = value
                    .split(',')
                    .filter(|_| !clear)
                    .map(|v| find_one(db, Kind::Machine, v.trim()))
                    .collect::<Result<_>>()?;
            }
            ("factorio", None) => self.factorio = (!clear).then(|| PathBuf::from(value)),
            ("modules" | "beacons", tail) => {
                let machine = match tail {
                    None | Some(ANY) => ANY.to_string(),
                    Some(m) => find_one(db, Kind::Machine, m)?,
                };
                if head == "modules" {
                    parse_modules(db, value, u32::MAX)?;
                } else {
                    parse_beacons(db, value)?;
                }
                let map = if head == "modules" { &mut self.modules } else { &mut self.beacons };
                if clear {
                    map.remove(&machine);
                } else {
                    map.insert(machine, value.to_string());
                }
            }
            ("recipe", Some(item)) => {
                let item = find_one(db, Kind::Item, item)?;
                if clear {
                    self.recipes.remove(&item);
                } else {
                    let recipe = recipe_of(db, &item, value)?;
                    self.recipes.insert(item, recipe);
                }
            }
            ("bonus", Some("mining")) => self.research.mining = if clear { 0.0 } else { share()? },
            ("bonus", Some(recipe)) => {
                let recipe = find_one(db, Kind::Recipe, recipe)?;
                if clear {
                    self.research.recipes.remove(&recipe);
                } else {
                    self.research.recipes.insert(recipe, share()?);
                }
            }
            _ => bail!(tr!(
                "no setting \"{key}\". Available: space_age, unit, furnace, assembler, drill, belt, belt_stack, inserter, inserter_hand, bulk_inserter_hand, fuel, prefer, factorio, modules[.machine], beacons[.machine], recipe.<item>, bonus.mining, bonus.<recipe>",
                key = key
            )),
        }
        Ok(())
    }
}

pub fn find_one(db: &Db, kind: Kind, query: &str) -> Result<String> {
    db.search(kind, query).into_iter().next().ok_or_else(|| {
        anyhow!(match kind {
            Kind::Item => tr!("no item \"{query}\"", query = query),
            Kind::Recipe => tr!("no recipe \"{query}\"", query = query),
            Kind::Machine => tr!("no machine \"{query}\"", query = query),
            Kind::Module => tr!("no module \"{query}\"", query = query),
            Kind::Belt => tr!("no belt \"{query}\"", query = query),
            Kind::Inserter => tr!("no inserter \"{query}\"", query = query),
        })
    })
}

pub fn recipe_of(db: &Db, item: &str, query: &str) -> Result<String> {
    let all = db.recipes_for(item);
    if all.iter().any(|r| r == query) {
        return Ok(query.to_string());
    }
    db.search(Kind::Recipe, query).into_iter().find(|r| all.contains(r)).ok_or_else(|| {
        let names: Vec<String> = all.iter().map(|r| format!("{r} ({})", db.title(r))).collect();
        anyhow!(tr!("recipe \"{query}\" does not make \"{item}\". Available: {list}", query = query, item = db.title(item), list = names.join(", ")))
    })
}

pub fn fit_modules(db: &Db, recipe: &str, machine: &str, modules: &[ModuleStack]) -> Vec<ModuleStack> {
    let (Some(r), Some(m)) = (db.recipes.get(recipe), db.machines.get(machine)) else { return vec![] };
    if !m.uses_modules {
        return vec![];
    }
    let mut left = m.module_slots;
    let mut out = vec![];
    for stack in modules {
        let count = stack.count.min(left);
        if count > 0 && calc::module_allowed(db, r, machine, &stack.name) {
            out.push(ModuleStack { count, ..stack.clone() });
            left -= count;
        }
    }
    out
}

fn split_count(text: &str) -> Result<(Option<u32>, &str)> {
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    if end == 0 {
        return Ok((None, text));
    }
    let count = text[..end].parse().map_err(|_| anyhow!(tr!("the number in \"{text}\" is too large", text = text)))?;
    Ok((Some(count), text[end..].trim_start_matches(['x', 'X', 'х', 'Х', '*', ' '])))
}

fn parse_quality(db: &Db, text: &str) -> Result<String> {
    let q = text.trim().to_lowercase();
    if db.qualities.contains_key(&q) {
        return Ok(q);
    }
    let found: Vec<&String> = db
        .qualities
        .iter()
        .filter(|(name, x)| !q.is_empty() && (name.starts_with(&q) || x.title.to_lowercase().starts_with(&q)))
        .map(|(name, _)| name)
        .collect();
    match found[..] {
        [one] => Ok(one.clone()),
        _ => bail!(tr!("no quality \"{text}\"", text = text)),
    }
}

fn parse_module(db: &Db, text: &str) -> Result<(String, String)> {
    let (name, quality) = text.split_once('@').map_or((text, None), |(a, b)| (a, Some(b)));
    let name = name.trim().to_lowercase();
    let quality = quality.map_or(Ok("normal".to_string()), |q| parse_quality(db, q))?;
    if db.modules.contains_key(&name) {
        return Ok((name, quality));
    }
    let mut chars = name.chars();
    let category = match chars.next() {
        Some('s' | 'с') => "speed",
        Some('p' | 'п') => "productivity",
        Some('e' | 'э') => "efficiency",
        Some('q' | 'к') => "quality",
        _ => "",
    };
    let tier: Option<u32> = chars.as_str().parse().ok();
    db.modules
        .iter()
        .find(|(_, m)| m.category == category && Some(m.tier) == tier)
        .map(|(n, _)| (n.clone(), quality))
        .ok_or_else(|| anyhow!(tr!("no module \"{text}\": s is speed, p productivity, e efficiency, q quality, plus the tier, for example p3", text = text)))
}

pub fn parse_modules(db: &Db, text: &str, slots: u32) -> Result<Vec<ModuleStack>> {
    let text = text.trim();
    if matches!(text, "" | "0" | "-") {
        return Ok(vec![]);
    }
    let mut left = slots;
    let mut out = vec![];
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (count, name) = split_count(part)?;
        let (name, quality) = parse_module(db, name)?;
        let count = count.unwrap_or(left);
        if count > left || (count == 0 && slots == 0) {
            bail!(tr!("\"{text}\" does not fit: the machine has {slots} module slots", text = text, slots = slots));
        }
        if slots != u32::MAX {
            left -= count;
        }
        if count > 0 {
            out.push(ModuleStack { name, quality, count });
        }
    }
    Ok(out)
}

pub fn parse_beacons(db: &Db, text: &str) -> Result<Vec<BeaconSet>> {
    let text = text.trim();
    if matches!(text, "" | "0" | "-") {
        return Ok(vec![]);
    }
    let (beacon, proto) = db.beacons.iter().next().with_context(|| tr!("the game data has no beacons"))?;
    let mut out = vec![];
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (count, rest) = split_count(part)?;
        let count = count.filter(|n| *n > 0).ok_or_else(|| anyhow!(tr!("how many beacons? For example 8s3")))?;
        let (quality, mods) = match rest.split_once(':') {
            Some((q, mods)) if q.trim().is_empty() => ("normal".to_string(), mods),
            Some((q, mods)) => (parse_quality(db, q.trim().trim_start_matches('@'))?, mods),
            None => ("normal".to_string(), rest),
        };
        let names: Vec<&str> = mods.split('+').map(str::trim).filter(|m| !m.is_empty()).collect();
        let mut modules = vec![];
        for name in &names {
            let (n, name) = split_count(name)?;
            let (name, q) = parse_module(db, name)?;
            if !calc::beacon_module_allowed(db, beacon, &name) {
                bail!(tr!("\"{module}\" cannot go into a beacon", module = db.title(&name)));
            }
            let n = n.unwrap_or(if names.len() == 1 { proto.module_slots } else { 1 });
            modules.push(ModuleStack { name, quality: q, count: n });
        }
        let used: u32 = modules.iter().map(|m| m.count).sum();
        if used == 0 {
            bail!(tr!("which modules go into the beacons? For example 8s3"));
        }
        if used > proto.module_slots {
            bail!(tr!("a beacon has {slots} module slots", slots = proto.module_slots));
        }
        out.push(BeaconSet { beacon: beacon.clone(), quality, count, modules });
    }
    Ok(out)
}

fn short(name: &str) -> String {
    let (kind, tier) = match name.split_once("-module") {
        Some((kind, "")) => (kind, "1"),
        Some((kind, rest)) => (kind, rest.trim_start_matches('-')),
        None => return name.into(),
    };
    let letter = match kind {
        "speed" => 'S',
        "productivity" => 'P',
        "efficiency" => 'E',
        "quality" => 'Q',
        _ => return name.into(),
    };
    format!("{letter}{tier}")
}

fn at_quality(quality: &str) -> String {
    if quality == "normal" { String::new() } else { format!("@{quality}") }
}

pub fn modules_label(modules: &[ModuleStack]) -> String {
    let parts: Vec<String> =
        modules.iter().map(|m| format!("{}x{}{}", m.count, short(&m.name), at_quality(&m.quality))).collect();
    parts.join(",")
}

pub fn beacons_label(beacons: &[BeaconSet]) -> String {
    let parts: Vec<String> = beacons
        .iter()
        .map(|b| format!("{}{}:{}", b.count, at_quality(&b.quality), modules_label(&b.modules).replace(',', "+")))
        .collect();
    parts.join(",")
}
