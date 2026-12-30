use crate::calc::{BeaconSet, ModuleStack, Setup};
use crate::config::{self, Config, fit_modules};
use crate::data::{Db, Recipe};
use crate::i18n::tr;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Workshop {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fuel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inserter: Option<String>,
    #[serde(default)]
    pub goals: Vec<Goal>,
    #[serde(default)]
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Goal {
    pub item: String,
    pub amount: Amount,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Amount {
    PerSecond(f64),
    PerMinute(f64),
    Belts(f64),
    Machines(f64),
    Megawatts(f64),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub recipe: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modules: Option<Vec<ModuleStack>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beacons: Option<Vec<BeaconSet>>,
}

impl FromStr for Amount {
    type Err = anyhow::Error;
    fn from_str(text: &str) -> Result<Self> {
        let text = text.trim().to_lowercase().replace(',', ".");
        let end = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
        let bad = || anyhow!(tr!("cannot read the amount \"{text}\". Examples: 15/s, 900/m, 1b (belt), 10x (machines)", text = text));
        // The exponent is added to the text, because 2.01 * 1000.0 is 2009.9999999999998.
        let read = |exponent: &str| format!("{}{exponent}", &text[..end]).parse::<f64>().map_err(|_| bad());
        let n = read("")?;
        if !n.is_finite() || n <= 0.0 {
            bail!(tr!("the amount must be greater than zero"));
        }
        let unit: String = text[end..].chars().filter(|c| !c.is_whitespace()).collect();
        Ok(match unit.as_str() {
            "" | "/s" | "/с" | "/сек" | "/sec" => Amount::PerSecond(n),
            "/m" | "/м" | "/мин" | "/min" => Amount::PerMinute(n),
            "/h" | "/ч" | "/час" => Amount::PerSecond(n / 3600.0),
            "b" | "belt" | "belts" => Amount::Belts(n),
            "x" | "х" => Amount::Machines(n),
            "kw" | "квт" => Amount::Megawatts(read("e-3")?),
            "mw" | "мвт" => Amount::Megawatts(n),
            "gw" | "гвт" => Amount::Megawatts(read("e3")?),
            u if u.starts_with("конв") => Amount::Belts(n),
            u if u.starts_with("маш") => Amount::Machines(n),
            _ => return Err(bad()),
        })
    }
}

impl TryFrom<String> for Amount {
    type Error = anyhow::Error;
    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

impl From<Amount> for String {
    fn from(a: Amount) -> String {
        a.to_string()
    }
}

impl fmt::Display for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Amount::PerSecond(n) => write!(f, "{n}/s"),
            Amount::PerMinute(n) => write!(f, "{n}/m"),
            Amount::Belts(n) => write!(f, "{n}b"),
            Amount::Machines(n) => write!(f, "{n}x"),
            Amount::Megawatts(n) => write!(f, "{n}MW"),
        }
    }
}

impl Amount {
    pub fn label(&self) -> String {
        let count = |n: f64, unit: &str| format!("{} {unit}{}", crate::report::num(n), if n == 1.0 { "" } else { "s" });
        match self {
            Amount::PerSecond(n) => format!("{}/s", crate::report::num(*n)),
            Amount::PerMinute(n) => format!("{}/min", crate::report::num(*n)),
            Amount::Belts(n) => count(*n, "belt"),
            Amount::Machines(n) => count(*n, "machine"),
            Amount::Megawatts(n) => crate::report::watts(n * 1e6),
        }
    }

    pub fn check(&self, db: &Db, item: &str) -> Result<()> {
        let (fluid, power) = db.items.get(item).map_or((false, false), |i| (i.fluid, i.power));
        match self {
            Amount::Machines(_) => {}
            Amount::Megawatts(_) if power => {}
            _ if power => {
                bail!(tr!("\"{item}\" is power, its amount is set in megawatts, for example 10MW", item = db.title(item)));
            }
            Amount::Megawatts(_) => {
                bail!(tr!("\"{item}\" is not power, its amount is set per second, for example 15/s", item = db.title(item)));
            }
            Amount::Belts(_) if fluid => {
                bail!(tr!("\"{item}\" is a fluid, its amount is set per second, for example 100/s", item = db.title(item)));
            }
            _ => {}
        }
        Ok(())
    }
}

impl Line {
    pub fn new(recipe: &str) -> Line {
        Line { recipe: recipe.into(), ..Default::default() }
    }

    pub fn resolve(&self, db: &Db, config: &Config) -> Option<Setup> {
        let can = db.machines_for(&self.recipe);
        let machine = match &self.machine {
            Some(m) if can.contains(m) => m.clone(),
            _ => config.machine_for(db, &self.recipe)?,
        };
        let mut setup = config.default_setup(db, &self.recipe, &machine);
        if let Some(q) = self.quality.as_ref().filter(|q| db.qualities.contains_key(*q)) {
            setup.quality = q.clone();
        }
        if let Some(modules) = &self.modules {
            setup.modules = fit_modules(db, &self.recipe, &machine, modules);
        }
        if let Some(beacons) = &self.beacons {
            setup.beacons = if db.machines[&machine].uses_beacons { beacons.clone() } else { vec![] };
        }
        Some(setup)
    }
}

