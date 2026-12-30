use crate::cache;
use crate::calc;
use crate::config::{self, Config};
use crate::data::{Db, Item};
use crate::game;
use crate::graph::{Graph, Node, graph, total};
use crate::i18n::{self, Lang, tr};
use crate::inserter;
use crate::save;
use crate::solve::{Flow, LinePlan, Plan, solve};
use crate::workshop::{self, Workshop};
use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tiny_http::{Header, Method, Request, Response, Server};

const INDEX: &str = include_str!("../assets/web/index.html");
const SCRIPTS: [(&str, &str); 3] = [
    ("/app.js", include_str!(concat!(env!("OUT_DIR"), "/web/app.js"))),
    ("/core.js", include_str!(concat!(env!("OUT_DIR"), "/web/core.js"))),
    ("/graph.js", include_str!(concat!(env!("OUT_DIR"), "/web/graph.js"))),
];
const STYLE: &str = include_str!("../assets/web/style.css");
const BODY_LIMIT: u64 = 1 << 20;
const ICON_KINDS: [&str; 5] = ["item", "fluid", "recipe", "entity", "quality"];
const BUILT_IN_ICONS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/icons.rs"));

type Dbs = Arc<BTreeMap<Lang, Db>>;

fn localized(db: &Db) -> Dbs {
    Arc::new(Lang::ALL.map(|lang| (lang, db.localized(lang))).into())
}

struct App {
    dbs: Mutex<BTreeMap<bool, Dbs>>,
    fonts: Option<PathBuf>,
    port: u16,
}

pub fn icons_dir() -> PathBuf {
    config::home().join("icons")
}

pub fn run(db: Db, config: Config, port: u16, open: bool) -> Result<()> {
    let server = Server::http(("127.0.0.1", port))
        .map_err(|e| anyhow!("cannot take port {port}: {e}. To use another one: fac web --port 8090"))?;
    let port = server.server_addr().to_ip().map_or(port, |a| a.port());
    let url = format!("http://localhost:{port}");
    println!("Workshops are open at {url}\nPress Ctrl+C to stop");
    if open {
        let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let _ = std::process::Command::new(program).arg(&url).spawn();
    }
    let fonts = game::find_install(&config).ok().map(|i| i.read_data.join("core/fonts"));
    let dbs = Mutex::new(BTreeMap::from([(config.space_age, localized(&db))]));
    let app = Arc::new(App { dbs, fonts, port });
    for request in server.incoming_requests() {
        let app = app.clone();
        std::thread::spawn(move || i18n::with(language(&request), || app.handle(request)));
    }
    Ok(())
}

#[derive(Deserialize)]
struct SaveWorkshop {
    #[serde(default)]
    old_name: Option<String>,
    workshop: Workshop,
}

#[derive(Deserialize)]
struct Expand {
    workshop: Workshop,
    #[serde(default)]
    item: Option<String>,
}

#[derive(Deserialize)]
struct SetConfig {
    key: String,
    value: String,
}

#[derive(Deserialize)]
struct Scan {
    name: String,
    #[serde(default)]
    use_bonuses: bool,
}

fn language(request: &Request) -> Lang {
    let header = request.headers().iter().find(|h| h.field.equiv("Accept-Language"));
    header.map_or(Lang::default(), |h| Lang::from_header(h.value.as_str()))
}

impl App {
    fn handle(&self, mut request: Request) {
        let path = request.url().split('?').next().unwrap_or("/").to_string();
        if !self.trusted(&request) {
            let _ = request.respond(Response::from_string("foreign origin").with_status_code(403));
            return;
        }
        let get = *request.method() == Method::Get;
        let file = match path.as_str() {
            "/" if get => Some((INDEX.as_bytes().to_vec(), "text/html; charset=utf-8")),
            "/ru.json" if get => Some((i18n::RU.as_bytes().to_vec(), "application/json; charset=utf-8")),
            "/style.css" if get => Some((STYLE.as_bytes().to_vec(), "text/css; charset=utf-8")),
            p if get && p.starts_with("/icons/") => icon(&icons_dir(), &p[7..]).map(|b| (b, "image/png")),
            "/fonts/regular.ttf" if get => self.font("Lilittium-Regular.ttf"),
            "/fonts/semibold.ttf" if get => self.font("Lilittium-SemiBold.ttf"),
            p if get => SCRIPTS
                .iter()
                .find(|(path, _)| *path == p)
                .map(|(_, script)| (script.as_bytes().to_vec(), "text/javascript; charset=utf-8")),
            _ => None,
        };
        if let Some((body, kind)) = file {
            let cache = if kind.contains("charset") { "no-cache" } else { "max-age=3600" };
            let _ = request.respond(
                Response::from_data(body).with_header(header("Content-Type", kind)).with_header(header("Cache-Control", cache)),
            );
            return;
        }
        let mut body = String::new();
        let result = request
            .as_reader()
            .take(BODY_LIMIT)
            .read_to_string(&mut body)
            .with_context(|| tr!("cannot read the request"))
            .and_then(|_| self.api(request.method().clone(), &path, &body));
        let (status, value) = match result {
            Ok(Some(value)) => (200, value),
            Ok(None) => (404, json!({"error": tr!("no such page")})),
            Err(e) => (400, json!({"error": format!("{e:#}")})),
        };
        let _ = request.respond(
            Response::from_string(value.to_string())
                .with_status_code(status)
                .with_header(header("Content-Type", "application/json; charset=utf-8"))
                .with_header(header("Cache-Control", "no-store")),
        );
    }

