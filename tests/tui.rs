use fac::cache;
use fac::config::{self, Config, Unit};
use fac::data::{Beacon, Belt, Db, Effect, Energy, Ingredient, Inserter, Item, Machine, Module, Product, Quality, Recipe, RecipeKind};
use fac::tui::{App, Focus};
use fac::workshop::{self, Amount, Goal, Workshop};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::sync::{Mutex, MutexGuard};

static LOCK: Mutex<()> = Mutex::new(());

struct Home {
    dir: std::path::PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl Home {
    fn new() -> Home {
        let lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("fac-tui-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: every test in this file holds LOCK, nothing reads the variable in parallel.
        unsafe { std::env::set_var("FAC_HOME", &dir) };
        assert_eq!(config::home(), dir);
        Home { dir, _lock: lock }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn effects() -> Vec<String> {
    ["speed", "productivity", "consumption", "pollution", "quality"].map(String::from).to_vec()
}

fn db() -> Db {
    let mut db = Db { game_version: "2.1.28".into(), ..Default::default() };
    for (name, title, fuel) in [
        ("iron-ore", "Iron ore", 0.0),
        ("iron-plate", "Iron plate", 0.0),
        ("iron-gear-wheel", "Iron gear wheel", 0.0),
        ("molten-iron", "Molten iron", 0.0),
        ("coal", "Coal", 4e6),
    ] {
        db.items.insert(
            name.into(),
            Item {
                title: title.into(),
                fluid: name == "molten-iron",
                fuel_value: fuel,
                fuel_categories: if fuel > 0.0 { vec!["chemical".into()] } else { vec![] },
                ..Default::default()
            },
        );
    }
    let mut recipe = |name: &str, title: &str, kind, category: &str, time, input: Option<(&str, f64)>, output: (&str, f64)| {
        db.recipes.insert(
            name.into(),
            Recipe {
                title: title.into(),
                kind,
                categories: vec![category.into()],
                time,
                inputs: input
                    .map(|(item, amount)| Ingredient { item: item.into(), amount })
                    .into_iter()
                    .collect(),
                outputs: vec![Product { item: output.0.into(), amount: output.1, bonus_amount: output.1 }],
                allow_productivity: true,
                allow_speed: true,
                allow_consumption: true,
                max_productivity: 3.0,
                emissions: 1.0,
                ..Default::default()
            },
        );
    };
    use RecipeKind::*;
    recipe("iron-plate", "Iron plate", Craft, "smelting", 3.2, Some(("iron-ore", 1.0)), ("iron-plate", 1.0));
    recipe("casting-iron", "Casting iron", Craft, "metallurgy", 3.2, Some(("molten-iron", 20.0)), ("iron-plate", 2.0));
    recipe("iron-gear-wheel", "Iron gear wheel", Craft, "crafting", 0.5, Some(("iron-plate", 2.0)), ("iron-gear-wheel", 1.0));
    recipe("mine:iron-ore", "Mining: Iron ore", Mining, "mining:basic-solid", 1.0, None, ("iron-ore", 1.0));

    let mut machine = |name: &str, title: &str, speed, category: &str, slots, power, burner: bool| {
        db.machines.insert(
            name.into(),
            Machine {
                title: title.into(),
                speed,
                categories: vec![category.into()],
                module_slots: slots,
                power,
                energy: if burner {
                    Energy::Burner { categories: vec!["chemical".into()], effectivity: 1.0 }
                } else {
                    Energy::Electric { drain: power / 30.0 }
                },
                allowed_effects: effects(),
                uses_modules: slots > 0,
                uses_beacons: slots > 0,
                ..Default::default()
            },
        );
    };
    machine("stone-furnace", "Stone furnace", 1.0, "smelting", 0, 90e3, true);
    machine("steel-furnace", "Steel furnace", 2.0, "smelting", 0, 90e3, true);
    machine("electric-furnace", "Electric furnace", 2.0, "smelting", 2, 180e3, false);
    machine("assembling-machine-2", "Assembling machine 2", 0.75, "crafting", 2, 150e3, false);
    machine("foundry", "Foundry", 4.0, "metallurgy", 4, 2500e3, false);
    machine("electric-mining-drill", "Electric mining drill", 0.5, "mining:basic-solid", 3, 90e3, false);

    let mut module = |name: &str, title: &str, category: &str, effect| {
        let module = Module { title: title.into(), category: category.into(), tier: 3, effect };
        db.modules.insert(name.into(), module);
    };
    module("speed-module-3", "Speed module 3", "speed", Effect { speed: 0.5, consumption: 0.7, ..Default::default() });
    module(
        "productivity-module-3",
        "Productivity module 3",
        "productivity",
        Effect { speed: -0.15, productivity: 0.1, consumption: 0.8, ..Default::default() },
    );
    db.beacons.insert(
        "beacon".into(),
        Beacon {
            title: "Beacon".into(),
            module_slots: 2,
            power: 480e3,
            effectivity: 1.5,
            effectivity_per_level: 0.2,
            profile: vec![1.0, 0.707, 0.5773, 0.5, 0.4472, 0.4082, 0.3779, 0.3535],
            count_same_type: true,
            allowed_effects: vec!["speed".into(), "consumption".into(), "pollution".into()],
        },
    );
    for (name, title, speed) in [("transport-belt", "Transport belt", 15.0), ("fast-transport-belt", "Fast transport belt", 30.0)] {
        db.belts.insert(name.into(), Belt { title: title.into(), speed });
    }
    let inserter = Inserter { title: "Inserter".into(), swing: 70.0, hand: 1, max_hand: 4, bulk: false, belt_stack: 1 };
    db.inserters.insert("inserter".into(), inserter);
    for (name, title, level) in [("normal", "Normal", 0), ("uncommon", "Uncommon", 1), ("rare", "Rare", 2)] {
        db.qualities.insert(
            name.into(),
            Quality {
                title: title.into(),
                level,
                module_multiplier: 1.0 + 0.3 * level as f64,
                beacon_power_multiplier: 1.0,
            },
        );
    }
    db
}

fn app() -> App {
    App::new(db(), Config::load().unwrap()).unwrap()
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn typing(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

fn enter(app: &mut App, text: &str) {
    typing(app, text);
    press(app, KeyCode::Enter);
}

fn screen(app: &mut App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height)
        .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect::<String>().trim_end().to_string() + "\n")
        .collect()
}

fn plates() -> App {
    let mut app = app();
    press(&mut app, KeyCode::Char('n'));
    enter(&mut app, "iron plat");
    enter(&mut app, "15/s");
    assert_eq!(app.workshops().len(), 1, "{:?}", app.status());
    app
}

#[test]
fn empty_state_explains_what_to_do() {
    let _home = Home::new();
    let mut app = app();
    for (w, h) in [(80, 24), (140, 40)] {
        let text = screen(&mut app, w, h);
        assert!(text.contains("No workshops yet"), "{text}");
        assert!(text.contains("n new workshop"), "{text}");
    }
}

#[test]
fn workshop_from_keyboard_is_saved_and_shown() {
    let _home = Home::new();
    let mut app = plates();
    assert_eq!(app.focus(), Focus::Lines);
    let saved = workshop::load_all().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].goals[0].item, "iron-plate");
    assert_eq!(saved[0].goals[0].amount, Amount::PerSecond(15.0));
    for (w, h) in [(80, 24), (140, 40)] {
        let text = screen(&mut app, w, h);
        for part in ["Steel furnace", "24", "Iron ore", "15/s", "Fuel: Coal", "Imports", "Output"] {
            assert!(text.contains(part), "{w}x{h}: no \"{part}\"\n{text}");
        }
    }
}

#[test]
fn commands_work_in_russian_layout() {
    let _home = Home::new();
    let mut app = app();
    press(&mut app, KeyCode::Char('т')); // n
    enter(&mut app, "iron plat");
    enter(&mut app, "1конв");
    assert_eq!(app.workshops()[0].goals[0].amount, Amount::Belts(1.0));
    press(&mut app, KeyCode::Char('ь')); // m
    enter(&mut app, "electric");
    assert_eq!(app.workshops()[0].lines[0].machine.as_deref(), Some("electric-furnace"));
    press(&mut app, KeyCode::Char('Ы')); // s
    assert!(screen(&mut app, 80, 24).contains("Defaults for all workshops"));
    press(&mut app, KeyCode::Char('й'));
    assert!(!app.should_quit());
    press(&mut app, KeyCode::Char('й'));
    assert!(app.should_quit());
}

#[test]
fn bad_amount_is_reported_and_can_be_fixed() {
    let _home = Home::new();
    let mut app = app();
    press(&mut app, KeyCode::Char('n'));
    enter(&mut app, "iron plat");
    for bad in ["", "many", "0", "-5"] {
        app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        enter(&mut app, bad);
        assert!(app.status().is_some(), "\"{bad}\" passed without an error");
        assert!(app.workshops().is_empty());
        assert!(screen(&mut app, 80, 24).contains("Iron plate"), "the window closed after \"{bad}\"");
    }
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    enter(&mut app, "15/s");
    assert_eq!(app.workshops().len(), 1);
}

#[test]
fn power_plant_from_the_keyboard() {
    let _home = Home::new();
    let mut app = App::new(cache::built_in(true), Config::load().unwrap()).unwrap();
    press(&mut app, KeyCode::Char('n'));
    enter(&mut app, "electr");
    assert!(screen(&mut app, 80, 24).contains("40MW megawatts"));
    enter(&mut app, "40/s");
    let error = "\"Electricity\" is power, its amount is set in megawatts, for example 10MW";
    assert_eq!(app.status(), Some(error));
    assert!(app.workshops().is_empty() && screen(&mut app, 80, 24).contains("40MW megawatts"));
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    enter(&mut app, "40mw");
    let saved = workshop::load_all().unwrap();
    assert_eq!((saved[0].goals[0].amount, saved[0].lines[0].recipe.as_str()), (Amount::Megawatts(40.0), "power:steam-engine"));
    press(&mut app, KeyCode::Char('c'));
    for (w, h) in [(80, 24), (140, 40)] {
        let text = screen(&mut app, w, h);
        for part in ["Electricity  40 MW ", "Steam engine", "45", "Electricity made: 40 MW", "Fuel: Coal 10/s"] {
            assert!(text.contains(part), "{w}x{h}: no \"{part}\"\n{text}");
        }
    }
    let mut own = workshop::load_all().unwrap().remove(0);
    own.goals[0].amount = Amount::Machines(40.0);
    workshop::save(&own).unwrap();
    let mut app = App::new(cache::built_in(true), Config::load().unwrap()).unwrap();
    let text = screen(&mut app, 140, 40);
    assert!(text.contains("40 machines = 36 MW"), "{text}");
    while app.focus() != Focus::Lines {
        press(&mut app, KeyCode::Tab);
    }
    press(&mut app, KeyCode::Char('r'));
    let text = screen(&mut app, 140, 40);
    assert!(text.contains("60 Steam 500°C -> 5.82 MJ Electricity"), "{text}");

    own.goals[0] = Goal { item: "heat".into(), amount: Amount::Megawatts(412.4) };
    own.lines[0].recipe = "power:nuclear-reactor".into();
    workshop::save(&own).unwrap();
    let mut app = App::new(cache::built_in(true), Config::load().unwrap()).unwrap();
    let text = screen(&mut app, 80, 24);
    assert!(text.contains("412.4 MW+"), "the unit is cut\n{text}");
}

#[test]
fn machine_quality_modules_and_beacons() {
    let _home = Home::new();
    let mut app = plates();
    press(&mut app, KeyCode::Char('o'));
    assert!(app.status().unwrap().contains("no module slots"), "{:?}", app.status());

    press(&mut app, KeyCode::Char('m'));
    typing(&mut app, "electric");
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Enter);
    let line = &app.workshops()[0].lines[0];
    assert_eq!((line.machine.as_deref(), line.quality.as_deref()), (Some("electric-furnace"), Some("uncommon")));

    press(&mut app, KeyCode::Char('0'));
    press(&mut app, KeyCode::Char('m'));
    enter(&mut app, "electric");
    press(&mut app, KeyCode::Char('o'));
    enter(&mut app, "productivity 3");
    press(&mut app, KeyCode::Char('b'));
    enter(&mut app, "speed 3");
    press(&mut app, KeyCode::Enter);
    let line = &app.workshops()[0].lines[0];
    let modules = line.modules.as_ref().unwrap();
    assert_eq!((modules[0].name.as_str(), modules[0].count), ("productivity-module-3", 2));
    let beacons = line.beacons.as_ref().unwrap();
    assert_eq!((beacons[0].count, beacons[0].modules[0].count), (8, 2));
    let text = screen(&mut app, 140, 40);
    for part in ["2xP3", "8:2xS3", "4.05", "12.5", "without beacons"] {
        assert!(text.contains(part), "no \"{part}\"\n{text}");
    }

    press(&mut app, KeyCode::Char('o'));
    enter(&mut app, "by hand");
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    enter(&mut app, "5p3");
    assert!(app.status().is_some());
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    enter(&mut app, "1p3,1s3");
    assert_eq!(app.workshops()[0].lines[0].modules.as_ref().unwrap().len(), 2);

    press(&mut app, KeyCode::Char('m'));
    enter(&mut app, "steel");
    let line = &app.workshops()[0].lines[0];
    assert_eq!((line.modules.clone(), line.beacons.clone()), (None, None));
}

#[test]
fn imports_chain_recipe_and_delete() {
    let _home = Home::new();
    let mut app = app();
    press(&mut app, KeyCode::Char('n'));
    enter(&mut app, "gear wheel");
    enter(&mut app, "10x");
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.focus(), Focus::Imports);
    press(&mut app, KeyCode::Enter);
    let recipes = |app: &App| app.workshops()[0].lines.iter().map(|l| l.recipe.clone()).collect::<Vec<_>>();
    assert_eq!(recipes(&app), ["iron-gear-wheel", "iron-plate"]);
    press(&mut app, KeyCode::Char('c'));
    assert_eq!(recipes(&app), ["iron-gear-wheel", "iron-plate", "mine:iron-ore"]);
    assert!(screen(&mut app, 80, 24).contains("Nothing to import"));

