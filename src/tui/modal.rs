use super::input::Input;
use ratatui::widgets::ListState;

#[derive(Debug, Clone)]
pub enum Modal {
    Pick(Picker),
    Prompt(Prompt),
    Confirm(Confirm),
    Help { scroll: u16 },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    Id(String),
    Default,
    Empty,
    Manual,
    Action(LineAction),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineAction {
    Machine,
    Modules,
    Beacons,
    Recipe,
    Reset,
    Delete,
}

#[derive(Debug, Clone)]
pub struct Row {
    pub choice: Choice,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Setting {
    SpaceAge,
    Furnace,
    Assembler,
    Drill,
    Belt,
    BeltStack,
    Fuel,
    MiningBonus,
    Modules(String),
    Beacons(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PickFor {
    NewShop,
    NewGoal,
    LineMenu(usize),
    Machine(usize),
    Modules(usize),
    Beacons(usize),
    Recipe(usize),
    Setting(Setting),
    MachineKey(bool),
}

#[derive(Debug, Clone)]
pub struct Picker {
    pub title: String,
    pub input: Input,
    pub all: Vec<Row>,
    pub rows: Vec<Row>,
    pub state: ListState,
    pub quality: Option<String>,
    pub purpose: PickFor,
}

impl Picker {
    pub fn new(title: &str, all: Vec<Row>, purpose: PickFor) -> Picker {
        let mut state = ListState::default();
        state.select((!all.is_empty()).then_some(0));
        Picker {
            title: title.into(),
            input: Input::default(),
            rows: all.clone(),
            all,
            state,
            quality: None,
            purpose,
        }
    }

    pub fn select(mut self, choice: &Choice) -> Picker {
        if let Some(i) = self.rows.iter().position(|r| &r.choice == choice) {
            self.state.select(Some(i));
        }
        self
    }

    pub fn with_quality(mut self, quality: &str) -> Picker {
        self.quality = Some(quality.into());
        self
    }

    pub fn set_rows(&mut self, rows: Vec<Row>) {
        self.state = ListState::default();
        self.state.select((!rows.is_empty()).then_some(0));
        self.rows = rows;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PromptFor {
    NewShop { item: String },
    NewGoal { item: String },
    Goal(usize),
    Rename,
    Modules(usize),
    Beacons(usize),
    BeaconCount { line: usize, module: String, quality: String },
    Setting(Setting),
    SettingBeaconCount { key: String, module: String },
}

#[derive(Debug, Clone)]
pub struct Prompt {
    pub title: String,
    pub hint: String,
    pub input: Input,
    pub purpose: PromptFor,
}

impl Prompt {
    pub fn new(title: &str, hint: &str, value: &str, purpose: PromptFor) -> Prompt {
        Prompt { title: title.into(), hint: hint.into(), input: Input::new(value), purpose }
    }
}

#[derive(Debug, Clone)]
pub struct Confirm {
    pub text: String,
    pub shop: String,
}
