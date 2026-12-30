use crate::config::Config;
use crate::data::{Db, Inserter, RecipeKind};
use crate::solve::{Flow, LinePlan};
use crate::workshop::Workshop;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Speed {
    pub hand: u32,
    pub from_belt: f64,
    pub to_belt: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Hand {
    pub now: u32,
    pub min: u32,
    pub max: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Count {
    pub input: u32,
    pub output: u32,
    pub total: u32,
}

pub fn speed(inserter: &Inserter, hand: u32, belt: f64, stack: u32) -> Speed {
    // Ticks in which a belt moves by one item: a lane holds 4 items per tile, a belt has two lanes.
    let step = 120.0 / belt;
    let per_second = |items: u32, wait: f64| 60.0 * items as f64 / (inserter.swing + wait);

    // Only whole stacks are put down. The first two go at once, each of the rest waits for a free place.
    let stack_down = stack.clamp(1, inserter.belt_stack);
    let put = (hand / stack_down).max(1);
    let wait = if put > 1 { ((put - 2) as f64 * step).max(1.0) } else { 0.0 };
    let to_belt = per_second((put * stack_down).min(hand), wait);

    // The engine has no simple rule for picking up, this is a fit to tests/fixtures/inserters_2_1_28.json.
    let taken = hand.div_ceil(stack.max(1));
    let from_belt = per_second(hand, taken.saturating_sub(2) as f64 * (1.3 + 0.18 * step));
    Speed { hand, from_belt, to_belt }
}

fn at_belt(db: &Db, config: &Config, inserter: &Inserter) -> Speed {
    speed(inserter, config.inserter_hand(inserter), config.belt_speed(db), config.stack_on_belt(db))
}

pub fn speeds<'a>(db: &'a Db, config: &Config) -> BTreeMap<&'a str, Speed> {
    db.inserters.iter().map(|(name, i)| (name.as_str(), at_belt(db, config, i))).collect()
}

// The stack inserter is bulk too, but carries more from the start.
pub fn plain(db: &Db, bulk: bool) -> Option<&Inserter> {
    db.inserters.values().filter(|i| i.bulk == bulk).min_by_key(|i| i.hand)
}

pub fn hands(db: &Db, config: &Config) -> BTreeMap<&'static str, Hand> {
    [("inserter_hand", false), ("bulk_inserter_hand", true)]
        .into_iter()
        .filter_map(|(key, bulk)| {
            let i = plain(db, bulk)?;
            Some((key, Hand { now: config.inserter_hand(i), min: i.hand, max: i.max_hand }))
        })
        .collect()
}

pub fn chosen<'a>(db: &'a Db, config: &Config, workshop: &Workshop) -> Option<&'a str> {
    let last = Config::default().inserter;
    [workshop.inserter.as_ref(), Some(&config.inserter), Some(&last)]
        .into_iter()
        .flatten()
        .find_map(|name| db.inserters.get_key_value(name))
        .map(|(name, _)| name.as_str())
}

pub fn count(db: &Db, config: &Config, inserter: &str, line: &LinePlan) -> Option<Count> {
    let (speed, recipe) = (at_belt(db, config, db.inserters.get(inserter)?), db.recipes.get(&line.recipe)?);
    let solid = |flows: &[Flow]| -> f64 {
        flows.iter().filter(|f| db.items.get(&f.item).is_some_and(|i| !i.fluid && !i.power)).map(|f| f.rate).sum()
    };
    let per_machine = |rate: f64, speed: f64| {
        if line.machines > 0.0 { (rate / line.machines / speed - 1e-6).ceil().max(0.0) as u32 } else { 0 }
    };
    let input = per_machine(solid(&line.inputs) + line.fuel.as_ref().map_or(0.0, |f| f.rate), speed.from_belt);
    // Mining drills put the ore on a belt themselves.
    let output = if recipe.kind == RecipeKind::Mining { 0 } else { per_machine(solid(&line.outputs), speed.to_belt) };
    Some(Count { input, output, total: line.machines_ceil() * (input + output) })
}