    press(&mut app, KeyCode::BackTab);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char('r'));
    enter(&mut app, "casting");
    assert_eq!(recipes(&app)[1], "casting-iron");
    press(&mut app, KeyCode::Char('d'));
    assert_eq!(recipes(&app), ["iron-gear-wheel", "mine:iron-ore"]);
}

#[test]
fn goals_rename_and_delete_workshop() {
    let _home = Home::new();
    let mut app = plates();
    press(&mut app, KeyCode::Char('g'));
    enter(&mut app, "gear wheel");
    enter(&mut app, "2/s");
    assert_eq!(app.workshops()[0].goals.len(), 2);
    assert_eq!(app.workshops()[0].lines.len(), 2);
    press(&mut app, KeyCode::BackTab);
    assert_eq!(app.focus(), Focus::Goals);
    press(&mut app, KeyCode::Enter);
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    enter(&mut app, "2b");
    assert_eq!(app.workshops()[0].goals[0].amount, Amount::Belts(2.0));
    press(&mut app, KeyCode::Char('d'));
    assert_eq!(app.workshops()[0].goals.len(), 1);

    press(&mut app, KeyCode::BackTab);
    assert_eq!(app.focus(), Focus::Shops);
    for name in ["Smelting", "smelting"] {
        press(&mut app, KeyCode::Char('r'));
        app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        enter(&mut app, name);
        let saved = workshop::load_all().unwrap();
        assert_eq!(saved.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), [name], "{:?}", app.status());
    }

    press(&mut app, KeyCode::Char('d'));
    press(&mut app, KeyCode::Char('н'));
    assert_eq!(workshop::load_all().unwrap().len(), 1);
    press(&mut app, KeyCode::Char('d'));
    press(&mut app, KeyCode::Enter);
    assert!(workshop::load_all().unwrap().is_empty());
    assert!(screen(&mut app, 80, 24).contains("No workshops yet"));
}

