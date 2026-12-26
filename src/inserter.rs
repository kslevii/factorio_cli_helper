use crate::data::Inserter;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Speed {
    pub hand: u32,
    pub from_belt: f64,
    pub to_belt: f64,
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
