use crate::calc::{self, Rates, Setup};
use crate::config::Config;
use crate::data::{Db, ELECTRICITY, Energy, Item, Recipe, RecipeKind};
use crate::i18n::tr;
use crate::workshop::{Amount, Workshop};
use std::cmp::Ordering;
use std::collections::BTreeMap;

const EPS: f64 = 1e-9;
const COST_ITEM: f64 = 1.0;
const COST_FLUID: f64 = 0.1;
const COST_PUMPED: f64 = 0.001;
const COST_MACHINE: f64 = 1e-4;

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub lines: Vec<LinePlan>,
    pub imports: Vec<Flow>,
    pub outputs: Vec<Flow>,
    pub surplus: Vec<Flow>,
    pub electricity: f64,
    pub electricity_made: f64,
    pub pollution: f64,
    pub fuel: Vec<Flow>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Flow {
    pub item: String,
    pub rate: f64,
}

#[derive(Debug, Clone)]
pub struct LinePlan {
    pub recipe: String,
    pub setup: Setup,
    pub rates: Rates,
    pub machines: f64,
    pub crafts: f64,
    pub inputs: Vec<Flow>,
    pub outputs: Vec<Flow>,
    pub fuel: Option<Flow>,
    pub electricity: f64,
    pub pollution: f64,
}

impl LinePlan {
    pub fn machines_ceil(&self) -> u32 {
        (self.machines - 1e-6).ceil().max(0.0) as u32
    }
}

struct Active<'a> {
    index: usize,
    recipe: &'a Recipe,
    rates: Rates,
    flow: BTreeMap<&'a str, (f64, f64)>,
    fuel: Option<Fuel<'a>>,
}

#[derive(Clone, Copy)]
struct Fuel<'a> {
    item: &'a str,
    amount: f64,
    emissions: f64,
    own: bool,
}

impl Active<'_> {
    fn net(&self, item: &str) -> f64 {
        self.flow.get(item).map_or(0.0, |(made, used)| made - used)
    }
}