fn clear(app: &mut App) {
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
}

fn names() -> Vec<String> {
    workshop::load_all().unwrap().into_iter().map(|w| w.name).collect()
}

#[test]
fn name_of_dots_is_not_lost() {
    let _home = Home::new();
    let mut app = plates();
    press(&mut app, KeyCode::BackTab);
    press(&mut app, KeyCode::BackTab);
    press(&mut app, KeyCode::Char('r'));
    clear(&mut app);
    enter(&mut app, "...");
    assert_eq!(names(), ["..."], "{:?}", app.status());
    workshop::save(&Workshop { name: "..hidden".into(), ..Default::default() }).unwrap();
    assert_eq!(names(), ["...", "..hidden"]);
    assert_eq!(workshop::unique_name(&workshop::load_all().unwrap(), "."), ". 2");
}

#[test]
fn settings_changed_outside_are_kept() {
    let home = Home::new();
    let mut app = App::new(Db { space_age: true, ..db() }, Config::load().unwrap()).unwrap();
    press(&mut app, KeyCode::Char('s'));
    assert!(screen(&mut app, 80, 24).contains("Stack height on a belt"));
    let mut outside = Config::load().unwrap();
    outside.belt = "fast-transport-belt".into();
    outside.space_age = false;
    outside.save().unwrap();

    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    enter(&mut app, "stone");
    let saved = Config::load().unwrap();
    assert_eq!((saved.furnace.as_str(), saved.belt.as_str(), saved.space_age), ("stone-furnace", "fast-transport-belt", false));
    assert_eq!(app.config().belt, "fast-transport-belt");
    assert!(!screen(&mut app, 80, 24).contains("Stack height on a belt"));

    std::fs::write(home.dir.join("config.toml"), "belt = ").unwrap();
    press(&mut app, KeyCode::Enter);
    enter(&mut app, "steel");
    assert!(app.status().unwrap().starts_with("the settings were not saved: error in "), "{:?}", app.status());
    assert_eq!(app.config().furnace, "stone-furnace");
    assert_eq!(std::fs::read_to_string(home.dir.join("config.toml")).unwrap(), "belt = ");
}