    fn font(&self, file: &str) -> Option<(Vec<u8>, &'static str)> {
        std::fs::read(self.fonts.as_ref()?.join(file)).ok().map(|b| (b, "font/ttf"))
    }

    // Keeps pages from the internet from changing workshops through the browser.
    fn trusted(&self, request: &Request) -> bool {
        let value = |name: &'static str| {
            request.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str().to_string())
        };
        let hosts = [format!("localhost:{}", self.port), format!("127.0.0.1:{}", self.port)];
        value("Host").is_some_and(|h| hosts.contains(&h))
            && value("Origin").is_none_or(|o| hosts.iter().any(|h| o == format!("http://{h}")))
    }

    fn api(&self, method: Method, path: &str, body: &str) -> Result<Option<Value>> {
        let config = Config::load()?;
        let page = self.page(config);
        let (db, config) = (page.db(), &page.config);
        Ok(Some(match (method, path) {
            (Method::Get, "/api/data") => {
                let recipes_for: serde_json::Map<String, Value> = db
                    .items
                    .keys()
                    .map(|i| (i.clone(), json!(db.recipes_for(i))))
                    .collect();
                let machines_for: serde_json::Map<String, Value> = db
                    .recipes
                    .keys()
                    .map(|r| (r.clone(), json!(db.machines_for(r))))
                    .collect();
                let beacon = db.beacons.keys().next().cloned().unwrap_or_default();
                let beacon_modules: Vec<&String> =
                    db.modules.keys().filter(|m| calc::beacon_module_allowed(db, &beacon, m)).collect();
                json!({
                    "db": db,
                    "recipes_for": recipes_for,
                    "machines_for": machines_for,
                    "beacon": beacon,
                    "beacon_modules": beacon_modules,
                })
            }
            (Method::Get, "/api/state") => page.state()?,
            (Method::Get, "/api/total") => page.total(&workshop::load_all()?),
            (Method::Post, "/api/solve") => page.solved(&parse(body)?),
            (Method::Post, "/api/expand") => {
                let Expand { mut workshop, item } = parse(body)?;
                match item {
                    Some(item) => {
                        if !workshop.add_production(db, config, &item) {
                            bail!(tr!("nothing makes \"{item}\", it has to be imported", item = db.title(&item)));
                        }
                    }
                    None => workshop.expand(db, config, &[]),
                }
                page.solved(&workshop)
            }
            (Method::Post, "/api/workshop") => {
                let SaveWorkshop { old_name, mut workshop } = parse(body)?;
                for goal in &workshop.goals {
                    goal.amount.check(db, &goal.item)?;
                }
                if let Some(fuel) = workshop.fuel.as_ref().filter(|f| db.items.get(*f).is_none_or(|i| i.fuel_value <= 0.0)) {
                    bail!(tr!("\"{item}\" does not burn", item = db.title(fuel)));
                }
                let others: Vec<Workshop> = workshop::load_all()?
                    .into_iter()
                    .filter(|w| old_name.as_ref() != Some(&w.name))
                    .collect();
                workshop.name = workshop::unique_name(&others, &workshop.name);
                workshop::save(&workshop)?;
                if let Some(old) = old_name.filter(|o| workshop::file_name(o) != workshop::file_name(&workshop.name)) {
                    workshop::delete(&old)?;
                }
                page.solved(&workshop)
            }
            (Method::Post, "/api/order") => {
                let names: Vec<String> = parse(body)?;
                workshop::reorder(&names)?;
                page.state()?
            }
            (Method::Post, "/api/delete") => {
                let name: String = parse(body)?;
                workshop::delete(&name)?;
                page.state()?
            }
            (Method::Post, "/api/config") => {
                let SetConfig { key, value } = parse(body)?;
                let mut config = config.clone();
                config.set(db, &key, &value)?;
                let page = self.page(config);
                page.config.save()?;
                page.state()?
            }
            (Method::Get, "/api/saves") => {
                let install = game::find_install(config)?;
                let saves: Vec<Value> = save::list(&install)?
                    .iter()
                    .map(|s| {
                        let modified = s.modified.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                        json!({"name": s.name, "size": s.size, "modified": modified})
                    })
                    .collect();
                json!(saves)
            }
            (Method::Post, "/api/scan") => {
                let Scan { name, use_bonuses } = parse(body)?;
                let install = game::find_install(config)?;
                let file = save::list(&install)?.into_iter().find(|s| s.name == name).with_context(|| tr!("no such save"))?;
                let stats = save::scan(&install, &file.path)?;
                if use_bonuses {
                    let mut config = config.clone();
                    config.research = stats.bonuses.clone();
                    config.save()?;
                }
                let full = self.page(Config { space_age: true, ..config.clone() });
                json!({"name": name, "summary": save::summary(full.db(), &stats)})
            }
            _ => return Ok(None),
        }))
    }

    fn page(&self, config: Config) -> Page {
        let mut loaded = self.dbs.lock().unwrap_or_else(|e| e.into_inner());
        let space_age = config.space_age;
        let dbs = loaded.entry(space_age).or_insert_with(|| localized(&cache::load(space_age))).clone();
        Page { dbs, config }
    }
}