impl Workshop {
    pub fn single(db: &Db, config: &Config, item: &str, amount: Amount) -> Result<Workshop> {
        amount.check(db, item)?;
        let recipe = config
            .recipe_for(db, item)
            .ok_or_else(|| anyhow!(tr!("nothing makes \"{item}\"", item = db.title(item))))?;
        Ok(Workshop {
            name: db.title(item),
            goals: vec![Goal { item: item.into(), amount }],
            lines: vec![Line::new(&recipe)],
            ..Default::default()
        })
    }

    fn makes(&self, db: &Db, item: &str) -> bool {
        // A by-product of a recipe that needs the item itself never covers the use.
        self.recipes(db).any(|r| {
            r.outputs.first().is_some_and(|o| o.item == item)
                || r.outputs.iter().any(|o| o.item == item) && !self.consumes(db, r, item)
        })
    }

    fn recipes<'a>(&'a self, db: &'a Db) -> impl Iterator<Item = &'a Recipe> {
        self.lines.iter().filter_map(|l| db.recipes.get(&l.recipe))
    }

    fn consumes(&self, db: &Db, recipe: &Recipe, item: &str) -> bool {
        let mut queue: Vec<&str> = recipe.inputs.iter().map(|i| i.item.as_str()).collect();
        let mut seen = 0;
        while seen < queue.len() {
            let next = queue[seen];
            if next == item {
                return true;
            }
            seen += 1;
            for r in self.recipes(db).filter(|r| r.outputs.first().is_some_and(|o| o.item == next)) {
                for input in &r.inputs {
                    if !queue.contains(&input.item.as_str()) {
                        queue.push(&input.item);
                    }
                }
            }
        }
        false
    }

    pub fn expand(&mut self, db: &Db, config: &Config, stop: &[String]) {
        let mut i = 0;
        while i < self.lines.len() {
            let inputs = db.recipes.get(&self.lines[i].recipe).map(|r| r.inputs.clone()).unwrap_or_default();
            for input in inputs {
                if !stop.contains(&input.item) && !self.makes(db, &input.item) {
                    self.add_production(db, config, &input.item);
                }
            }
            i += 1;
        }
    }

    pub fn add_production(&mut self, db: &Db, config: &Config, item: &str) -> bool {
        match config.recipe_for(db, item) {
            Some(recipe) if !self.lines.iter().any(|l| l.recipe == recipe) => {
                self.lines.push(Line::new(&recipe));
                true
            }
            _ => false,
        }
    }
}

pub fn unique_name(taken: &[Workshop], base: &str) -> String {
    let fallback = tr!("Workshop");
    let base = if base.trim().is_empty() { &fallback } else { base.trim() };
    let free = |name: &str| !taken.iter().any(|w| file_name(&w.name) == file_name(name));
    if free(base) {
        return base.into();
    }
    (2..).map(|i| format!("{base} {i}")).find(|n| free(n)).unwrap()
}

fn dir() -> PathBuf {
    config::home().join("workshops")
}

pub(crate) fn file_name(name: &str) -> String {
    // macOS does not tell apart file names that differ only in case.
    let safe: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    let safe = safe.trim_start_matches('.');
    format!("{}.toml", if safe.is_empty() { "_" } else { safe })
}

pub fn load_all() -> Result<Vec<Workshop>> {
    let dir = dir();
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e).with_context(|| tr!("cannot read {path}", path = dir.display())),
    };
    let mut out = vec![];
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "toml") {
            let text = std::fs::read_to_string(&path).with_context(|| tr!("cannot read {path}", path = path.display()))?;
            let workshop: Workshop =
                toml::from_str(&text).with_context(|| tr!("error in {path}", path = path.display()))?;
            out.push(workshop);
        }
    }
    sort(&mut out);
    Ok(out)
}

pub fn sort(workshops: &mut [Workshop]) {
    workshops.sort_by_key(|w| (w.order.unwrap_or(usize::MAX), w.name.to_lowercase()));
}

pub fn reorder(names: &[String]) -> Result<()> {
    let mut all = load_all()?;
    all.sort_by_key(|w| names.iter().position(|name| *name == w.name).unwrap_or(names.len()));
    for (i, workshop) in all.iter_mut().enumerate() {
        if workshop.order != Some(i) {
            workshop.order = Some(i);
            save(workshop)?;
        }
    }
    Ok(())
}

pub fn save(workshop: &Workshop) -> Result<()> {
    if workshop.name.trim().is_empty() {
        bail!(tr!("the workshop has no name"));
    }
    config::write_file(&dir().join(file_name(&workshop.name)), &toml::to_string_pretty(workshop)?)
}

pub fn delete(name: &str) -> Result<()> {
    let path = dir().join(file_name(name));
    std::fs::remove_file(&path).with_context(|| tr!("cannot delete {path}", path = path.display()))
}