#[test]
fn workshops_changed_outside_are_kept() {
    let _home = Home::new();
    let mut app = app();
    let outside = |name: &str, goals: &[&str]| {
        let goals = goals.iter().map(|item| Goal { item: item.to_string(), amount: Amount::PerSecond(1.0) }).collect();
        workshop::save(&Workshop { name: name.into(), goals, ..Default::default() }).unwrap();
    };
    outside("Iron plate", &["iron-plate"]);
    press(&mut app, KeyCode::Char('n'));
    enter(&mut app, "iron plat");
    enter(&mut app, "15/s");
    assert_eq!(names(), ["Iron plate", "Iron plate 2"]);
    assert_eq!(app.workshops(), workshop::load_all().unwrap());
    assert!(screen(&mut app, 80, 24).contains("24"));

    outside("Iron plate", &["coal"]);
    press(&mut app, KeyCode::Char('g'));
    enter(&mut app, "gear wheel");
    enter(&mut app, "2/s");
    assert_eq!(app.workshops(), workshop::load_all().unwrap());
    assert_eq!(app.workshops()[0].goals[0].item, "coal");
    assert_eq!(app.workshops()[1].goals.len(), 2);

    press(&mut app, KeyCode::BackTab);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    clear(&mut app);
    typing(&mut app, "7/s");
    outside("Iron plate 2", &["iron-gear-wheel"]);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.status(), Some("the workshop was changed outside, repeat the change"));
    assert_eq!(app.workshops(), workshop::load_all().unwrap());
    assert_eq!(app.workshops()[1].goals[0].amount, Amount::PerSecond(1.0));
    press(&mut app, KeyCode::Enter);
    clear(&mut app);
    enter(&mut app, "7/s");
    assert_eq!(workshop::load_all().unwrap()[1].goals[0].amount, Amount::PerSecond(7.0), "{:?}", app.status());

    workshop::delete("Iron plate 2").unwrap();
    press(&mut app, KeyCode::Char('d'));
    assert_eq!(app.status(), Some("the workshop was deleted or renamed outside"));
    assert_eq!(names(), ["Iron plate"]);
    assert_eq!(app.workshops().len(), 1);
}