struct Page {
    dbs: Dbs,
    config: Config,
}

impl Page {
    fn db(&self) -> &Db {
        &self.dbs[&i18n::current()]
    }

    fn own_recipes(&self) -> BTreeMap<&String, String> {
        self.config.recipes.keys().filter_map(|item| Some((item, self.config.recipe_for(self.db(), item)?))).collect()
    }

    fn state(&self) -> Result<Value> {
        let workshops: Vec<Value> = workshop::load_all()?.iter().map(|w| self.solved(w)).collect();
        let amount = |fluid, power| self.config.default_amount(&Item { fluid, power, ..Default::default() });
        Ok(json!({
            "config": self.config,
            "problems": self.config.problems(self.db()),
            "belt_rate": self.config.belt_rate(self.db()),
            "inserters": inserter::speeds(self.db(), &self.config),
            "hands": inserter::hands(self.db(), &self.config),
            "default_amount": {"item": amount(false, false), "fluid": amount(true, false), "power": amount(false, true)},
            "own_recipes": self.own_recipes(),
            "workshops": workshops,
        }))
    }

    fn total(&self, workshops: &[Workshop]) -> Value {
        let plans: Vec<(&str, Plan)> =
            workshops.iter().map(|w| (w.name.as_str(), solve(self.db(), &self.config, w))).collect();
        let total = total(plans.iter().map(|(name, plan)| (*name, plan)));
        let missing = |item: &str| !self.config.is_raw(self.db(), item);
        let line = |g: &crate::graph::Group| {
            json!({
                "recipe": g.recipe,
                "setup": {"machine": g.machine},
                "machines": g.machines,
                "build": g.build,
                "shops": g.shops,
            })
        };
        json!({
            "whole": true,
            "lines": total.groups.iter().map(line).collect::<Vec<_>>(),
            "graph": graph_json(&total.graph, missing),
        })
    }

    fn solved(&self, workshop: &Workshop) -> Value {
        json!({"workshop": workshop, "plan": self.plan_json(workshop, &solve(self.db(), &self.config, workshop))})
    }

