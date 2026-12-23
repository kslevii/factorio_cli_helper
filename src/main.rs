use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use fac::cache;
use fac::config::{Config, find_one, parse_beacons, parse_modules, recipe_of};
use fac::data::{Db, Kind};
use fac::workshop::{self, Amount, Workshop};
use fac::{game, report, save, solve, tui, web};
use std::path::PathBuf;

/// Production calculator for Factorio. Without arguments opens the workshops in full screen.
///
/// fac iron plate 15/s
/// fac electronic-circuit 1b --all
/// fac "iron plate" 1b -m electric-furnace -M p3 -b 8s3
#[derive(Parser)]
#[command(name = "fac", version, verbatim_doc_comment, args_conflicts_with_subcommands = true)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Item and amount: 15/s, 900/m, 1b (belt), 10x (machines). Without an amount: one belt
    #[arg(value_name = "ITEM AMOUNT")]
    query: Vec<String>,

    /// Calculate the whole chain down to raw materials
    #[arg(short, long)]
    all: bool,

    /// Comma-separated items that are brought in ready-made (together with --all)
    #[arg(short, long, value_delimiter = ',', requires = "all")]
    import: Vec<String>,

    /// Recipe for the item if there are several
    #[arg(short, long)]
    recipe: Option<String>,

    /// Machine
    #[arg(short, long)]
    machine: Option<String>,

    /// Modules: p3 (all slots), 2p3,2s3, p3@legendary
    #[arg(short = 'M', long)]
    modules: Option<String>,

    /// Beacons: 8s3 (8 beacons with speed module 3), 4s3,4s2
    #[arg(short, long)]
    beacons: Option<String>,

    /// Save as a workshop
    #[arg(short, long, value_name = "NAME")]
    save: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Read the recipes from the game again (after an update or a change of mods)
    Sync,
    /// Open the workshops in the browser with icons from the game
    Web {
        #[arg(short, long, default_value_t = 8067)]
        port: u16,
        /// Do not open the browser
        #[arg(long)]
        no_open: bool,
    },
    /// List the workshops
    List,
    /// Show a workshop
    Show { name: String },
    /// Show the settings
    Config,
    /// Change a setting: fac set furnace electric-furnace, fac set space_age off
    Set {
        key: String,
        /// Empty or "-": reset
        #[arg(default_value = "", allow_hyphen_values = true)]
        value: String,
    },
    /// Statistics of a save (the newest by default)
    Save {
        /// Part of the save name or a path to the file
        name: Option<String>,
        /// List the saves
        #[arg(short, long)]
        list: bool,
        /// Rows in each table
        #[arg(short, long, default_value_t = 15)]
        top: usize,
        /// All data as JSON
        #[arg(long)]
        json: bool,
        /// Copy the research bonuses from the save to the calculator settings
        #[arg(long)]
        use_bonuses: bool,
    },
}