#[test]
fn failed_save_changes_nothing() {
    let home = Home::new();
    let mut app = plates();
    let workshops = home.dir.join("workshops");
    let blocked = workshops.join("iron plate.tmp");
    std::fs::create_dir(&blocked).unwrap();
    press(&mut app, KeyCode::Char('c'));
    assert!(app.status().unwrap().starts_with("the workshop was not saved: cannot write "), "{:?}", app.status());
    assert_eq!(app.workshops()[0].lines.len(), 1);
    std::fs::remove_dir(&blocked).unwrap();
    press(&mut app, KeyCode::Char('c'));
    assert!(app.workshops()[0].lines.len() > 1, "{:?}", app.status());

    std::fs::create_dir(home.dir.join("config.tmp")).unwrap();
    press(&mut app, KeyCode::Char('s'));
    press(&mut app, KeyCode::Enter);
    assert!(app.status().unwrap().starts_with("the settings were not saved: cannot write "), "{:?}", app.status());
    assert!(app.config().space_age);
}

#[test]
fn settings_change_plans_and_are_saved() {
    let _home = Home::new();
    let mut app = plates();
    press(&mut app, KeyCode::Char('s'));
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    enter(&mut app, "stone");
    assert_eq!(Config::load().unwrap().furnace, "stone-furnace");
    press(&mut app, KeyCode::Esc);
    assert!(screen(&mut app, 80, 24).contains("48"));

    press(&mut app, KeyCode::Char('s'));
    press(&mut app, KeyCode::Char('o'));
    enter(&mut app, "electric furnace");
    enter(&mut app, "productivity 3");
    assert_eq!(Config::load().unwrap().modules["electric-furnace"], "P3", "{:?}", app.status());
    press(&mut app, KeyCode::Char('b'));
    enter(&mut app, "electric furnace");
    enter(&mut app, "speed 3");
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    enter(&mut app, "hundred");
    assert!(app.status().is_some());
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    enter(&mut app, "8");
    assert_eq!(Config::load().unwrap().beacons["electric-furnace"], "8S3", "{:?}", app.status());
    let text = screen(&mut app, 80, 24);
    assert!(text.contains("Modules: Electric furnace"), "{text}");
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('m'));
    enter(&mut app, "electric");
    assert!(screen(&mut app, 140, 40).contains("8:2xS3"));
}

