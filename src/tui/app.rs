use super::input::latin;
use super::modal::*;
use crate::cache;
use crate::calc::{self, BeaconSet, ModuleStack};
use crate::config::{ANY, Config, beacons_label, modules_label, parse_beacons, parse_modules};
use crate::data::{Db, Kind};
use crate::report::{is_power, num, percent, watts};
use crate::solve::{self, Plan};
use crate::workshop::{self, Amount, Goal, Line, Workshop};
use anyhow::{Context, Result, anyhow, bail};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::{ListState, TableState};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Shops,
    Goals,
    Lines,
    Imports,
}

const ORDER: [Focus; 4] = [Focus::Shops, Focus::Goals, Focus::Lines, Focus::Imports];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Screen {
    Main,
    Settings,
}

#[derive(Debug, Clone)]
pub(super) enum Message {
    Info(String),
    Error(String),
}

pub struct App {
    pub(super) db: Db,
    pub(super) config: Config,
    pub(super) shops: Vec<Workshop>,
    pub(super) plan: Option<Plan>,
    craftable: Vec<String>,
    pub(super) focus: Focus,
    pub(super) screen: Screen,
    pub(super) modal: Option<Modal>,
    pub(super) message: Option<Message>,
    pub(super) shop: ListState,
    pub(super) goal: TableState,
    pub(super) line: TableState,
    pub(super) import: TableState,
    pub(super) setting: TableState,
    quit: bool,
}