pub fn solve(db: &Db, config: &Config, workshop: &Workshop) -> Plan {
    let mut plan = Plan::default();
    let mut active = Vec::new();
    let default_fuel = Config::default().fuel;
    for (index, line) in workshop.lines.iter().enumerate() {
        let recipe = db.recipes.get(&line.recipe);
        let setup = recipe.and_then(|_| line.resolve(db, config));
        let mut rates = Rates::default();
        match (recipe, &setup) {
            (None, _) if !config.space_age => {
                plan.warnings.push(tr!("{recipe}: no such recipe without Space Age", recipe = line.recipe));
            }
            (None, _) => plan.warnings.push(tr!("No such recipe: {recipe}", recipe = line.recipe)),
            (_, None) => plan.warnings.push(tr!("{recipe}: no suitable machine", recipe = db.title(&line.recipe))),
            (Some(recipe), Some(setup)) => {
                let bonus = config.research_productivity(&line.recipe, recipe);
                rates = calc::rates(db, recipe, setup, bonus);
                if rates.crafts_per_sec > 0.0 {
                    let fuel = fuel_per_craft(db, [workshop.fuel.as_ref(), Some(&config.fuel), Some(&default_fuel)], &setup.machine, &rates);
                    active.push(Active { index, recipe, rates, flow: flow_per_craft(recipe, &rates), fuel });
                } else {
                    let machine = db.title(&setup.machine);
                    plan.warnings.push(tr!("{recipe}: {machine} cannot run this recipe", recipe = db.title(&line.recipe), machine = machine));
                }
            }
        }
        plan.lines.push(LinePlan {
            recipe: line.recipe.clone(),
            setup: setup.unwrap_or_else(|| Setup {
                machine: line.machine.clone().unwrap_or_default(),
                quality: "normal".into(),
                modules: vec![],
                beacons: vec![],
            }),
            rates,
            machines: 0.0,
            crafts: 0.0,
            inputs: vec![],
            outputs: vec![],
            fuel: None,
            electricity: 0.0,
            pollution: 0.0,
        });
    }
    let own: Vec<bool> =
        active.iter().map(|a| a.fuel.is_some_and(|f| active.iter().any(|b| b.net(f.item) > EPS))).collect();
    for (a, own) in active.iter_mut().zip(own) {
        if let Some(fuel) = a.fuel.as_mut().filter(|_| own) {
            fuel.own = true;
            a.flow.entry(fuel.item).or_default().1 += fuel.amount;
        }
    }

    let goals = goal_rates(db, config, workshop, &active, &mut plan);
    let (crafts, shortage) = optimize(db, &active, &goals);
    for (item, rate) in &shortage {
        plan.warnings.push(tr!(
            "{item}: the workshop cannot sustain itself, {rate}/s short",
            item = db.title(item),
            rate = crate::report::num(*rate)
        ));
    }

    let mut balance: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
    let mut fuel: BTreeMap<String, f64> = BTreeMap::new();
    for (a, &x) in active.iter().zip(&crafts) {
        let line = &mut plan.lines[a.index];
        line.crafts = x;
        line.machines = x / a.rates.crafts_per_sec;
        for (&item, &(made, used)) in &a.flow {
            let sum = balance.entry(item).or_default();
            sum.0 += made * x;
            sum.1 += used * x;
            let burned = a.fuel.filter(|f| f.own && f.item == item).map_or(0.0, |f| f.amount);
            if used - burned > EPS {
                line.inputs.push(Flow { item: item.into(), rate: (used - burned) * x });
            }
            if made > 0.0 {
                line.outputs.push(Flow { item: item.into(), rate: made * x });
            }
        }
        let order = |f: &Flow| a.recipe.outputs.iter().position(|p| p.item == f.item);
        line.outputs.sort_by_key(order);
        let order = |f: &Flow| a.recipe.inputs.iter().position(|p| p.item == f.item);
        line.inputs.sort_by_key(order);

        line.pollution = line.machines * a.rates.pollution * a.fuel.map_or(1.0, |f| f.emissions);
        match (db.machines.get(&line.setup.machine).map(|m| &m.energy), a.fuel) {
            (Some(Energy::Electric { .. }), _) => {
                line.electricity = line.machines * a.rates.power + line.machines_ceil() as f64 * a.rates.drain;
            }
            (Some(Energy::Burner { .. }), Some(f)) if x > 0.0 => {
                line.fuel = Some(Flow { item: f.item.into(), rate: f.amount * x });
                *fuel.entry(f.item.into()).or_default() += f.amount * x;
            }
            (Some(Energy::Burner { .. }), None) if x > 0.0 => {
                plan.warnings.push(tr!("{machine}: no fuel found", machine = db.title(&line.setup.machine)));
            }
            _ => {}
        }
        plan.electricity += line.electricity;
        plan.electricity_made += line.outputs.iter().filter(|f| f.item == ELECTRICITY).map(|f| f.rate * 1e6).sum::<f64>();
        plan.pollution += line.pollution;
    }
    plan.fuel = fuel.into_iter().map(|(item, rate)| Flow { item, rate }).collect();

    for item in goals.keys() {
        balance.entry(item).or_default();
    }
    for (item, (made, used)) in balance {
        let goal = goals.get(item).copied().unwrap_or(0.0);
        let extra = made - used - goal;
        let noise = 1e-7 * (made + used + goal).max(1e-3);
        if extra < -noise {
            plan.imports.push(Flow { item: item.into(), rate: -extra });
        } else if extra > noise {
            plan.surplus.push(Flow { item: item.into(), rate: extra });
        }
    }
    let by_rate = |a: &Flow, b: &Flow| b.rate.total_cmp(&a.rate);
    plan.imports.sort_by(by_rate);
    plan.surplus.sort_by(by_rate);
    plan
}

fn flow_per_craft<'a>(recipe: &'a Recipe, rates: &Rates) -> BTreeMap<&'a str, (f64, f64)> {
    let mut flow: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
    for out in &recipe.outputs {
        flow.entry(&out.item).or_default().0 += out.amount + out.bonus_amount * rates.effect.productivity;
    }
    for input in &recipe.inputs {
        flow.entry(&input.item).or_default().1 += input.amount;
    }
    flow
}