#[test]
fn every_screen_survives_any_size() {
    let _home = Home::new();
    let mut app = plates();
    press(&mut app, KeyCode::Char('c'));
    let sizes = [(1, 1), (20, 5), (59, 15), (60, 16), (80, 24), (109, 20), (140, 40), (250, 70)];
    for open in ["", "n", "s", "m", "?", "g"] {
        typing(&mut app, open);
        for (w, h) in sizes {
            screen(&mut app, w, h);
        }
        press(&mut app, KeyCode::Esc);
        if open == "s" {
            assert!(screen(&mut app, 80, 24).contains("Recipes"));
        }
    }
}

#[test]
fn ctrl_c_quits_from_any_window() {
    let _home = Home::new();
    for c in ['c', 'с'] {
        let mut app = app();
        press(&mut app, KeyCode::Char('n'));
        app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
        assert!(app.should_quit());
    }
}

#[test]
fn space_age_can_be_turned_off() {
    let home = Home::new();
    let mut with = db();
    with.space_age = true;
    let mut without = db();
    without.recipes.remove("casting-iron");
    without.qualities.retain(|name, _| name == "normal");
    std::fs::write(home.dir.join("data.json"), serde_json::to_string(&with).unwrap()).unwrap();
    std::fs::write(home.dir.join("data-without-space-age.json"), serde_json::to_string(&without).unwrap()).unwrap();

    let mut app = App::new(with, Config::load().unwrap()).unwrap();
    press(&mut app, KeyCode::Char('n'));
    enter(&mut app, "iron plat");
    enter(&mut app, "15/s");
    press(&mut app, KeyCode::Char('s'));
    assert!(screen(&mut app, 80, 24).contains("Stack height on a belt"));
    press(&mut app, KeyCode::Enter);
    assert!(!Config::load().unwrap().space_age);
    let text = screen(&mut app, 80, 24);
    assert!(text.contains("Recipes without Space Age") && !text.contains("Stack height on a belt"), "{text}");

    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('m'));
    assert!(!screen(&mut app, 80, 24).contains("Quality:"));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('r'));
    assert!(app.status().unwrap().contains("no other recipes"));

    press(&mut app, KeyCode::Char('s'));
    press(&mut app, KeyCode::Enter);
    assert!(Config::load().unwrap().space_age);
    assert!(screen(&mut app, 80, 24).contains("Stack height on a belt"));
}

