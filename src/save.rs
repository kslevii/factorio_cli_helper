use crate::data::{Db, RecipeKind};
use crate::game::{ExtraMod, Install, RunDir};
use crate::i18n::{self, tr};
use crate::report::{num, percent, table, watts};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

// 10 samples 60 ticks apart, see STEP and SAMPLES in control.lua.
const BENCHMARK_TICKS: &str = "660";

#[derive(Debug, Clone)]
pub struct SaveFile {
    pub name: String,
    pub path: PathBuf,
    pub modified: SystemTime,
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bonuses {
    #[serde(default)]
    pub mining: f64,
    #[serde(default)]
    pub inserter: u32,
    #[serde(default)]
    pub bulk_inserter: u32,
    #[serde(default)]
    pub recipes: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SaveStats {
    pub tick: u64,
    pub samples: u32,
    pub rockets: u64,
    pub research: Research,
    pub bonuses: Bonuses,
    pub lab: Lab,
    pub groups: Vec<Group>,
    pub surfaces: Vec<Surface>,
    pub titles: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Research {
    pub done: u32,
    pub total: u32,
    pub current: Option<String>,
    pub level: u32,
    pub progress: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Lab {
    pub speed: f64,
    pub productivity: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub surface: String,
    pub machine: String,
    pub kind: String,
    pub quality: String,
    pub recipe: String,
    pub modules: String,
    pub beacons: String,
    pub count: u32,
    pub speed: f64,
    pub productivity: f64,
    #[serde(rename = "yield")]
    pub field_yield: f64,
    pub statuses: BTreeMap<String, u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Surface {
    pub name: String,
    pub platform: Option<String>,
    pub evolution: f64,
    pub items: BTreeMap<String, ItemFlow>,
    pub fluids: BTreeMap<String, ItemFlow>,
    pub power: Power,
    pub buildings: BTreeMap<String, u32>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemFlow {
    pub made: f64,
    pub used: f64,
    pub made_total: f64,
    pub used_total: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Power {
    pub input: BTreeMap<String, f64>,
    pub output: BTreeMap<String, f64>,
}

pub fn list(install: &Install) -> Result<Vec<SaveFile>> {
    let dir = install.user_dir.join("saves");
    let entries = std::fs::read_dir(&dir).with_context(|| tr!("cannot read {path}", path = dir.display()))?;
    let mut saves: Vec<SaveFile> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let meta = e.metadata().ok()?;
            if !meta.is_file() || path.extension()? != "zip" {
                return None;
            }
            Some(SaveFile {
                name: path.file_stem()?.to_str()?.to_string(),
                modified: meta.modified().ok()?,
                size: meta.len(),
                path,
            })
        })
        .collect();
    saves.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.name.cmp(&b.name)));
    Ok(saves)
}

pub fn scan(install: &Install, save: &Path) -> Result<SaveStats> {
    let version = install.version()?;
    let major: Vec<&str> = version.split('.').take(2).collect();
    let exporter = ExtraMod {
        name: "fac-export",
        files: vec![
            ("info.json", include_str!("../assets/fac-export/info.json").replace("FACTORIO_VERSION", &major.join("."))),
            ("control.lua", include_str!("../assets/fac-export/control.lua").to_string()),
        ],
    };
    let run = RunDir::new(install, i18n::current(), true, Some(exporter))?;
    let copy = run.path("save.zip");
    std::fs::copy(save, &copy).with_context(|| tr!("cannot copy {path}", path = save.display()))?;
    let copy = copy.to_str().with_context(|| tr!("the path of the temporary folder is not UTF-8"))?;
    run.play(install, &["--benchmark", copy, "--benchmark-ticks", BENCHMARK_TICKS])
        .with_context(|| tr!("cannot open the save {path}", path = save.display()))?;
    let titles = std::fs::read_to_string(run.output().join("fac-titles.txt")).unwrap_or_default();
    parse(run.read_json("fac-save.json")?, &titles)
}

pub fn parse(mut json: Value, titles: &str) -> Result<SaveStats> {
    // An empty Lua array is written as {}.
    for key in ["groups", "surfaces"] {
        if json[key].as_object().is_some_and(|o| o.is_empty()) {
            json[key] = Value::Array(vec![]);
        }
    }
    let mut stats: SaveStats = serde_json::from_value(json).with_context(|| tr!("cannot parse the exporter report"))?;
    if stats.samples == 0 {
        bail!(tr!("the exporter took no samples"));
    }
    stats.titles = titles
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(key, title)| (key.to_string(), title.to_string()))
        .collect();
    Ok(stats)
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Summary {
    pub play_seconds: u64,
    pub research: ResearchSummary,
    pub rockets: u64,
    pub bonuses: Vec<Bonus>,
    pub surfaces: Vec<SurfaceSummary>,
    pub samples: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ResearchSummary {
    pub done: u32,
    pub total: u32,
    pub current_title: Option<String>,
    pub progress: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Bonus {
    pub title: String,
    pub value: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SurfaceSummary {
    pub title: String,
    pub evolution: Option<f64>,
    pub power_made: f64,
    pub power_used: f64,
    pub low_power: bool,
    pub producers: Vec<PowerRow>,
    pub consumers: Vec<PowerRow>,
    pub machines: Vec<MachineRow>,
    pub flows: Vec<FlowRow>,
    pub buildings: Vec<BuildingRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PowerRow {
    pub name: String,
    pub title: String,
    pub watts: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MachineRow {
    pub machine: String,
    pub machine_title: String,
    pub quality: String,
    pub recipe: String,
    pub recipe_title: String,
    pub product: Option<String>,
    pub product_title: Option<String>,
    pub modules: String,
    pub beacons: String,
    pub mixed: bool,
    pub count: u32,
    pub working: f64,
    pub reason: Option<String>,
    pub reason_share: f64,
    pub rate: f64,
    pub max_rate: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct FlowRow {
    pub item: String,
    pub title: String,
    pub fluid: bool,
    pub made: f64,
    pub used: f64,
    pub made_total: f64,
    pub used_total: f64,
    pub deficit: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BuildingRow {
    pub name: String,
    pub title: String,
    pub count: u32,
}

fn is_running(status: &str) -> bool {
    matches!(status, "working" | "low_power")
}

fn title(db: &Db, stats: &SaveStats, kind: &str, name: &str) -> String {
    stats.titles.get(&format!("{kind}:{name}")).cloned().unwrap_or_else(|| db.title(name))
}

pub fn summary(db: &Db, stats: &SaveStats) -> Summary {
    let mut bonuses = vec![];
    let mut add = |title: String, value: f64| {
        if value > 0.0 {
            bonuses.push(Bonus { title, value });
        }
    };
    add(tr!("Mining"), stats.bonuses.mining);
    add(tr!("Lab speed"), stats.lab.speed);
    add(tr!("Lab productivity"), stats.lab.productivity);
    for (recipe, value) in &stats.bonuses.recipes {
        add(db.recipes.get(recipe).map_or_else(|| recipe.clone(), |r| r.title.clone()), *value);
    }
    let mut surfaces: Vec<SurfaceSummary> = stats.surfaces.iter().map(|s| surface_summary(db, stats, s)).collect();
    surfaces.retain(|s| !s.machines.is_empty() || !s.flows.is_empty());
    surfaces.sort_by_key(|s| s.machines.is_empty());
    Summary {
        play_seconds: stats.tick / 60,
        research: ResearchSummary {
            done: stats.research.done,
            total: stats.research.total,
            current_title: stats.research.current.as_ref().map(|t| title(db, stats, "technology", t)),
            progress: stats.research.progress,
        },
        rockets: stats.rockets,
        bonuses,
        surfaces,
        samples: stats.samples,
    }
}

fn surface_summary(db: &Db, stats: &SaveStats, surface: &Surface) -> SurfaceSummary {
    let consumers = power_rows(db, stats, &surface.power.input);
    let producers = power_rows(db, stats, &surface.power.output);
    let mut flows: Vec<FlowRow> = surface
        .items
        .iter()
        .map(|x| (x, false))
        .chain(surface.fluids.iter().map(|x| (x, true)))
        .filter(|((_, f), _)| f.made + f.used > 0.0)
        .map(|((item, f), fluid)| FlowRow {
            item: item.clone(),
            title: db.title(item),
            fluid,
            made: f.made,
            used: f.used,
            made_total: f.made_total,
            used_total: f.used_total,
            deficit: f.used > f.made * 1.02 && f.used - f.made > 3.0,
        })
        .collect();
    flows.sort_by(|a, b| b.made.max(b.used).total_cmp(&a.made.max(a.used)).then(a.item.cmp(&b.item)));
    let mut buildings: Vec<BuildingRow> = surface
        .buildings
        .iter()
        .map(|(name, count)| BuildingRow {
            name: name.clone(),
            title: title(db, stats, "entity", name),
            count: *count,
        })
        .collect();
    buildings.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));
    SurfaceSummary {
        title: match &surface.platform {
            Some(name) => tr!("Platform {name}", name = name),
            None => title(db, stats, "surface", &surface.name),
        },
        evolution: surface.platform.is_none().then_some(surface.evolution),
        power_made: producers.iter().map(|p| p.watts).sum(),
        power_used: consumers.iter().map(|p| p.watts).sum(),
        low_power: stats.groups.iter().any(|g| g.surface == surface.name && g.statuses.contains_key("low_power")),
        producers,
        consumers,
        machines: machine_rows(db, stats, &surface.name),
        flows,
        buildings,
    }
}

fn power_rows(db: &Db, stats: &SaveStats, joules_per_tick: &BTreeMap<String, f64>) -> Vec<PowerRow> {
    let mut rows: Vec<PowerRow> = joules_per_tick
        .iter()
        .filter(|(_, joules)| **joules > 0.0)
        .map(|(name, joules)| PowerRow {
            name: name.clone(),
            title: title(db, stats, "entity", name),
            watts: joules * 60.0,
        })
        .collect();
    rows.sort_by(|a, b| b.watts.total_cmp(&a.watts));
    rows
}

fn crafts(db: &Db, stats: &SaveStats, g: &Group) -> Option<f64> {
    let recipe = db.recipes.get(&g.recipe)?;
    let machines = g.count.max(1) as f64;
    // For drills the engine reports a multiplier instead of the speed.
    let speed = if recipe.kind == RecipeKind::Mining { g.speed * db.machines.get(&g.machine)?.speed } else { g.speed };
    let research = stats.bonuses.recipes.get(&g.recipe).copied().unwrap_or(0.0);
    let productivity = (g.productivity / machines + research).clamp(0.0, recipe.max_productivity);
    let main = recipe.outputs.first()?;
    Some(speed / recipe.time * (main.amount + main.bonus_amount * productivity) * g.field_yield / machines)
}

fn machine_rows(db: &Db, stats: &SaveStats, surface: &str) -> Vec<MachineRow> {
    let mut merged: BTreeMap<(&str, &str, &str), Vec<&Group>> = BTreeMap::new();
    for g in stats.groups.iter().filter(|g| g.surface == surface) {
        merged.entry((&g.recipe, &g.machine, &g.quality)).or_default().push(g);
    }
    let mut rows: Vec<MachineRow> = merged.into_values().map(|groups| machine_row(db, stats, &groups)).collect();
    rows.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| (&a.recipe, &a.machine).cmp(&(&b.recipe, &b.machine))));
    rows
}

fn machine_row(db: &Db, stats: &SaveStats, groups: &[&Group]) -> MachineRow {
    let main = groups.iter().max_by_key(|g| g.count).expect("a group is never empty");
    let recipe = db.recipes.get(&main.recipe);
    let product = recipe.and_then(|r| r.outputs.first()).map(|o| o.item.clone());
    let mut statuses: BTreeMap<&str, u32> = BTreeMap::new();
    let (mut rate, mut max_rate) = (0.0, 0.0);
    for g in groups {
        let all: u32 = g.statuses.values().sum();
        let running: u32 = g.statuses.iter().filter(|(s, _)| is_running(s)).map(|(_, n)| n).sum();
        for (status, n) in &g.statuses {
            *statuses.entry(status).or_default() += n;
        }
        let max = crafts(db, stats, g).unwrap_or(0.0);
        max_rate += max;
        rate += max * running as f64 / all.max(1) as f64;
    }
    let all = statuses.values().sum::<u32>().max(1) as f64;
    let running: u32 = statuses.iter().filter(|(s, _)| is_running(s)).map(|(_, n)| n).sum();
    let reason = statuses.iter().filter(|(s, _)| **s != "working").max_by_key(|(_, n)| **n);
    MachineRow {
        machine: main.machine.clone(),
        machine_title: title(db, stats, "entity", &main.machine),
        quality: main.quality.clone(),
        recipe: main.recipe.clone(),
        recipe_title: match recipe {
            Some(r) => r.title.clone(),
            None if main.kind == "lab" => tr!("Research"),
            None if main.recipe.is_empty() => tr!("No recipe"),
            None => match main.recipe.strip_suffix("-recycling") {
                Some(item) => tr!("Recycling: {item}", item = db.title(item)),
                None => main.recipe.clone(),
            },
        },
        product_title: product.as_ref().map(|p| db.title(p)),
        product,
        modules: modules_short(db, &main.modules),
        beacons: beacons_short(db, &main.beacons),
        mixed: groups.len() > 1,
        count: groups.iter().map(|g| g.count).sum(),
        working: running as f64 / all,
        reason: reason.map(|(s, _)| title(db, stats, "status", s)),
        reason_share: reason.map_or(0.0, |(_, n)| *n as f64 / all),
        rate,
        max_rate,
    }
}

fn modules_short(db: &Db, text: &str) -> String {
    let one = |part: &str| {
        let (count, rest) = part.split_once('x').unwrap_or(("1", part));
        let (name, quality) = rest.split_once('@').unwrap_or((rest, "normal"));
        let short = match db.modules.get(name) {
            Some(m) => format!("{}{}", m.category.chars().next().unwrap_or('?').to_uppercase(), m.tier),
            None => name.to_string(),
        };
        let quality = if quality == "normal" { String::new() } else { format!("@{quality}") };
        format!("{count}x{short}{quality}")
    };
    text.split(',').filter(|p| !p.is_empty()).map(one).collect::<Vec<_>>().join(",")
}

fn beacons_short(db: &Db, text: &str) -> String {
    let one = |set: &str| {
        let count = set.split_once('x').map_or("1", |(n, _)| n);
        let modules = set.split_once('[').map_or("", |(_, m)| m.trim_end_matches(']'));
        let label = modules_short(db, modules);
        format!("{count}:{}", if label.is_empty() { tr!("empty") } else { label.replace(',', "+") })
    };
    text.split(';').filter(|s| !s.is_empty()).map(one).collect::<Vec<_>>().join(",")
}

pub fn render(db: &Db, name: &str, stats: &SaveStats, top: usize) -> String {
    let s = summary(db, stats);
    let minutes = s.play_seconds / 60;
    let mut out = format!(
        "Save: {name}\nPlay time: {} h {} min   Research: {} of {}   Rockets: {}\n",
        minutes / 60,
        minutes % 60,
        s.research.done,
        s.research.total,
        s.rockets
    );
    if let Some(tech) = &s.research.current_title {
        out += &format!("Researching: {tech}, {}%\n", num((s.research.progress * 100.0).floor()));
    }
    if !s.bonuses.is_empty() {
        let list: Vec<String> = s.bonuses.iter().map(|b| format!("{} {}", b.title, percent(b.value))).collect();
        out += &format!("Research bonuses: {}\n", list.join(", "));
    }
    for surface in &s.surfaces {
        out += &format!("\n=== {} ===\n", surface.title);
        if let Some(evolution) = surface.evolution.filter(|e| *e > 0.0) {
            out += &format!("Enemy evolution: {}%\n", num((evolution * 1000.0).round() / 10.0));
        }
        out += &machines_text(&surface.machines, s.samples, top);
        out += &flows_text(&surface.flows, top);
        out += &power_text(surface);
    }
    out
}

fn more(all: usize, top: usize) -> String {
    if all > top { format!("... and {} more\n", all - top) } else { String::new() }
}

fn machines_text(rows: &[MachineRow], samples: u32, top: usize) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let whole = |x: f64| format!("{}%", num((x * 100.0).round()));
    let cells: Vec<Vec<String>> = rows
        .iter()
        .take(top)
        .map(|r| {
            let quality = if r.quality == "normal" { String::new() } else { format!(" @{}", r.quality) };
            let rate = |x: f64| if r.product.is_some() { num(x) } else { "-".into() };
            let product = r.product_title.as_ref().filter(|p| !r.recipe_title.ends_with(p.as_str()));
            let mut setup: Vec<String> = [&r.modules, &r.beacons].into_iter().filter(|x| !x.is_empty()).cloned().collect();
            if r.mixed {
                setup.push("and others".into());
            }
            vec![
                product.map_or_else(|| r.recipe_title.clone(), |p| format!("{} ({p})", r.recipe_title)),
                format!("{}{quality}", r.machine_title),
                r.count.to_string(),
                whole(r.working),
                rate(r.rate),
                rate(r.max_rate),
                r.reason.as_ref().map_or_else(String::new, |x| format!("{x} {}", whole(r.reason_share))),
                setup.join(" "),
            ]
        })
        .collect();
    let total: u32 = rows.iter().map(|r| r.count).sum();
    let mut out = format!("\nMachines: {total}. Statuses sampled {samples} times, once per game second\n");
    out += &table(
        &["Recipe", "Machine", "Count", "Working", "Output/s", "Maximum/s", "Main idle reason", "Modules and beacons"],
        &[false, false, true, true, true, true, false, false],
        &cells,
    );
    out + &more(rows.len(), top)
}

fn flows_text(flows: &[FlowRow], top: usize) -> String {
    if flows.is_empty() {
        return String::new();
    }
    let net = |f: &FlowRow| (f.made - f.used) / 60.0;
    let cells: Vec<Vec<String>> = flows
        .iter()
        .take(top)
        .map(|f| {
            let note = match (f.deficit, f.made > 0.0) {
                (false, _) => "",
                (true, true) => "deficit",
                (true, false) => "only used",
            };
            let sign = if net(f) > 0.0 { "+" } else { "" };
            let (made, used) = (num(f.made / 60.0), num(f.used / 60.0));
            vec![f.title.clone(), made, used, format!("{sign}{}", num(net(f))), note.into()]
        })
        .collect();
    let mut out = "\nMade and used, per second (average over 10 minutes)\n".to_string();
    out += &table(&["Item", "Made", "Used", "Difference", ""], &[false, true, true, true, false], &cells);
    out += &more(flows.len(), top);
    let hidden: Vec<String> =
        flows.iter().skip(top).filter(|f| f.deficit).map(|f| format!("{} {}", f.title, num(net(f)))).collect();
    if !hidden.is_empty() {
        out += &format!("Deficit among the rest: {}\n", hidden.join(", "));
    }
    out
}

fn power_text(s: &SurfaceSummary) -> String {
    if s.power_used + s.power_made <= 0.0 {
        return String::new();
    }
    let list = |rows: &[PowerRow]| {
        rows.iter().take(5).map(|r| format!("{} {}", r.title, watts(r.watts))).collect::<Vec<_>>().join(", ")
    };
    let warning = if s.low_power { "\n  Some machines lack power" } else { "" };
    format!(
        "\nElectricity, average over a minute: used {} ({})\n  made {} ({}){warning}\n",
        watts(s.power_used),
        list(&s.consumers),
        watts(s.power_made),
        list(&s.producers)
    )
}