    fn plan_json(&self, workshop: &Workshop, plan: &Plan) -> Value {
        let db = self.db();
        let inserter = inserter::chosen(db, &self.config, workshop);
        let line = |l: &LinePlan| {
            let allowed: Vec<&String> = match db.recipes.get(&l.recipe) {
                Some(r) => db.modules.keys().filter(|m| calc::module_allowed(db, r, &l.setup.machine, m)).collect(),
                None => vec![],
            };
            json!({
                "allowed_modules": allowed,
                "recipe": l.recipe,
                "setup": l.setup,
                "machines": l.machines,
                "build": l.machines_ceil(),
                "inserters": inserter.and_then(|i| inserter::count(db, &self.config, i, l)),
                "inputs": flows(&l.inputs),
                "outputs": flows(&l.outputs),
                "effect": l.rates.effect,
                "crafts_per_sec": l.rates.crafts_per_sec,
                "electricity": l.electricity,
                "pollution": l.pollution,
                "fuel": l.fuel.as_ref().map(|f| json!({"item": f.item, "rate": f.rate})),
            })
        };
        json!({
            "lines": plan.lines.iter().map(line).collect::<Vec<_>>(),
            "imports": flows(&plan.imports),
            "outputs": flows(&plan.outputs),
            "surplus": flows(&plan.surplus),
            "electricity": plan.electricity,
            "electricity_made": plan.electricity_made,
            "pollution": plan.pollution,
            "graph": graph_json(&graph(plan), |_| false),
            "fuel": flows(&plan.fuel),
            "warnings": plan.warnings,
            "inserter": inserter,
        })
    }
}

fn graph_json(graph: &Graph, missing: impl Fn(&str) -> bool) -> Value {
    let node = |(i, node): (usize, &Node)| {
        let (kind, item) = match node {
            Node::Line(line) => return json!({"kind": "line", "line": line}),
            Node::Import(item) if missing(item) => ("missing", item),
            Node::Import(item) => ("import", item),
            Node::Goal(item) => ("goal", item),
            Node::Surplus(item) => ("surplus", item),
        };
        let rate: f64 = graph.links.iter().filter(|l| l.from == i || l.to == i).map(|l| l.rate).sum();
        json!({"kind": kind, "item": item, "rate": rate})
    };
    let link = |l: &crate::graph::Link| {
        let mut link = json!({"from": l.from, "to": l.to, "item": l.item, "rate": l.rate, "share": l.share});
        if l.missing > 0.0 {
            link["missing"] = json!(l.missing);
        }
        link
    };
    json!({
        "nodes": graph.nodes.iter().enumerate().map(node).collect::<Vec<_>>(),
        "links": graph.links.iter().map(link).collect::<Vec<_>>(),
    })
}

fn parse<T: serde::de::DeserializeOwned>(body: &str) -> Result<T> {
    serde_json::from_str(body).with_context(|| tr!("cannot parse the request"))
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).expect("header made of constants")
}

fn icon(dir: &Path, path: &str) -> Option<Vec<u8>> {
    let (kind, file) = path.split_once('/')?;
    let name = file.strip_suffix(".png")?;
    let safe = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
    if !safe || !ICON_KINDS.contains(&kind) {
        return None;
    }
    std::fs::read(dir.join(kind).join(file)).ok().or_else(|| built_in_icon(name).map(<[u8]>::to_vec))
}

fn built_in_icon(name: &str) -> Option<&'static [u8]> {
    BUILT_IN_ICONS.binary_search_by_key(&name, |(icon, _)| icon).ok().map(|at| BUILT_IN_ICONS[at].1)
}

