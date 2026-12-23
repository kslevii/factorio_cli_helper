use crate::config::{self, Config};
use crate::data::Db;
use crate::game;
use anyhow::Result;
use std::path::PathBuf;

fn path(space_age: bool) -> PathBuf {
    config::home().join(if space_age { "data.json" } else { "data-without-space-age.json" })
}

pub fn read(config: &Config) -> Option<Db> {
    serde_json::from_str(&std::fs::read_to_string(path(config.space_age)).ok()?).ok()
}

pub fn export(config: &Config) -> Result<Db> {
    let db = game::dump(&game::find_install(config)?, config.space_age)?;
    config::write_file(&path(config.space_age), &serde_json::to_string(&db)?)?;
    Ok(db)
}

pub fn load(config: &Config) -> Result<Db> {
    read(config).map_or_else(|| export(config), Ok)
}

pub fn forget(space_age: bool) {
    let _ = std::fs::remove_file(path(space_age));
}
