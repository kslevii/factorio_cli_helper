use crate::config::{self, Config};
use crate::data::Db;
use crate::game;
use anyhow::Result;
use std::path::PathBuf;

const WITH_SPACE_AGE: &str = include_str!("../assets/game/data.json");
const WITHOUT_SPACE_AGE: &str = include_str!("../assets/game/data-without-space-age.json");

fn path(space_age: bool) -> PathBuf {
    config::home().join(if space_age { "data.json" } else { "data-without-space-age.json" })
}

fn read(space_age: bool) -> Option<Db> {
    serde_json::from_str(&std::fs::read_to_string(path(space_age)).ok()?).ok()
}

pub fn built_in(space_age: bool) -> Db {
    serde_json::from_str(if space_age { WITH_SPACE_AGE } else { WITHOUT_SPACE_AGE }).expect("built-in game data")
}

pub fn load(space_age: bool) -> Db {
    read(space_age).unwrap_or_else(|| built_in(space_age))
}

pub fn is_unreadable(space_age: bool) -> bool {
    path(space_age).exists() && read(space_age).is_none()
}

pub fn export(config: &Config) -> Result<Db> {
    let install = game::find_install(config)?;
    let (with, without) = (game::dump(&install, true)?, game::dump(&install, false)?);
    config::write_file(&path(true), &serde_json::to_string(&with)?)?;
    config::write_file(&path(false), &serde_json::to_string(&without)?)?;
    Ok(if config.space_age { with } else { without })
}