fn flows(list: &[Flow]) -> Value {
    json!(list.iter().map(|f| json!({"item": f.item, "rate": f.rate})).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    static LOCK: Mutex<()> = Mutex::new(());

    struct Site {
        app: App,
        home: PathBuf,
        _lock: MutexGuard<'static, ()>,
    }

    impl Site {
        fn new() -> Site {
            let lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let home = std::env::temp_dir().join(format!("fac-web-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            // SAFETY: inside src only the tests with a Site read FAC_HOME, and each of them holds LOCK.
            unsafe { std::env::set_var("FAC_HOME", &home) };
            Site { app: App { dbs: Mutex::new(BTreeMap::new()), fonts: None, port: 0 }, home, _lock: lock }
        }

        fn get(&self, path: &str) -> Value {
            self.app.api(Method::Get, path, "").unwrap().unwrap()
        }

        fn post(&self, path: &str, body: Value) -> Result<Value> {
            Ok(self.app.api(Method::Post, path, &body.to_string())?.unwrap())
        }
    }

    impl Drop for Site {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }

    #[test]
    fn icon_path_stays_inside_the_folder() {
        let dir = std::env::temp_dir().join(format!("fac-web-icons-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("item")).unwrap();
        std::fs::write(dir.join("item/iron-plate.png"), b"png").unwrap();
        std::fs::write(dir.join("secret.png"), b"secret").unwrap();
        assert_eq!(icon(&dir, "item/iron-plate.png").unwrap(), b"png");
        for bad in ["item/../secret.png", "../secret.png", "item/%2e%2e/secret.png", "other/iron-plate.png", "item/.png"] {
            assert!(icon(&dir, bad).is_none(), "{bad}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn own_recipe_is_replaced_without_the_expansion() {
        let mut config = Config::default();
        config.recipes.insert("iron-plate".into(), "casting-iron".into());
        for (space_age, recipe) in [(true, "casting-iron"), (false, "iron-plate")] {
            let config = Config { space_age, ..config.clone() };
            let page = Page { dbs: localized(&cache::built_in(space_age)), config };
            assert_eq!(json!(page.own_recipes()), json!({"iron-plate": recipe}));
        }
    }

    #[test]
    fn inserters_on_the_page() {
        let site = Site::new();
        let state = site.get("/api/state");
        assert_eq!(state["inserters"]["fast-inserter"], json!({"hand": 1, "from_belt": 2.5, "to_belt": 2.5}));
        assert_eq!(state["hands"], json!({
            "inserter_hand": {"now": 1, "min": 1, "max": 4},
            "bulk_inserter_hand": {"now": 2, "min": 2, "max": 12},
        }));

        let plates = json!({
            "name": "Plates",
            "inserter": "stack-inserter",
            "goals": [{"item": "iron-plate", "amount": "15/s"}],
            "lines": [{"recipe": "iron-plate"}],
        });
        let saved = site.post("/api/workshop", json!({"workshop": plates})).unwrap();
        assert_eq!(saved["plan"]["inserter"], "stack-inserter");
        assert_eq!(saved["plan"]["lines"][0]["inserters"], json!({"input": 1, "output": 1, "total": 48}));

        site.post("/api/config", json!({"key": "space_age", "value": "false"})).unwrap();
        let saved = site.post("/api/workshop", json!({"workshop": plates, "old_name": "Plates"})).unwrap();
        assert_eq!(saved["workshop"]["inserter"], "stack-inserter");
        assert_eq!(saved["plan"]["inserter"], "inserter");
        assert_eq!(site.get("/api/state")["hands"]["inserter_hand"]["max"], 3);
    }

    #[test]
    fn places_in_the_crafting_menu() {
        let site = Site::new();
        let data = site.get("/api/data");
        let table = |name: &str| data["db"][name].as_object().unwrap();
        for (name, place) in table("items").iter().chain(table("recipes")) {
            assert!(place["subgroup"].is_string() && place["order"].is_u64(), "{name}: {place}");
            let group = &table("groups")[place["group"].as_str().unwrap()];
            assert!(group["title"].is_string() && group["order"].is_u64(), "{name}: {group}");
        }
        let cracking = &table("recipes")["light-oil-cracking"];
        assert_eq!((&cracking["group"], &cracking["subgroup"]), (&json!("intermediate-products"), &json!("fluid-recipes")));

        let title = |data: &Value| data["db"]["groups"]["intermediate-products"]["title"].clone();
        let russian = i18n::with(Lang::Ru, || site.get("/api/data"));
        assert_eq!(title(&data), "Intermediate products");
        assert_eq!(title(&russian), cache::built_in(true).translations[&Lang::Ru]["groups"]["intermediate-products"]);
    }

    #[test]
    fn power_plant_on_the_page() {
        let site = Site::new();
        assert_eq!(site.get("/api/state")["default_amount"], json!({"item": "1/s", "fluid": "100/s", "power": "10MW"}));

        let lines = ["power:steam-engine", "power:boiler", "pump:water"].map(|recipe| json!({"recipe": recipe}));
        let plant = json!({"name": "Plant", "goals": [{"item": "electricity", "amount": "40MW"}], "lines": lines});
        let saved = site.post("/api/workshop", json!({"workshop": plant})).unwrap();
        assert_eq!(saved["workshop"]["goals"][0]["amount"], "40MW");
        assert_eq!(saved["plan"]["outputs"], json!([{"item": "electricity", "rate": 40.0}]));
        assert_eq!((&saved["plan"]["electricity_made"], &saved["plan"]["electricity"]), (&json!(40e6), &json!(0.0)));
        assert_eq!(site.get("/api/state")["workshops"], json!([saved]));
    }

    #[test]
    fn amounts_in_wrong_units_are_refused() {
        let site = Site::new();
        let shop = |item: &str, amount: &str| json!({"name": "Shop", "goals": [{"item": item, "amount": amount}], "lines": []});
        site.post("/api/workshop", json!({"workshop": shop("iron-plate", "15/s")})).unwrap();
        let before = site.get("/api/state");
        for (item, amount, text) in [
            ("water", "1b", "\"Water\" is a fluid, its amount is set per second, for example 100/s"),
            ("electricity", "40/s", "\"Electricity\" is power, its amount is set in megawatts, for example 10MW"),
            ("iron-plate", "40MW", "\"Iron plate\" is not power, its amount is set per second, for example 15/s"),
        ] {
            for old_name in [json!(null), json!("Shop")] {
                let error = site.post("/api/workshop", json!({"workshop": shop(item, amount), "old_name": old_name})).unwrap_err();
                assert_eq!(format!("{error:#}"), text);
            }
        }
        assert_eq!(site.get("/api/state"), before);
    }

    #[test]
    fn missing_items_are_not_raw_materials() {
        let shop = |name: &str, item: &str, amount: &str, recipes: &[&str]| -> Workshop {
            let lines: Vec<Value> = recipes.iter().map(|r| json!({"recipe": r})).collect();
            serde_json::from_value(json!({"name": name, "goals": [{"item": item, "amount": amount}], "lines": lines})).unwrap()
        };
        let nodes = |graph: &Value| -> Vec<(String, String, f64)> {
            let text = |v: &Value| v.as_str().unwrap().to_string();
            let nodes = graph["nodes"].as_array().unwrap().iter().filter(|n| n["kind"] != "line");
            nodes.map(|n| (text(&n["kind"]), text(&n["item"]), n["rate"].as_f64().unwrap())).collect()
        };
        for space_age in [true, false] {
            let config = Config { space_age, ..Config::default() };
            let page = Page { dbs: localized(&cache::built_in(space_age)), config };
            let gears = shop("Gears", "iron-gear-wheel", "4/s", &["iron-gear-wheel"]);
            let plates = shop("Plates", "iron-plate", "5/s", &["iron-plate"]);
            let ore = shop("Ore", "iron-ore", "2/s", &["mine:iron-ore"]);

            let import = ("import".to_string(), "iron-plate".to_string(), 8.0);
            let missing = |rate: f64| ("missing".to_string(), "iron-plate".to_string(), rate);
            assert!(nodes(&page.solved(&gears)["plan"]["graph"]).contains(&import));
            assert!(nodes(&page.total(std::slice::from_ref(&gears))["graph"]).contains(&missing(8.0)));

            let all = page.total(&[gears, plates, ore])["graph"].clone();
            let lacks = |item: &str| -> Vec<(f64, f64)> {
                let links = all["links"].as_array().unwrap().iter().filter(|l| l["item"] == item);
                links.map(|l| (l["rate"].as_f64().unwrap(), l["missing"].as_f64().unwrap_or(0.0))).collect()
            };
            assert_eq!(lacks("iron-plate"), [(8.0, 3.0)]);
            assert_eq!(lacks("iron-ore"), [(5.0, 3.0)]);
            assert!(all["links"].as_array().unwrap().iter().all(|l| l["item"] != "coal" || l.get("missing").is_none()), "{all}");
            let all = nodes(&all);
            assert!(all.iter().all(|(_, item, _)| item != "iron-plate" && item != "iron-ore"), "{all:?}");
            assert!(all.iter().any(|(kind, item, _)| kind == "import" && item == "coal"), "{all:?}");

            let nobody = nodes(&page.total(&[shop("Empty", "iron-plate", "5/s", &[])])["graph"]);
            assert!(nobody.contains(&missing(5.0)) && nobody.contains(&("goal".into(), "iron-plate".into(), 5.0)), "{nobody:?}");
        }
    }

    #[test]
    fn built_in_icons_work_without_the_game() {
        let nowhere = Path::new("/nonexistent");
        for path in [
            "item/iron-plate.png", "recipe/iron-plate.png", "entity/electric-furnace.png", "fluid/water.png", "item/coal.png",
            "item/electricity.png", "item/heat.png",
        ] {
            assert!(icon(nowhere, path).unwrap().starts_with(b"\x89PNG"), "{path}");
        }
        assert!(icon(nowhere, "item/no-such-item.png").is_none());
        let db = cache::built_in(true);
        for (name, bytes) in BUILT_IN_ICONS {
            assert!(built_in_icon(name) == Some(*bytes), "{name}");
            assert!(db.items.contains_key(*name) || db.recipes.contains_key(*name), "{name}");
        }
    }
}