fn main() {
    if let Err(e) = run(Cli::parse()) {
        eprintln!("Error: {e:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    let mut config = Config::load()?;
    match &cli.command {
        Some(Command::Sync) => {
            let db = sync(&config)?;
            cache::forget(!config.space_age);
            println!(
                "Factorio {}: {} recipes, {} machines, {} modules",
                db.game_version,
                db.recipes.len(),
                db.machines.len(),
                db.modules.len()
            );
            if web::icons_dir().exists() {
                sync_icons(&config)?;
            }
        }
        Some(Command::Web { port, no_open }) => {
            let db = load_db(&config)?;
            if !web::icons_dir().exists()
                && let Err(e) = sync_icons(&config)
            {
                eprintln!("No icons: {e:#}");
            }
            web::run(db, config, *port, !no_open)?;
        }
        Some(Command::List) => {
            let all = workshop::load_all()?;
            if all.is_empty() {
                println!("No workshops yet. Run fac and press n.");
            }
            let db = load_db(&config)?;
            for w in all {
                let goals: Vec<String> =
                    w.goals.iter().map(|g| format!("{} {}", db.title(&g.item), g.amount.label())).collect();
                println!("{}: {}", w.name, goals.join(", "));
            }
        }
        Some(Command::Show { name }) => {
            let db = load_db(&config)?;
            let all = workshop::load_all()?;
            let query = name.to_lowercase();
            let found = all
                .iter()
                .find(|w| w.name.to_lowercase() == query)
                .or_else(|| all.iter().find(|w| w.name.to_lowercase().contains(&query)))
                .with_context(|| format!("no workshop \"{name}\""))?;
            print_plan(&db, &config, found);
        }
        Some(Command::Config) => {
            println!("{}\n", Config::path().display());
            print!("{}", toml::to_string_pretty(&config)?);
        }
        Some(Command::Set { key, value }) => {
            // These settings must work even when the game data cannot be read.
            let db = if ["space_age", "factorio"].contains(&key.as_str()) { Db::default() } else { load_db(&config)? };
            let before = config.space_age;
            config.set(&db, key, value)?;
            if config.space_age != before && !load_db(&config)?.space_age && config.space_age {
                println!("Space Age is not enabled in the game, recipes stay without it.");
            }
            config.save()?;
            println!("Saved to {}", Config::path().display());
        }
        Some(Command::Save { name, list, top, json, use_bonuses }) => {
            let install = game::find_install(&config)?;
            let saves = save::list(&install)?;
            if *list {
                for s in &saves {
                    println!("{}  ({} MB)", s.name, report::num(s.size as f64 / 1e6));
                }
                return Ok(());
            }
            let (title, path) = pick_save(&saves, name.as_deref())?;
            let db = load_db(&Config { space_age: true, ..config.clone() })?;
            eprintln!("Reading a copy of the save \"{title}\"...");
            let stats = save::scan(&install, &path)?;
            if *json {
                println!("{}", serde_json::to_string_pretty(&stats)?);
            } else {
                print!("{}", save::render(&db, &title, &stats, *top));
            }
            if *use_bonuses {
                config.research = stats.bonuses.clone();
                config.save()?;
                eprintln!("Research bonuses are written to the settings.");
            }
        }
        None if cli.query.is_empty() => {
            if cli.all || cli.recipe.is_some() || cli.machine.is_some() || cli.modules.is_some()
                || cli.beacons.is_some() || cli.save.is_some()
            {
                bail!("no item given, for example: fac iron plate 15/s");
            }
            let db = load_db(&config)?;
            tui::run(db, config)?;
        }
        None => quick(&cli, &config)?,
    }
    Ok(())
}

fn quick(cli: &Cli, config: &Config) -> Result<()> {
    let db = load_db(config)?;
    let (words, amount) = match cli.query.split_last() {
        Some((last, rest)) if last.starts_with(|c: char| c.is_ascii_digit()) && !rest.is_empty() => {
            (rest, Some(last.parse::<Amount>()?))
        }
        _ => (&cli.query[..], None),
    };
    let item = find_one(&db, Kind::Item, &words.join(" "))?;
    let amount = amount.unwrap_or(if db.items[&item].fluid { Amount::PerSecond(100.0) } else { Amount::Belts(1.0) });

    let mut w = Workshop::single(&db, config, &item, amount)?;
    let line = &mut w.lines[0];
    if let Some(r) = &cli.recipe {
        line.recipe = recipe_of(&db, &item, r)?;
    }
    if let Some(m) = &cli.machine {
        let can = db.machines_for(&line.recipe);
        let found = db.search(Kind::Machine, m).into_iter().find(|x| can.contains(x));
        line.machine = Some(found.with_context(|| {
            let names: Vec<String> = can.iter().map(|x| format!("{x} ({})", db.title(x))).collect();
            format!("machine \"{m}\" cannot run \"{}\". Available: {}", db.title(&line.recipe), names.join(", "))
        })?);
    }
    let setup = line.resolve(&db, config).with_context(|| format!("no machine can run \"{}\"", db.title(&line.recipe)))?;
    if let Some(m) = &cli.modules {
        let slots = if db.machines[&setup.machine].uses_modules { db.machines[&setup.machine].module_slots } else { 0 };
        if slots == 0 && !parse_modules(&db, m, u32::MAX)?.is_empty() {
            bail!("machine \"{}\" takes no modules", db.title(&setup.machine));
        }
        let modules = parse_modules(&db, m, slots)?;
        for x in &modules {
            if !fac::calc::module_allowed(&db, &db.recipes[&line.recipe], &setup.machine, &x.name) {
                bail!("\"{}\" does not go into {} for {}", db.title(&x.name), db.title(&setup.machine), db.title(&line.recipe));
            }
        }
        line.modules = Some(modules);
    }
    if let Some(b) = &cli.beacons {
        let beacons = parse_beacons(&db, b)?;
        if !beacons.is_empty() && !db.machines[&setup.machine].uses_beacons {
            bail!("beacons do not affect machine \"{}\"", db.title(&setup.machine));
        }
        line.beacons = Some(beacons);
    }
    let recipe = line.recipe.clone();
    if cli.all {
        let stop = cli.import.iter().map(|i| find_one(&db, Kind::Item, i)).collect::<Result<Vec<_>>>()?;
        w.expand(&db, config, &stop);
    }
    print_plan(&db, config, &w);
    let others: Vec<String> =
        db.recipes_for(&item).into_iter().filter(|r| *r != recipe).map(|r| format!("{r} ({})", db.title(&r))).collect();
    if !others.is_empty() && cli.recipe.is_none() {
        println!("Other recipes (-r): {}", others.join(", "));
    }
    if let Some(name) = &cli.save {
        let taken = workshop::load_all()?;
        w.name = workshop::unique_name(&taken, name);
        workshop::save(&w)?;
        println!("Workshop saved: {}", w.name);
    }
    Ok(())
}

fn print_plan(db: &Db, config: &Config, w: &Workshop) {
    print!("{}", report::plan(db, config, w, &solve::solve(db, config, w)));
}

fn pick_save(saves: &[save::SaveFile], query: Option<&str>) -> Result<(String, PathBuf)> {
    let Some(query) = query else {
        let newest = saves.first().context("the game folder has no saves")?;
        return Ok((newest.name.clone(), newest.path.clone()));
    };
    let path = PathBuf::from(query);
    if path.is_file() {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        return Ok((name, path));
    }
    let q = query.to_lowercase();
    saves
        .iter()
        .find(|s| s.name.to_lowercase() == q)
        .or_else(|| saves.iter().find(|s| s.name.to_lowercase().contains(&q)))
        .map(|s| (s.name.clone(), s.path.clone()))
        .with_context(|| format!("no save \"{query}\". List them: fac save --list"))
}

fn sync(config: &Config) -> Result<Db> {
    eprintln!("Reading recipes from the game...");
    cache::export(config)
}

fn sync_icons(config: &Config) -> Result<()> {
    let install = game::find_install(config)?;
    eprintln!("Exporting icons from the game, takes about a minute and is needed once...");
    game::dump_icons(&install, &web::icons_dir())
}

fn load_db(config: &Config) -> Result<Db> {
    let db = cache::read(config).map_or_else(|| sync(config), Ok)?;
    for p in config.problems(&db) {
        eprintln!("Settings: {p}");
    }
    Ok(db)
}