fn goal_rates(
    db: &Db,
    config: &Config,
    workshop: &Workshop,
    active: &[Active],
    plan: &mut Plan,
) -> BTreeMap<String, f64> {
    let mut goals: BTreeMap<String, f64> = BTreeMap::new();
    for goal in &workshop.goals {
        let maker = active.iter().find(|a| a.net(&goal.item) > EPS);
        if maker.is_none() {
            plan.warnings.push(tr!("{item}: no recipe in the workshop makes it", item = db.title(&goal.item)));
        }
        let rate = match goal.amount {
            Amount::PerSecond(x) | Amount::Megawatts(x) => x,
            Amount::PerMinute(x) => x / 60.0,
            Amount::Belts(n) => n * config.belt_rate(db),
            Amount::Machines(n) => maker.map_or(0.0, |a| n * a.rates.crafts_per_sec * a.net(&goal.item)),
        };
        let rate = if rate.is_finite() { rate.max(0.0) } else { 0.0 };
        *goals.entry(goal.item.clone()).or_default() += rate;
        match plan.outputs.iter_mut().find(|f| f.item == goal.item) {
            Some(flow) => flow.rate += rate,
            None => plan.outputs.push(Flow { item: goal.item.clone(), rate }),
        }
    }
    goals
}

fn optimize(db: &Db, active: &[Active], goals: &BTreeMap<String, f64>) -> (Vec<f64>, Vec<(String, f64)>) {
    let mut inner: Vec<&str> = active
        .iter()
        .flat_map(|a| a.flow.keys().copied().filter(|item| a.net(item) > EPS))
        .collect();
    inner.sort_unstable();
    inner.dedup();

    let raw_cost = |item: &str| {
        if db.recipes.contains_key(&format!("pump:{item}")) {
            COST_PUMPED
        } else if db.items.get(item).is_some_and(|i| i.fluid) {
            COST_FLUID
        } else {
            COST_ITEM
        }
    };

    // Only loops can run short, everything else is made from imports. The warning then names the cause
    // instead of the final product.
    let looped: Vec<&str> = inner.iter().copied().filter(|item| on_loop(active, &inner, item)).collect();

    let vars = active.len() + looped.len();
    let mut cost = Vec::with_capacity(vars);
    for a in active {
        let raw: f64 = a
            .flow
            .keys()
            .map(|item| {
                let net = a.net(item);
                if matches!(a.recipe.kind, RecipeKind::Mining | RecipeKind::Pump) && net > 0.0 {
                    net * raw_cost(item)
                } else if net < 0.0 && inner.binary_search(item).is_err() {
                    -net * raw_cost(item)
                } else {
                    0.0
                }
            })
            .sum();
        cost.push(Cost { shortage: 0.0, raw: raw + COST_MACHINE / a.rates.crafts_per_sec });
    }
    cost.extend(looped.iter().map(|_| Cost { shortage: 1.0, raw: 0.0 }));

    let mut rows = Vec::with_capacity(inner.len());
    let mut need = Vec::with_capacity(inner.len());
    for item in &inner {
        let mut row: Vec<f64> = active.iter().map(|a| a.net(item)).collect();
        row.extend(looped.iter().map(|l| if l == item { 1.0 } else { 0.0 }));
        rows.push(row);
        need.push(goals.get(*item).copied().unwrap_or(0.0));
    }

    let x = dual_simplex(cost, rows, need);
    let shortage = looped
        .iter()
        .zip(&x[active.len()..])
        .filter(|(_, rate)| **rate > 1e-7)
        .map(|(item, rate)| (item.to_string(), *rate))
        .collect();
    (x[..active.len()].to_vec(), shortage)
}

fn on_loop(active: &[Active], inner: &[&str], item: &str) -> bool {
    let mut seen: Vec<&str> = vec![];
    let mut queue = vec![item];
    while let Some(next) = queue.pop() {
        for a in active.iter().filter(|a| a.net(next) > EPS) {
            for &input in a.flow.keys().filter(|i| a.net(i) < 0.0 && inner.binary_search(i).is_ok()) {
                if input == item {
                    return true;
                }
                if !seen.contains(&input) {
                    seen.push(input);
                    queue.push(input);
                }
            }
        }
    }
    false
}

