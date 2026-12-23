mod app;
mod input;
mod modal;
mod view;

pub use app::{App, Focus};

use crate::config::Config;
use crate::data::Db;
use anyhow::Result;
use ratatui::crossterm::event::{self, Event};

pub fn run(db: Db, config: Config) -> Result<()> {
    let mut app = App::new(db, config)?;
    let mut terminal = ratatui::try_init()?;
    let result = (|| -> Result<()> {
        while !app.should_quit() {
            terminal.draw(|frame| app.render(frame))?;
            if app.load_pending() {
                continue;
            }
            if let Event::Key(key) = event::read()? {
                app.on_key(key);
            }
        }
        Ok(())
    })();
    ratatui::restore();
    result
}