#[test]
fn workshops_keep_their_order_and_icon() {
    let _home = Home::new();
    for name in ["Coal", "Gears", "Plates"] {
        workshop::save(&Workshop { name: name.into(), icon: Some("coal".into()), ..Default::default() }).unwrap();
    }
    assert_eq!(names(), ["Coal", "Gears", "Plates"]);
    workshop::reorder(&["Plates".into(), "Coal".into()]).unwrap();
    assert_eq!(names(), ["Plates", "Coal", "Gears"]);

    let mut app = app();
    press(&mut app, KeyCode::Char('r'));
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    enter(&mut app, "Smelting");
    press(&mut app, KeyCode::Char('n'));
    enter(&mut app, "gear wheel");
    enter(&mut app, "900/m");
    let shown: Vec<&str> = app.workshops().iter().map(|w| w.name.as_str()).collect();
    assert_eq!(shown, ["Smelting", "Coal", "Gears", "Iron gear wheel"]);
    assert_eq!(names(), shown);
    let saved = workshop::load_all().unwrap();
    assert_eq!(saved[0].icon.as_deref(), Some("coal"));
    assert_eq!(saved[3].goals[0].amount, Amount::PerMinute(900.0));
}

#[test]
fn own_inserter_survives_a_change_in_the_terminal() {
    let _home = Home::new();
    drop(plates());
    let file = config::home().join("workshops/iron plate.toml");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("inserter"));

    let mut own = workshop::load_all().unwrap().remove(0);
    own.inserter = Some("fast-inserter".into());
    workshop::save(&own).unwrap();
    let mut app = app();
    while app.focus() != Focus::Lines {
        press(&mut app, KeyCode::Tab);
    }
    press(&mut app, KeyCode::Char('m'));
    enter(&mut app, "electric");
    assert_eq!(app.workshops()[0].lines[0].machine.as_deref(), Some("electric-furnace"));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("inserter = \"fast-inserter\"") && text.contains("electric-furnace"), "{text}");
}

#[test]
fn unit_of_a_new_goal() {
    let mut config = Config::default();
    let amounts = |config: &Config| {
        [(false, false), (true, false), (false, true)]
            .map(|(fluid, power)| config.default_amount(&Item { fluid, power, ..Default::default() }).to_string())
    };
    assert_eq!(amounts(&config), ["1/s", "100/s", "10MW"]);
    for (text, unit, want) in [
        ("minute", Unit::Minute, ["60/m", "6000/m", "10MW"]),
        ("belt", Unit::Belt, ["1b", "100/s", "10MW"]),
        ("machine", Unit::Machine, ["1x", "1x", "1x"]),
        ("", Unit::Second, ["1/s", "100/s", "10MW"]),
    ] {
        config.set(&db(), "unit", text).unwrap();
        assert_eq!(config.unit, unit);
        assert_eq!(amounts(&config), want);
        for amount in want {
            assert_eq!(amount.parse::<Amount>().unwrap().to_string(), amount);
        }
    }
    assert!(config.set(&db(), "unit", "hour").is_err());
}

#[test]
fn recipes_are_built_in() {
    let home = Home::new();
    let data = home.dir.join("data.json");
    assert!(!data.exists() && !cache::is_unreadable(true));
    assert!(cache::load(true).recipes.contains_key("casting-iron"));
    assert!(!cache::load(false).recipes.contains_key("casting-iron"));

    std::fs::write(&data, r#"{"game_version": "2.0.0"}"#).unwrap();
    assert!(cache::is_unreadable(true));
    assert!(cache::load(true).recipes.contains_key("casting-iron"));

    std::fs::write(&data, serde_json::to_string(&db()).unwrap()).unwrap();
    assert!(!cache::is_unreadable(true));
    assert_eq!(cache::load(true).recipes.len(), db().recipes.len());
}