#[derive(Debug, Clone, Copy)]
// A single penalty like 1e6 is comparable to the raw material price of expensive items.
struct Cost {
    shortage: f64,
    raw: f64,
}

impl Cost {
    fn scale(self, k: f64) -> Cost {
        Cost { shortage: self.shortage * k, raw: self.raw * k }
    }

    fn compare(self, other: Cost) -> Ordering {
        let scale = self.shortage.abs().max(other.shortage.abs()).max(1.0);
        if (self.shortage - other.shortage).abs() > EPS * scale {
            self.shortage.total_cmp(&other.shortage)
        } else {
            self.raw.total_cmp(&other.raw)
        }
    }
}

fn dual_simplex(mut cost: Vec<Cost>, rows: Vec<Vec<f64>>, need: Vec<f64>) -> Vec<f64> {
    // Prices are non-negative, so the slack basis is dual feasible and no first phase is needed.
    let (vars, n) = (cost.len(), rows.len());
    let width = vars + n;
    cost.resize(width, Cost { shortage: 0.0, raw: 0.0 });

    let mut table: Vec<Vec<f64>> = rows
        .iter()
        .zip(&need)
        .enumerate()
        .map(|(i, (row, b))| {
            let mut t: Vec<f64> = row.iter().map(|a| -a).collect();
            t.resize(width + 1, 0.0);
            t[vars + i] = 1.0;
            t[width] = -b;
            t
        })
        .collect();
    let mut basis: Vec<usize> = (vars..width).collect();
    let limit = 50 * (width + 10);

    for step in 0..limit {
        // Switching to the first violated row in the second half rules out cycling.
        let bad = (0..n).filter(|&i| table[i][width] < -EPS);
        let row = if step < limit / 2 {
            bad.min_by(|&a, &b| table[a][width].total_cmp(&table[b][width]))
        } else {
            bad.min_by_key(|&i| basis[i])
        };
        let Some(r) = row else { break };
        let entering = (0..width)
            .filter(|&j| table[r][j] < -EPS)
            .min_by(|&a, &b| {
                let ratio = |j: usize| cost[j].scale(-1.0 / table[r][j]);
                ratio(a).compare(ratio(b))
            });
        let Some(c) = entering else { break };

        let pivot = table[r][c];
        table[r].iter_mut().for_each(|v| *v /= pivot);
        let source = table[r].clone();
        for (i, other) in table.iter_mut().enumerate() {
            let k = other[c];
            if i != r && k != 0.0 {
                other.iter_mut().zip(&source).for_each(|(v, s)| *v -= k * s);
                other[c] = 0.0;
            }
        }
        let k = cost[c];
        for (value, s) in cost.iter_mut().zip(&source) {
            value.shortage -= k.shortage * s;
            value.raw -= k.raw * s;
        }
        cost[c] = Cost { shortage: 0.0, raw: 0.0 };
        basis[r] = c;
    }

    let mut x = vec![0.0; vars];
    for (i, &var) in basis.iter().enumerate() {
        if var < vars && table[i][width] > EPS {
            x[var] = table[i][width];
        }
    }
    x
}

fn fuel_per_craft<'a>(db: &'a Db, chosen: [Option<&String>; 3], machine: &str, rates: &Rates) -> Option<Fuel<'a>> {
    let Energy::Burner { categories, effectivity } = &db.machines.get(machine)?.energy else { return None };
    let fits = |item: &Item| item.fuel_value > 0.0 && item.fuel_categories.iter().any(|c| categories.contains(c));
    let chosen = chosen.into_iter().flatten().filter_map(|f| db.items.get_key_value(f)).find(|(_, item)| fits(item));
    let (name, item) = chosen.or_else(|| db.items.iter().find(|(_, item)| fits(item)))?;
    let watts = rates.power / if *effectivity > 0.0 { *effectivity } else { 1.0 };
    let amount = watts / rates.crafts_per_sec / item.fuel_value;
    Some(Fuel { item: name, amount, emissions: item.fuel_emissions, own: false })
}
