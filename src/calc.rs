use crate::data::{Db, Effect, Energy, Machine, Module, Recipe, RecipeKind};
use serde::{Deserialize, Serialize};

const FLOOR: f64 = -0.8;

fn normal() -> String {
    "normal".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModuleStack {
    pub name: String,
    #[serde(default = "normal")]
    pub quality: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeaconSet {
    pub beacon: String,
    #[serde(default = "normal")]
    pub quality: String,
    pub count: u32,
    pub modules: Vec<ModuleStack>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Setup {
    pub machine: String,
    #[serde(default = "normal")]
    pub quality: String,
    #[serde(default)]
    pub modules: Vec<ModuleStack>,
    #[serde(default)]
    pub beacons: Vec<BeaconSet>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Rates {
    pub effect: Effect,
    pub crafts_per_sec: f64,
    pub power: f64,
    pub drain: f64,
    pub pollution: f64,
}

pub fn rates(db: &Db, recipe: &Recipe, setup: &Setup, research_productivity: f64) -> Rates {
    let Some(machine) = db.machines.get(&setup.machine) else {
        return Rates::default();
    };
    let mut total = machine.base_effect;
    total.productivity += research_productivity;

    if machine.uses_modules {
        add_stacks(db, &mut total, &setup.modules, machine.module_slots, 1.0, |m| {
            allowed(recipe, machine, m)
        });
    }
    if machine.uses_beacons {
        add_beacons(db, &mut total, recipe, machine, setup);
    }

    total.speed = total.speed.max(FLOOR);
    total.consumption = total.consumption.max(FLOOR);
    total.pollution = total.pollution.max(FLOOR);
    total.productivity = total.productivity.min(recipe.max_productivity).max(0.0);

    let quality = machine.quality_speed.get(&setup.quality).copied().unwrap_or(1.0);
    let speed = machine.speed * quality * (1.0 + total.speed);
    // Measured on engine 2.1.28: a legendary boiler burns 2.5 times more, a legendary furnace does not.
    let size = if recipe.kind == RecipeKind::Power { quality } else { 1.0 };
    Rates {
        effect: total,
        crafts_per_sec: if recipe.time > 0.0 { speed / recipe.time } else { 0.0 },
        power: machine.power * size * (1.0 + total.consumption),
        drain: match machine.energy {
            Energy::Electric { drain } => drain,
            _ => 0.0,
        },
        pollution: machine.pollution * size * (1.0 + total.consumption) * (1.0 + total.pollution) * recipe.emissions,
    }
}

pub fn module_allowed(db: &Db, recipe: &Recipe, machine: &str, module: &str) -> bool {
    match (db.machines.get(machine), db.modules.get(module)) {
        (Some(machine), Some(module)) => {
            machine.uses_modules && machine.module_slots > 0 && allowed(recipe, machine, module)
        }
        _ => false,
    }
}

pub fn beacon_module_allowed(db: &Db, beacon: &str, module: &str) -> bool {
    match (db.beacons.get(beacon), db.modules.get(module)) {
        (Some(beacon), Some(module)) => {
            useful(&module.effect).all(|e| beacon.allowed_effects.iter().any(|a| a == e))
        }
        _ => false,
    }
}

fn useful(effect: &Effect) -> impl Iterator<Item = &'static str> {
    [
        ("speed", effect.speed > 0.0),
        ("productivity", effect.productivity > 0.0),
        ("consumption", effect.consumption < 0.0),
        ("pollution", effect.pollution < 0.0),
        ("quality", effect.quality > 0.0),
    ]
    .into_iter()
    .filter_map(|(name, on)| on.then_some(name))
}

fn allowed(recipe: &Recipe, machine: &Machine, module: &Module) -> bool {
    useful(&module.effect).all(|effect| {
        let by_recipe = match effect {
            "speed" => recipe.allow_speed,
            "productivity" => recipe.allow_productivity,
            "consumption" => recipe.allow_consumption,
            _ => true,
        };
        by_recipe && machine.allowed_effects.iter().any(|a| a == effect)
    })
}

fn add_stacks(
    db: &Db,
    total: &mut Effect,
    stacks: &[ModuleStack],
    slots: u32,
    strength: f64,
    fits: impl Fn(&Module) -> bool,
) {
    let mut free = slots;
    for stack in stacks {
        let Some(module) = db.modules.get(&stack.name).filter(|m| fits(m)) else {
            continue;
        };
        let count = stack.count.min(free);
        free -= count;
        let boost = db.qualities.get(&stack.quality).map_or(1.0, |q| q.module_multiplier);
        let k = count as f64 * strength;
        let up = |x: f64| if x > 0.0 { x * boost * k } else { x * k };
        let down = |x: f64| if x < 0.0 { x * boost * k } else { x * k };
        total.speed += up(module.effect.speed);
        total.productivity += up(module.effect.productivity);
        total.quality += up(module.effect.quality);
        total.consumption += down(module.effect.consumption);
        total.pollution += down(module.effect.pollution);
    }
}

fn add_beacons(db: &Db, total: &mut Effect, recipe: &Recipe, machine: &Machine, setup: &Setup) {
    let all: u32 = setup.beacons.iter().map(|b| b.count).sum();
    for set in &setup.beacons {
        let Some(beacon) = db.beacons.get(&set.beacon) else { continue };
        let near = if beacon.count_same_type {
            setup.beacons.iter().filter(|b| b.beacon == set.beacon).map(|b| b.count).sum()
        } else {
            all
        };
        if set.count == 0 || near == 0 {
            continue;
        }
        let profile = beacon
            .profile
            .get(near as usize - 1)
            .or(beacon.profile.last())
            .copied()
            .unwrap_or(1.0);
        let level = db.qualities.get(&set.quality).map_or(0, |q| q.level) as f64;
        let effectivity = beacon.effectivity + beacon.effectivity_per_level * level;
        let strength = effectivity * profile * set.count as f64;
        add_stacks(db, total, &set.modules, beacon.module_slots, strength, |m| {
            useful(&m.effect).all(|e| beacon.allowed_effects.iter().any(|a| a == e))
                && allowed(recipe, machine, m)
        });
    }
}