// Dialogs remember goals and recipes by their place in the list, so after this error they must close.
#[derive(Debug)]
struct Outdated(&'static str);

impl std::fmt::Display for Outdated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Outdated {}

impl App {
    pub fn new(db: Db, config: Config) -> Result<App> {
        let shops = workshop::load_all().context("cannot read the workshops")?;
        let problems = config.problems(&db);
        let message = (!problems.is_empty())
            .then(|| Message::Error(format!("Settings: {}", problems.join("; "))));
        let mut app = App {
            config,
            shops,
            plan: None,
            craftable: craftable(&db),
            focus: Focus::Shops,
            screen: Screen::Main,
            modal: None,
            message,
            shop: ListState::default(),
            goal: TableState::default(),
            line: TableState::default(),
            import: TableState::default(),
            setting: TableState::default(),
            quit: false,
            db,
        };
        app.setting.select(Some(0));
        app.replan();
        Ok(app)
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn focus(&self) -> Focus {
        self.focus
    }

    pub fn workshops(&self) -> &[Workshop] {
        &self.shops
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn status(&self) -> Option<&str> {
        self.message.as_ref().map(|m| match m {
            Message::Info(t) | Message::Error(t) => t.as_str(),
        })
    }

    pub(super) fn current(&self) -> Option<&Workshop> {
        self.shops.get(self.shop.selected()?)
    }

    fn info(&mut self, text: impl Into<String>) {
        self.message = Some(Message::Info(text.into()));
    }

    fn error(&mut self, text: impl Into<String>) {
        self.message = Some(Message::Error(text.into()));
    }

    fn check(&mut self, result: Result<()>) {
        if let Err(e) = result {
            self.error(format!("{e:#}"));
        }
    }

    fn switch_space_age(&mut self) {
        let space_age = !self.config.space_age;
        if let Err(e) = self.edit_config(|c| c.space_age = space_age) {
            return self.error(format!("{e:#}"));
        }
        let problems = self.config.problems(&self.db);
        if space_age && !self.db.space_age {
            self.error("Space Age is not enabled in the game, recipes stay without it");
        } else if !problems.is_empty() {
            self.error(format!("Settings: {}", problems.join("; ")));
        } else {
            self.info(if space_age { "Recipes with Space Age" } else { "Recipes without Space Age" });
        }
    }

    fn show_with_quality(&mut self, mut picker: Picker) {
        if self.db.qualities.len() < 2 {
            picker.quality = None;
        }
        self.modal = Some(Modal::Pick(picker));
    }

    fn replan(&mut self) {
        let last = self.shops.len().checked_sub(1);
        self.shop.select(last.map(|last| self.shop.selected().unwrap_or(0).min(last)));
        self.plan = self.current().map(|w| solve::solve(&self.db, &self.config, w));
        let goals = self.current().map_or(0, |w| w.goals.len());
        let lines = self.current().map_or(0, |w| w.lines.len());
        let imports = self.plan.as_ref().map_or(0, |p| p.imports.len());
        for (state, len) in
            [(&mut self.goal, goals), (&mut self.line, lines), (&mut self.import, imports)]
        {
            state.select(len.checked_sub(1).map(|last| state.selected().unwrap_or(0).min(last)));
        }
    }

    fn use_config(&mut self, config: Config) {
        if config.space_age != self.config.space_age {
            self.db = cache::load(config.space_age);
            self.craftable = craftable(&self.db);
        }
        self.config = config;
    }

    fn read_again(&mut self) -> Result<()> {
        let config = Config::load()?;
        let shops = workshop::load_all()?;
        self.use_config(config);
        let shown = self.current().cloned();
        self.shops = shops;
        if let Some(shown) = shown {
            let same = self.shops.iter().position(|w| *w == shown);
            self.shop.select(same.or_else(|| self.shops.iter().position(|w| w.name == shown.name)));
        }
        self.replan();
        Ok(())
    }

    fn fresh_shop(&mut self) -> Result<Workshop> {
        let shown = self.current().context("create a workshop first: n")?.clone();
        self.read_again().context("the workshop was not saved")?;
        match self.current() {
            Some(now) if *now == shown => Ok(shown),
            Some(now) if now.name == shown.name => bail!(Outdated("the workshop was changed outside, repeat the change")),
            _ => bail!(Outdated("the workshop was deleted or renamed outside")),
        }
    }

    fn edit<T>(&mut self, change: impl FnOnce(&Db, &Config, &mut Workshop) -> T) -> Result<T> {
        let mut shop = self.fresh_shop()?;
        let i = self.shop.selected().context("no workshop selected")?;
        let out = change(&self.db, &self.config, &mut shop);
        workshop::save(&shop).context("the workshop was not saved")?;
        self.shops[i] = shop;
        self.replan();
        Ok(out)
    }

    fn edit_line(&mut self, i: usize, change: impl FnOnce(&mut Line)) -> Result<()> {
        self.edit(|_, _, w| w.lines.get_mut(i).map(change))?.context("no recipe selected")
    }

    fn edit_config(&mut self, change: impl FnOnce(&mut Config)) -> Result<()> {
        self.read_again().context("the settings were not saved")?;
        let mut config = self.config.clone();
        change(&mut config);
        config.save().context("the settings were not saved")?;
        self.use_config(config);
        self.replan();
        Ok(())
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char(c) if latin(c) == 'c')
        {
            self.quit = true;
            return;
        }
        self.message = None;
        if let Some(modal) = self.modal.take() {
            return self.modal_key(modal, key);
        }
        if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return;
        }
        let code = match key.code {
            KeyCode::Char('?') | KeyCode::F(1) => {
                self.modal = Some(Modal::Help { scroll: 0 });
                return;
            }
            KeyCode::Char(c) => KeyCode::Char(latin(c)),
            code => code,
        };
        match self.screen {
            Screen::Main => self.main_key(code),
            Screen::Settings => self.settings_key(code),
        }
    }

    fn main_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('h') => self.modal = Some(Modal::Help { scroll: 0 }),
            KeyCode::Char('s') => self.screen = Screen::Settings,
            KeyCode::Char('n') => self.pick_item("New workshop: what to produce", PickFor::NewShop),
            KeyCode::Tab | KeyCode::Right => self.move_focus(1),
            KeyCode::BackTab | KeyCode::Left => self.move_focus(ORDER.len() - 1),
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Down => self.move_selection(1),
            KeyCode::PageUp => self.move_selection(-10),
            KeyCode::PageDown => self.move_selection(10),
            KeyCode::Home => self.move_selection(isize::MIN / 2),
            KeyCode::End => self.move_selection(isize::MAX / 2),
            _ if self.current().is_none() => {}
            KeyCode::Char('g') => self.pick_item("Add a goal", PickFor::NewGoal),
            KeyCode::Char('c') => self.expand(),
            code => match self.focus {
                Focus::Shops => self.shops_key(code),
                Focus::Goals => self.goals_key(code),
                Focus::Lines => self.lines_key(code),
                Focus::Imports => self.imports_key(code),
            },
        }
    }

    fn move_focus(&mut self, by: usize) {
        if self.shops.is_empty() {
            return;
        }
        let i = ORDER.iter().position(|f| *f == self.focus).unwrap_or(0);
        self.focus = ORDER[(i + by) % ORDER.len()];
    }

    fn move_selection(&mut self, by: isize) {
        let step = |now: Option<usize>, len: usize| {
            let last = len.checked_sub(1)? as isize;
            Some((now.unwrap_or(0) as isize).saturating_add(by).clamp(0, last) as usize)
        };
        match self.focus {
            Focus::Shops => {
                let next = step(self.shop.selected(), self.shops.len());
                if next != self.shop.selected() {
                    self.shop.select(next);
                    self.goal = TableState::default();
                    self.line = TableState::default();
                    self.import = TableState::default();
                    self.replan();
                }
            }
            Focus::Goals => {
                let len = self.current().map_or(0, |w| w.goals.len());
                self.goal.select(step(self.goal.selected(), len));
            }
            Focus::Lines => {
                let len = self.current().map_or(0, |w| w.lines.len());
                self.line.select(step(self.line.selected(), len));
            }
            Focus::Imports => {
                let len = self.plan.as_ref().map_or(0, |p| p.imports.len());
                self.import.select(step(self.import.selected(), len));
            }
        }
    }

    fn shops_key(&mut self, code: KeyCode) {
        let Some(name) = self.current().map(|w| w.name.clone()) else { return };
        match code {
            KeyCode::Enter => self.focus = Focus::Lines,
            KeyCode::Char('r') => {
                self.modal = Some(Modal::Prompt(Prompt::new(
                    "Workshop name",
                    "Enter to save, Esc to cancel",
                    &name,
                    PromptFor::Rename,
                )));
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                self.modal = Some(Modal::Confirm(Confirm {
                    text: format!("Delete workshop \"{name}\"? This cannot be undone."),
                    shop: name,
                }));
            }
            _ => {}
        }
    }

    fn goals_key(&mut self, code: KeyCode) {
        let Some(i) = self.goal.selected() else {
            if code == KeyCode::Char('a') {
                self.pick_item("Add a goal", PickFor::NewGoal);
            }
            return;
        };
        match code {
            KeyCode::Char('a') => self.pick_item("Add a goal", PickFor::NewGoal),
            KeyCode::Enter | KeyCode::Char('e') => {
                let Some(goal) = self.current().and_then(|w| w.goals.get(i)) else { return };
                let (title, value) = (self.db.title(&goal.item), goal.amount.to_string());
                self.modal = Some(Modal::Prompt(Prompt::new(
                    &title,
                    amount_hint(&self.db, &goal.item),
                    &value,
                    PromptFor::Goal(i),
                )));
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                let done = self.edit(|_, _, w| {
                    if i < w.goals.len() {
                        w.goals.remove(i);
                    }
                });
                self.check(done);
            }
            _ => {}
        }
    }

    fn lines_key(&mut self, code: KeyCode) {
        let Some(i) = self.line.selected() else { return };
        match code {
            KeyCode::Enter => self.line_menu(i),
            KeyCode::Char('m') => self.line_action(i, LineAction::Machine),
            KeyCode::Char('o') => self.line_action(i, LineAction::Modules),
            KeyCode::Char('b') => self.line_action(i, LineAction::Beacons),
            KeyCode::Char('r') => self.line_action(i, LineAction::Recipe),
            KeyCode::Char('0') => self.line_action(i, LineAction::Reset),
            KeyCode::Char('d') | KeyCode::Delete => self.line_action(i, LineAction::Delete),
            _ => {}
        }
    }

    fn imports_key(&mut self, code: KeyCode) {
        if !matches!(code, KeyCode::Enter | KeyCode::Char('a')) {
            return;
        }
        let item = self
            .import
            .selected()
            .and_then(|i| self.plan.as_ref()?.imports.get(i))
            .map(|f| f.item.clone());
        let Some(item) = item else { return };
        let title = self.db.title(&item);
        match self.edit(|db, config, w| w.add_production(db, config, &item)) {
            Ok(true) => self.info(format!("{title}: production added to the workshop")),
            Ok(false) => self.error(format!("{title}: there is no recipe or the workshop already has it")),
            Err(e) => self.error(format!("{e:#}")),
        }
    }

    fn expand(&mut self) {
        let before = self.current().map_or(0, |w| w.lines.len());
        match self.edit(|db, config, w| {
            w.expand(db, config, &[]);
            w.lines.len()
        }) {
            Ok(after) if after > before => {
                self.info(format!("Chain down to raw materials, recipes added: {}", after - before))
            }
            Ok(_) => self.info("The chain already reaches raw materials"),
            Err(e) => self.error(format!("{e:#}")),
        }
    }

    fn item_rows(&self, query: &str) -> Vec<Row> {
        let row = |item: &String| Row {
            choice: Choice::Id(item.clone()),
            title: self.db.title(item),
            detail: item.clone(),
        };
        if query.trim().is_empty() {
            return self.craftable.iter().map(row).collect();
        }
        let known: BTreeSet<&String> = self.craftable.iter().collect();
        self.db.search(Kind::Item, query).iter().filter(|i| known.contains(i)).map(row).collect()
    }

    fn pick_item(&mut self, title: &str, purpose: PickFor) {
        self.modal = Some(Modal::Pick(Picker::new(title, self.item_rows(""), purpose)));
    }

    fn line_menu(&mut self, i: usize) {
        let Some(line) = self.current().and_then(|w| w.lines.get(i)) else { return };
        let title = self.db.title(&line.recipe);
        let row = |action, title: &str, key: &str| Row {
            choice: Choice::Action(action),
            title: title.into(),
            detail: key.into(),
        };
        let rows = vec![
            row(LineAction::Machine, "Machine and its quality", "m"),
            row(LineAction::Modules, "Modules", "o"),
            row(LineAction::Beacons, "Beacons", "b"),
            row(LineAction::Recipe, "Another recipe", "r"),
            row(LineAction::Reset, "Reset machine, modules and beacons to the settings", "0"),
            row(LineAction::Delete, "Remove the recipe from the workshop", "d"),
        ];
        self.modal = Some(Modal::Pick(Picker::new(&title, rows, PickFor::LineMenu(i))));
    }

    fn line_action(&mut self, i: usize, action: LineAction) {
        let result = match action {
            LineAction::Machine => self.pick_machine(i),
            LineAction::Modules => self.pick_modules(i),
            LineAction::Beacons => self.pick_beacons(i),
            LineAction::Recipe => self.pick_recipe(i),
            LineAction::Reset => self
                .edit_line(i, |l| *l = Line::new(&l.recipe))
                .map(|_| self.info("Machine, modules and beacons are taken from the settings")),
            LineAction::Delete => self.edit(|_, _, w| {
                if i < w.lines.len() {
                    w.lines.remove(i);
                }
            }),
        };
        self.check(result);
    }

    fn line_at(&self, i: usize) -> Result<&Line> {
        self.current().and_then(|w| w.lines.get(i)).context("no recipe selected")
    }

    fn setup_at(&self, i: usize) -> Result<calc::Setup> {
        self.line_at(i)?
            .resolve(&self.db, &self.config)
            .context("no machine can run this recipe")
    }

    fn machine_detail(&self, name: &str) -> String {
        let Some(m) = self.db.machines.get(name) else { return String::new() };
        let mut parts = vec![format!("speed {}", num(m.speed))];
        if m.module_slots > 0 && m.uses_modules {
            parts.push(format!("slots {}", m.module_slots));
        }
        if m.base_effect.productivity > 0.0 {
            parts.push(format!("prod. {}", percent(m.base_effect.productivity)));
        }
        if m.power > 0.0 {
            parts.push(watts(m.power));
        }
        parts.join(", ")
    }

    fn pick_machine(&mut self, i: usize) -> Result<()> {
        let line = self.line_at(i)?.clone();
        let default = self.config.machine_for(&self.db, &line.recipe);
        let mut rows = vec![Row {
            choice: Choice::Default,
            title: "As in the settings".into(),
            detail: default.map(|m| self.db.title(&m)).unwrap_or_default(),
        }];
        for name in self.db.machines_for(&line.recipe) {
            rows.push(Row {
                title: self.db.title(&name),
                detail: self.machine_detail(&name),
                choice: Choice::Id(name),
            });
        }
        if rows.len() == 1 {
            bail!("no machine can run this recipe");
        }
        let now = line.machine.map_or(Choice::Default, Choice::Id);
        let picker = Picker::new("Machine", rows, PickFor::Machine(i))
            .with_quality(line.quality.as_deref().unwrap_or("normal"))
            .select(&now);
        self.show_with_quality(picker);
        Ok(())
    }

    fn module_detail(&self, name: &str) -> String {
        let Some(m) = self.db.modules.get(name) else { return String::new() };
        let e = m.effect;
        [
            ("speed", e.speed),
            ("prod.", e.productivity),
            ("energy", e.consumption),
            ("quality", e.quality),
        ]
        .iter()
        .filter(|(_, x)| *x != 0.0)
        .map(|(label, x)| format!("{label} {}", percent(*x)))
        .collect::<Vec<_>>()
        .join(", ")
    }

    fn module_rows(&self, allowed: impl Fn(&str) -> bool) -> Vec<Row> {
        let mut names: Vec<&String> = self.db.modules.keys().filter(|m| allowed(m)).collect();
        names.sort_by_key(|n| {
            let m = &self.db.modules[*n];
            let order = ["productivity", "speed", "efficiency", "quality"]
                .iter()
                .position(|c| *c == m.category)
                .unwrap_or(9);
            (order, m.category.clone(), std::cmp::Reverse(m.tier))
        });
        names
            .into_iter()
            .map(|n| Row {
                choice: Choice::Id(n.clone()),
                title: self.db.title(n),
                detail: self.module_detail(n),
            })
            .collect()
    }

    fn pick_modules(&mut self, i: usize) -> Result<()> {
        let line = self.line_at(i)?.clone();
        let setup = self.setup_at(i)?;
        let machine = self.db.machines.get(&setup.machine).context("machine not found")?;
        if machine.module_slots == 0 || !machine.uses_modules {
            bail!("{}: no module slots", machine.title);
        }
        let slots = machine.module_slots;
        let recipe = self.db.recipes.get(&line.recipe).context("recipe not found")?;
        let mut rows = vec![
            fixed(Choice::Default, "As in the settings", ""),
            fixed(Choice::Empty, "No modules", ""),
            fixed(Choice::Manual, "Enter by hand", "2p3,2s3"),
        ];
        rows.extend(self.module_rows(|m| calc::module_allowed(&self.db, recipe, &setup.machine, m)));
        let now = match &line.modules {
            None => Choice::Default,
            Some(m) if m.is_empty() => Choice::Empty,
            Some(m) if m.len() == 1 => Choice::Id(m[0].name.clone()),
            Some(_) => Choice::Manual,
        };
        let quality = setup.modules.first().map_or("normal", |m| m.quality.as_str());
        let picker = Picker::new(&format!("Modules, {slots} slots"), rows, PickFor::Modules(i))
            .with_quality(quality)
            .select(&now);
        self.show_with_quality(picker);
        Ok(())
    }

    fn beacon_name(&self) -> Result<String> {
        if self.db.beacons.contains_key("beacon") {
            return Ok("beacon".into());
        }
        self.db.beacons.keys().next().cloned().context("the game data has no beacons")
    }

    fn pick_beacons(&mut self, i: usize) -> Result<()> {
        let line = self.line_at(i)?.clone();
        let setup = self.setup_at(i)?;
        let machine = self.db.machines.get(&setup.machine).context("machine not found")?;
        if !machine.uses_beacons {
            bail!("{}: beacons do not affect it", machine.title);
        }
        let beacon = self.beacon_name()?;
        let mut rows = vec![
            fixed(Choice::Default, "As in the settings", ""),
            fixed(Choice::Empty, "No beacons", ""),
            fixed(Choice::Manual, "Enter by hand", "8s3"),
        ];
        rows.extend(self.module_rows(|m| calc::beacon_module_allowed(&self.db, &beacon, m)));
        let now = match line.beacons.as_deref() {
            None => Choice::Default,
            Some([]) => Choice::Empty,
            Some([one]) if one.modules.len() == 1 => Choice::Id(one.modules[0].name.clone()),
            Some(_) => Choice::Manual,
        };
        let quality = setup
            .beacons
            .first()
            .and_then(|b| b.modules.first())
            .map_or("normal", |m| m.quality.as_str());
        let picker = Picker::new("Modules in the beacons", rows, PickFor::Beacons(i))
            .with_quality(quality)
            .select(&now);
        self.show_with_quality(picker);
        Ok(())
    }

    fn recipe_detail(&self, name: &str) -> String {
        let Some(r) = self.db.recipes.get(name) else { return String::new() };
        let side = |list: Vec<(f64, &String)>| {
            list.iter()
                .map(|(n, item)| {
                    let unit = if is_power(&self.db, item) { " MJ" } else { "" };
                    format!("{}{unit} {}", num(*n), self.db.title(item))
                })
                .collect::<Vec<_>>()
                .join(" + ")
        };
        let inputs = side(r.inputs.iter().map(|x| (x.amount, &x.item)).collect());
        let outputs = side(r.outputs.iter().map(|x| (x.amount, &x.item)).collect());
        format!("{inputs} -> {outputs}")
    }

    fn pick_recipe(&mut self, i: usize) -> Result<()> {
        let recipe = self.line_at(i)?.recipe.clone();
        let outputs = &self.db.recipes.get(&recipe).context("recipe not found")?.outputs;
        let mut names: Vec<String> = vec![];
        for product in outputs {
            for name in self.db.recipes_for(&product.item) {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        if names.iter().all(|n| *n == recipe) {
            bail!("there are no other recipes");
        }
        let rows = names
            .into_iter()
            .map(|n| Row {
                title: self.db.title(&n),
                detail: self.recipe_detail(&n),
                choice: Choice::Id(n),
            })
            .collect();
        let picker = Picker::new("Recipe", rows, PickFor::Recipe(i)).select(&Choice::Id(recipe));
        self.modal = Some(Modal::Pick(picker));
        Ok(())
    }

    fn modal_key(&mut self, modal: Modal, key: KeyEvent) {
        match modal {
            Modal::Help { scroll } => {
                let scroll = match key.code {
                    KeyCode::Down => scroll.saturating_add(1),
                    KeyCode::Up => scroll.saturating_sub(1),
                    KeyCode::PageDown => scroll.saturating_add(10),
                    KeyCode::PageUp => scroll.saturating_sub(10),
                    _ => return,
                };
                self.modal = Some(Modal::Help { scroll });
            }
            Modal::Confirm(confirm) => match key.code {
                KeyCode::Enter => self.delete_shop(&confirm.shop),
                // No layout translation here: the Russian letter on the y key stands for "no".
                KeyCode::Char('y' | 'Y' | 'д' | 'Д') => self.delete_shop(&confirm.shop),
                KeyCode::Esc | KeyCode::Char(_) => self.info("Not deleted"),
                _ => self.modal = Some(Modal::Confirm(confirm)),
            },
            Modal::Prompt(mut prompt) => match key.code {
                KeyCode::Esc => {}
                KeyCode::Enter => {
                    let text = prompt.input.text.trim().to_string();
                    if let Err(e) = self.submit(&prompt.purpose, &text) {
                        self.error(format!("{e:#}"));
                        if !e.is::<Outdated>() {
                            self.modal = Some(Modal::Prompt(prompt));
                        }
                    }
                }
                _ => {
                    prompt.input.on_key(key);
                    self.modal = Some(Modal::Prompt(prompt));
                }
            },
            Modal::Pick(picker) => self.picker_key(picker, key),
        }
    }

    fn picker_key(&mut self, mut picker: Picker, key: KeyEvent) {
        let step = match key.code {
            KeyCode::Esc => return,
            KeyCode::Up => Some(-1),
            KeyCode::Down => Some(1),
            KeyCode::PageUp => Some(-10),
            KeyCode::PageDown => Some(10),
            _ => None,
        };
        if let Some(step) = step {
            if let Some(last) = picker.rows.len().checked_sub(1) {
                let now = picker.state.selected().unwrap_or(0) as isize;
                picker.state.select(Some((now + step).clamp(0, last as isize) as usize));
            }
            self.modal = Some(Modal::Pick(picker));
            return;
        }
        match key.code {
            KeyCode::Enter => {
                let row = picker.state.selected().and_then(|i| picker.rows.get(i)).cloned();
                let Some(row) = row else {
                    self.error("Nothing found, change the query");
                    self.modal = Some(Modal::Pick(picker));
                    return;
                };
                let quality = picker.quality.clone().unwrap_or_else(|| "normal".into());
                let result = self.picked(&picker.purpose, row.choice, &quality);
                if let Err(e) = result {
                    self.error(format!("{e:#}"));
                    if !e.is::<Outdated>() {
                        self.modal = Some(Modal::Pick(picker));
                    }
                }
            }
            KeyCode::Left | KeyCode::Right if picker.quality.is_some() => {
                let by = if key.code == KeyCode::Right { 1 } else { -1 };
                picker.quality = picker.quality.map(|q| self.next_quality(&q, by));
                self.modal = Some(Modal::Pick(picker));
            }
            _ => {
                if picker.input.on_key(key) {
                    let query = &picker.input.text;
                    let rows = match picker.purpose {
                        PickFor::NewShop | PickFor::NewGoal => self.item_rows(query),
                        _ => filter(&picker.all, query),
                    };
                    picker.set_rows(rows);
                }
                self.modal = Some(Modal::Pick(picker));
            }
        }
    }

    fn quality_names(&self) -> Vec<&String> {
        let mut names: Vec<&String> =
            self.db.qualities.keys().filter(|q| *q != "quality-unknown").collect();
        names.sort_by_key(|q| self.db.qualities[*q].level);
        names
    }

    fn next_quality(&self, now: &str, by: isize) -> String {
        let names = self.quality_names();
        let Some(last) = names.len().checked_sub(1) else { return now.into() };
        let i = names.iter().position(|q| *q == now).unwrap_or(0) as isize;
        names[(i + by).clamp(0, last as isize) as usize].clone()
    }

    pub(super) fn quality_title(&self, name: &str) -> String {
        self.db.qualities.get(name).map_or_else(|| name.to_string(), |q| q.title.clone())
    }

    fn picked(&mut self, purpose: &PickFor, choice: Choice, quality: &str) -> Result<()> {
        match (purpose, choice) {
            (PickFor::NewShop, Choice::Id(item)) => {
                let title = self.db.title(&item);
                self.modal = Some(Modal::Prompt(Prompt::new(
                    &title,
                    amount_hint(&self.db, &item),
                    "",
                    PromptFor::NewShop { item },
                )));
            }
            (PickFor::NewGoal, Choice::Id(item)) => {
                if self.current().is_some_and(|w| w.goals.iter().any(|g| g.item == item)) {
                    bail!("this goal already exists, change its amount");
                }
                let title = self.db.title(&item);
                self.modal = Some(Modal::Prompt(Prompt::new(
                    &title,
                    amount_hint(&self.db, &item),
                    "",
                    PromptFor::NewGoal { item },
                )));
            }
            (PickFor::LineMenu(i), Choice::Action(action)) => self.line_action(*i, action),
            (PickFor::Machine(i), choice) => {
                let machine = match choice {
                    Choice::Id(name) => Some(name),
                    _ => None,
                };
                let quality = (quality != "normal").then(|| quality.to_string());
                self.edit_line(*i, |l| {
                    l.machine = machine;
                    l.quality = quality;
                })?;
                self.drop_wrong_modules(*i)?;
            }
            (PickFor::Modules(i), choice) => {
                let modules = match choice {
                    Choice::Id(name) => {
                        let setup = self.setup_at(*i)?;
                        let slots =
                            self.db.machines.get(&setup.machine).map_or(0, |m| m.module_slots);
                        Some(vec![ModuleStack { name, quality: quality.into(), count: slots }])
                    }
                    Choice::Empty => Some(vec![]),
                    Choice::Manual => {
                        let now = modules_label(&self.setup_at(*i)?.modules);
                        self.modal = Some(Modal::Prompt(Prompt::new(
                            "Modules",
                            MODULES_HINT,
                            &now,
                            PromptFor::Modules(*i),
                        )));
                        return Ok(());
                    }
                    _ => None,
                };
                self.edit_line(*i, |l| l.modules = modules)?;
            }
            (PickFor::Beacons(i), choice) => match choice {
                Choice::Id(module) => {
                    let now = self.setup_at(*i)?.beacons.iter().map(|b| b.count).sum::<u32>();
                    let now = if now == 0 { 8 } else { now };
                    self.modal = Some(Modal::Prompt(Prompt::new(
                        "How many beacons reach each machine",
                        "A whole number, 0 removes the beacons",
                        &now.to_string(),
                        PromptFor::BeaconCount { line: *i, module, quality: quality.into() },
                    )));
                }
                Choice::Manual => {
                    let now = beacons_label(&self.setup_at(*i)?.beacons);
                    self.modal = Some(Modal::Prompt(Prompt::new(
                        "Beacons",
                        BEACONS_HINT,
                        &now,
                        PromptFor::Beacons(*i),
                    )));
                }
                Choice::Empty => self.edit_line(*i, |l| l.beacons = Some(vec![]))?,
                _ => self.edit_line(*i, |l| l.beacons = None)?,
            },
            (PickFor::Recipe(i), Choice::Id(recipe)) => self.change_recipe(*i, &recipe)?,
            (PickFor::Setting(setting), choice) => self.setting_picked(setting, choice, quality)?,
            (PickFor::MachineKey(modules), Choice::Id(machine)) => {
                let setting =
                    if *modules { Setting::Modules(machine) } else { Setting::Beacons(machine) };
                self.open_setting(&setting);
            }
            _ => {}
        }
        Ok(())
    }

    fn change_recipe(&mut self, i: usize, recipe: &str) -> Result<()> {
        let shop = self.current().context("no workshop selected")?;
        if shop.lines.iter().enumerate().any(|(j, l)| j != i && l.recipe == recipe) {
            bail!("the workshop already has this recipe");
        }
        let machines = self.db.machines_for(recipe);
        self.edit_line(i, |l| {
            l.recipe = recipe.into();
            if l.machine.as_ref().is_some_and(|m| !machines.contains(m)) {
                *l = Line::new(recipe);
            }
        })?;
        self.drop_wrong_modules(i)
    }

    fn drop_wrong_modules(&mut self, i: usize) -> Result<()> {
        let line = self.line_at(i)?.clone();
        let Some(machine_name) = line
            .machine
            .clone()
            .or_else(|| self.config.machine_for(&self.db, &line.recipe))
        else {
            return Ok(());
        };
        let (Some(machine), Some(recipe)) =
            (self.db.machines.get(&machine_name), self.db.recipes.get(&line.recipe))
        else {
            return Ok(());
        };
        let slots = if machine.uses_modules { machine.module_slots } else { 0 };
        let modules_wrong = line.modules.as_ref().is_some_and(|list| {
            list.iter().map(|m| m.count).sum::<u32>() > slots
                || list
                    .iter()
                    .any(|m| !calc::module_allowed(&self.db, recipe, &machine_name, &m.name))
        });
        let beacons_wrong =
            line.beacons.as_ref().is_some_and(|b| !b.is_empty() && !machine.uses_beacons);
        if modules_wrong || beacons_wrong {
            self.edit_line(i, |l| {
                if modules_wrong {
                    l.modules = None;
                }
                if beacons_wrong {
                    l.beacons = None;
                }
            })?;
            self.info("The old modules or beacons do not fit, taken from the settings");
        }
        Ok(())
    }

    fn submit(&mut self, purpose: &PromptFor, text: &str) -> Result<()> {
        match purpose {
            PromptFor::NewShop { item } => {
                let amount = parse_amount(text)?;
                self.read_again().context("the workshop was not saved")?;
                let mut shop = Workshop::single(&self.db, &self.config, item, amount)?;
                shop.name = workshop::unique_name(&self.shops, &shop.name);
                workshop::save(&shop).context("the workshop was not saved")?;
                let name = shop.name.clone();
                self.shops.push(shop);
                self.sort_and_select(&name);
                self.focus = Focus::Lines;
                self.info(format!("Workshop \"{name}\" created"));
            }
            PromptFor::NewGoal { item } => {
                let amount = parse_amount(text)?;
                amount.check(&self.db, item)?;
                self.edit(|db, config, w| {
                    w.goals.push(Goal { item: item.clone(), amount });
                    let made = w.lines.iter().any(|l| {
                        db.recipes
                            .get(&l.recipe)
                            .is_some_and(|r| r.outputs.iter().any(|o| &o.item == item))
                    });
                    if !made {
                        w.add_production(db, config, item);
                    }
                })?;
            }
            PromptFor::Goal(i) => {
                let amount = parse_amount(text)?;
                let item = self.current().and_then(|w| w.goals.get(*i)).map(|g| g.item.clone());
                amount.check(&self.db, &item.context("no goal selected")?)?;
                self.edit(|_, _, w| w.goals.get_mut(*i).map(|g| g.amount = amount))?
                    .context("no goal selected")?;
            }
            PromptFor::Rename => self.rename(text)?,
            PromptFor::Modules(i) => {
                let setup = self.setup_at(*i)?;
                let slots = self.db.machines.get(&setup.machine).map_or(0, |m| m.module_slots);
                let modules = parse_modules(&self.db, text, slots)?;
                let recipe_name = self.line_at(*i)?.recipe.clone();
                let recipe = self.db.recipes.get(&recipe_name).context("recipe not found")?;
                if let Some(bad) = modules
                    .iter()
                    .find(|m| !calc::module_allowed(&self.db, recipe, &setup.machine, &m.name))
                {
                    bail!("{}: does not go in here", self.db.title(&bad.name));
                }
                self.edit_line(*i, |l| l.modules = Some(modules))?;
            }
            PromptFor::Beacons(i) => {
                let beacons = parse_beacons(&self.db, text)?;
                self.edit_line(*i, |l| l.beacons = Some(beacons))?;
            }
            PromptFor::BeaconCount { line, module, quality } => {
                let count = parse_count(text)?;
                let beacon = self.beacon_name()?;
                let slots = self.db.beacons[&beacon].module_slots;
                let set = BeaconSet {
                    beacon,
                    quality: "normal".into(),
                    count,
                    modules: vec![ModuleStack {
                        name: module.clone(),
                        quality: quality.clone(),
                        count: slots,
                    }],
                };
                let beacons = if count == 0 { vec![] } else { vec![set] };
                self.edit_line(*line, |l| l.beacons = Some(beacons))?;
            }
            PromptFor::Setting(setting) => self.setting_text(setting, text)?,
            PromptFor::SettingBeaconCount { key, module } => {
                let count = parse_count(text)?;
                let value = if count == 0 { String::new() } else { format!("{count}{module}") };
                self.setting_text(&Setting::Beacons(key.clone()), &value)?;
            }
        }
        Ok(())
    }

    fn sort_and_select(&mut self, name: &str) {
        workshop::sort(&mut self.shops);
        self.shop.select(self.shops.iter().position(|w| w.name == name));
        self.goal = TableState::default();
        self.line = TableState::default();
        self.import = TableState::default();
        self.replan();
    }

    fn rename(&mut self, name: &str) -> Result<()> {
        if name.is_empty() {
            bail!("the name cannot be empty");
        }
        let old = self.fresh_shop()?;
        let others: Vec<Workshop> =
            self.shops.iter().filter(|w| w.name != old.name).cloned().collect();
        if workshop::unique_name(&others, name) != name {
            bail!("workshop \"{name}\" already exists");
        }
        let new = Workshop { name: name.into(), ..old.clone() };
        // Names that differ only in case share one file, deleting the old one would delete the new one.
        let same_file = workshop::unique_name(std::slice::from_ref(&old), name) != name;
        workshop::save(&new).context("the workshop was not saved")?;
        if let Some(shop) = self.shops.iter_mut().find(|w| w.name == old.name) {
            *shop = new;
        }
        self.sort_and_select(name);
        if !same_file {
            workshop::delete(&old.name).context("the old workshop file was not deleted")?;
        }
        Ok(())
    }

    fn delete_shop(&mut self, name: &str) {
        match workshop::delete(name) {
            Ok(()) => {
                self.shops.retain(|w| w.name != name);
                self.focus = Focus::Shops;
                self.replan();
                self.info(format!("Workshop \"{name}\" deleted"));
            }
            Err(e) => self.error(format!("the workshop was not deleted: {e:#}")),
        }
    }

    pub(super) fn settings(&self) -> Vec<Setting> {
        let mut rows = vec![
            Setting::SpaceAge,
            Setting::Furnace,
            Setting::Assembler,
            Setting::Drill,
            Setting::Belt,
            Setting::Fuel,
            Setting::MiningBonus,
            Setting::Modules(ANY.into()),
        ];
        if self.db.space_age {
            rows.insert(5, Setting::BeltStack);
        }
        rows.extend(self.config.modules.keys().filter(|k| *k != ANY).cloned().map(Setting::Modules));
        rows.push(Setting::Beacons(ANY.into()));
        rows.extend(self.config.beacons.keys().filter(|k| *k != ANY).cloned().map(Setting::Beacons));
        rows
    }

    pub(super) fn setting_label(&self, setting: &Setting) -> String {
        let machine = |key: &str| if key == ANY { "all machines".into() } else { self.db.title(key) };
        match setting {
            Setting::SpaceAge => "Space Age".into(),
            Setting::Furnace => "Furnace".into(),
            Setting::Assembler => "Assembler".into(),
            Setting::Drill => "Drill".into(),
            Setting::Belt => "Belt".into(),
            Setting::BeltStack => "Stack height on a belt".into(),
            Setting::Fuel => "Fuel".into(),
            Setting::MiningBonus => "Mining bonus from research".into(),
            Setting::Modules(key) => format!("Modules: {}", machine(key)),
            Setting::Beacons(key) => format!("Beacons: {}", machine(key)),
        }
    }

    pub(super) fn setting_value(&self, setting: &Setting) -> String {
        let c = &self.config;
        match setting {
            Setting::SpaceAge if c.space_age && !self.db.space_age => "on, but not enabled in the game".into(),
            Setting::SpaceAge => if c.space_age { "on" } else { "off" }.into(),
            Setting::Furnace => self.db.title(&c.furnace),
            Setting::Assembler => self.db.title(&c.assembler),
            Setting::Drill => self.db.title(&c.drill),
            Setting::Belt => {
                format!("{}, {}/s", self.db.title(&c.belt), num(c.belt_rate(&self.db)))
            }
            Setting::BeltStack => c.belt_stack.to_string(),
            Setting::Fuel => self.db.title(&c.fuel),
            Setting::MiningBonus => format!("{}%", num(c.research.mining * 100.0)),
            Setting::Modules(key) => or_none(c.modules.get(key)),
            Setting::Beacons(key) => or_none(c.beacons.get(key)),
        }
    }

    fn settings_key(&mut self, code: KeyCode) {
        let rows = self.settings();
        let now = self.setting.selected().unwrap_or(0).min(rows.len() - 1);
        match code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('s') => self.screen = Screen::Main,
            KeyCode::Up => self.setting.select(Some(now.saturating_sub(1))),
            KeyCode::Down => self.setting.select(Some((now + 1).min(rows.len() - 1))),
            KeyCode::Home => self.setting.select(Some(0)),
            KeyCode::End => self.setting.select(Some(rows.len() - 1)),
            KeyCode::Enter => self.open_setting(&rows[now].clone()),
            KeyCode::Char('o') => self.pick_machine_key(true),
            KeyCode::Char('b') => self.pick_machine_key(false),
            KeyCode::Char('d') | KeyCode::Delete => {
                let result = match rows[now].clone() {
                    Setting::Modules(key) => self.edit_config(|c| {
                        c.modules.remove(&key);
                    }),
                    Setting::Beacons(key) => self.edit_config(|c| {
                        c.beacons.remove(&key);
                    }),
                    _ => Err(anyhow!("only modules and beacons can be removed")),
                };
                self.check(result);
                self.setting.select(Some(now.min(self.settings().len() - 1)));
            }
            _ => {}
        }
    }

    fn machine_rows(&self, fits: impl Fn(&crate::data::Machine) -> bool) -> Vec<Row> {
        let mut names: Vec<&String> =
            self.db.machines.iter().filter(|(_, m)| fits(m)).map(|(n, _)| n).collect();
        names.sort_by(|a, b| self.db.machines[*a].speed.total_cmp(&self.db.machines[*b].speed));
        names
            .into_iter()
            .map(|n| Row {
                choice: Choice::Id(n.clone()),
                title: self.db.title(n),
                detail: self.machine_detail(n),
            })
            .collect()
    }

    fn pick_machine_key(&mut self, modules: bool) {
        let (title, rows) = if modules {
            ("Separate modules for a machine", self.machine_rows(|m| m.uses_modules && m.module_slots > 0))
        } else {
            ("Separate beacons for a machine", self.machine_rows(|m| m.uses_beacons))
        };
        self.modal = Some(Modal::Pick(Picker::new(title, rows, PickFor::MachineKey(modules))));
    }

    fn open_setting(&mut self, setting: &Setting) {
        let has = |m: &crate::data::Machine, c: &str| m.categories.iter().any(|x| x == c);
        let c = &self.config;
        let (rows, now) = match setting {
            Setting::SpaceAge => return self.switch_space_age(),
            Setting::Furnace => (self.machine_rows(|m| has(m, "smelting")), c.furnace.clone()),
            Setting::Assembler => (self.machine_rows(|m| has(m, "crafting")), c.assembler.clone()),
            Setting::Drill => (
                self.machine_rows(|m| m.categories.iter().any(|x| x.starts_with("mining:"))),
                c.drill.clone(),
            ),
            Setting::Belt => {
                let mut belts: Vec<_> = self.db.belts.iter().collect();
                belts.sort_by(|a, b| a.1.speed.total_cmp(&b.1.speed));
                let rows = belts
                    .into_iter()
                    .map(|(name, b)| Row {
                        choice: Choice::Id(name.clone()),
                        title: b.title.clone(),
                        detail: format!("{}/s", num(b.speed)),
                    })
                    .collect();
                (rows, c.belt.clone())
            }
            Setting::Fuel => {
                let mut fuels: Vec<_> =
                    self.db.items.iter().filter(|(_, i)| i.fuel_value > 0.0 && !i.fluid).collect();
                fuels.sort_by(|a, b| a.1.fuel_value.total_cmp(&b.1.fuel_value));
                let rows = fuels
                    .into_iter()
                    .map(|(name, i)| Row {
                        choice: Choice::Id(name.clone()),
                        title: i.title.clone(),
                        detail: format!("{} MJ", num(i.fuel_value / 1e6)),
                    })
                    .collect();
                (rows, c.fuel.clone())
            }
            Setting::BeltStack => {
                let value = c.belt_stack.to_string();
                return self.setting_prompt(setting, "A whole number from 1 to 4", &value);
            }
            Setting::MiningBonus => {
                let value = num(c.research.mining * 100.0);
                return self.setting_prompt(setting, "Percent: 30 means +30%", &value);
            }
            Setting::Modules(_) => {
                let mut rows = vec![
                    fixed(Choice::Empty, "No modules", ""),
                    fixed(Choice::Manual, "Enter by hand", "2p3,2s3"),
                ];
                rows.extend(self.module_rows(|_| true));
                (rows, String::new())
            }
            Setting::Beacons(_) => {
                let mut rows = vec![
                    fixed(Choice::Empty, "No beacons", ""),
                    fixed(Choice::Manual, "Enter by hand", "8s3"),
                ];
                if let Ok(beacon) = self.beacon_name() {
                    rows.extend(
                        self.module_rows(|m| calc::beacon_module_allowed(&self.db, &beacon, m)),
                    );
                }
                (rows, String::new())
            }
        };
        let title = self.setting_label(setting);
        let mut picker = Picker::new(&title, rows, PickFor::Setting(setting.clone()))
            .select(&Choice::Id(now));
        if matches!(setting, Setting::Modules(_) | Setting::Beacons(_)) {
            picker = picker.with_quality("normal");
        }
        self.show_with_quality(picker);
    }

    fn setting_prompt(&mut self, setting: &Setting, hint: &str, value: &str) {
        let title = self.setting_label(setting);
        self.modal = Some(Modal::Prompt(Prompt::new(
            &title,
            hint,
            value,
            PromptFor::Setting(setting.clone()),
        )));
    }

    fn setting_picked(&mut self, setting: &Setting, choice: Choice, quality: &str) -> Result<()> {
        let hint = match setting {
            Setting::Beacons(_) => BEACONS_HINT,
            _ => MODULES_HINT,
        };
        match (setting, choice) {
            (Setting::Furnace, Choice::Id(id)) => self.edit_config(|c| c.furnace = id),
            (Setting::Assembler, Choice::Id(id)) => self.edit_config(|c| c.assembler = id),
            (Setting::Drill, Choice::Id(id)) => self.edit_config(|c| c.drill = id),
            (Setting::Belt, Choice::Id(id)) => self.edit_config(|c| c.belt = id),
            (Setting::Fuel, Choice::Id(id)) => self.edit_config(|c| c.fuel = id),
            (Setting::Modules(key) | Setting::Beacons(key), Choice::Manual) => {
                let map = match setting {
                    Setting::Modules(_) => &self.config.modules,
                    _ => &self.config.beacons,
                };
                let value = map.get(key).cloned().unwrap_or_default();
                self.setting_prompt(setting, hint, &value);
                Ok(())
            }
            (Setting::Modules(_) | Setting::Beacons(_), Choice::Empty) => {
                self.setting_text(setting, "")
            }
            (Setting::Modules(_), Choice::Id(id)) => {
                self.setting_text(setting, &with_quality(&code(&id), quality))
            }
            (Setting::Beacons(key), Choice::Id(id)) => {
                self.modal = Some(Modal::Prompt(Prompt::new(
                    "How many beacons reach each machine",
                    "A whole number, 0 removes the beacons",
                    "8",
                    PromptFor::SettingBeaconCount {
                        key: key.clone(),
                        module: with_quality(&code(&id), quality),
                    },
                )));
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn setting_text(&mut self, setting: &Setting, text: &str) -> Result<()> {
        match setting {
            Setting::BeltStack => {
                let n: u32 = text.parse().map_err(|_| anyhow!("a whole number from 1 to 4 is needed"))?;
                if !(1..=4).contains(&n) {
                    bail!("a whole number from 1 to 4 is needed");
                }
                self.edit_config(|c| c.belt_stack = n)
            }
            Setting::MiningBonus => {
                let text = text.trim_end_matches('%').trim().replace(',', ".");
                let x: f64 = text.parse().map_err(|_| anyhow!("a percentage is needed, for example 30"))?;
                if !x.is_finite() || x < 0.0 {
                    bail!("the bonus cannot be negative");
                }
                self.edit_config(|c| c.research.mining = x / 100.0)
            }
            Setting::Modules(key) => {
                parse_modules(&self.db, text, u32::MAX)?;
                let (key, text) = (key.clone(), text.to_string());
                self.edit_config(|c| store(&mut c.modules, key, text))
            }
            Setting::Beacons(key) => {
                parse_beacons(&self.db, text)?;
                let (key, text) = (key.clone(), text.to_string());
                self.edit_config(|c| store(&mut c.beacons, key, text))
            }
            _ => Ok(()),
        }
    }
}

const MODULES_HINT: &str = "p3 in all slots, 2p3,2s3 mixed, p3@rare with quality";
const BEACONS_HINT: &str = "8s3: 8 beacons with speed module 3. Several sets: 4s3,4s2";

fn amount_hint(db: &Db, item: &str) -> &'static str {
    if is_power(db, item) {
        "40MW megawatts, 900kW kilowatts, 10x machines"
    } else {
        "15/s per second, 900/m per minute, 1b belt, 10x machines"
    }
}

fn fixed(choice: Choice, title: &str, detail: &str) -> Row {
    Row { choice, title: title.into(), detail: detail.into() }
}

fn or_none(value: Option<&String>) -> String {
    match value.map(|v| v.trim()) {
        None | Some("" | "0" | "-") => "none".into(),
        Some(v) => v.into(),
    }
}

fn store(map: &mut std::collections::BTreeMap<String, String>, key: String, text: String) {
    match text.as_str() {
        "" if key == ANY => {
            map.remove(&key);
        }
        "" => {
            map.insert(key, "0".into());
        }
        _ => {
            map.insert(key, text);
        }
    }
}

fn parse_amount(text: &str) -> Result<Amount> {
    if text.is_empty() {
        bail!("enter an amount, for example 15/s");
    }
    text.parse()
}

fn parse_count(text: &str) -> Result<u32> {
    match text.parse::<u32>() {
        Ok(n) if n <= 100 => Ok(n),
        _ => bail!("a whole number from 0 to 100 is needed"),
    }
}

fn craftable(db: &Db) -> Vec<String> {
    let made: BTreeSet<&String> = db.recipes.values().flat_map(|r| r.outputs.iter().map(|o| &o.item)).collect();
    let mut items: Vec<String> = made.into_iter().cloned().collect();
    items.sort_by_key(|item| db.title(item).to_lowercase());
    items
}

fn plain(text: &str) -> String {
    text.to_lowercase().replace('ё', "е")
}

fn filter(all: &[Row], query: &str) -> Vec<Row> {
    let words: Vec<String> = plain(query).split_whitespace().map(String::from).collect();
    all.iter()
        .filter(|row| {
            let id = if let Choice::Id(id) = &row.choice { id.as_str() } else { "" };
            let text = plain(&format!("{} {} {}", row.title, row.detail, id));
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .cloned()
        .collect()
}

fn code(module: &str) -> String {
    let short = |prefix: &str, letter: &str| {
        let rest = module.strip_prefix(prefix)?;
        match rest {
            "" => Some(format!("{letter}1")),
            _ => rest
                .strip_prefix('-')
                .filter(|t| t.parse::<u32>().is_ok())
                .map(|t| format!("{letter}{t}")),
        }
    };
    short("speed-module", "S")
        .or_else(|| short("productivity-module", "P"))
        .or_else(|| short("efficiency-module", "E"))
        .or_else(|| short("quality-module", "Q"))
        .unwrap_or_else(|| module.into())
}

fn with_quality(code: &str, quality: &str) -> String {
    if quality == "normal" { code.into() } else { format!("{code}@{quality}") }
}
