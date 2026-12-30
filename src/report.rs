use crate::calc::Setup;
use crate::config::{Config, beacons_label, modules_label};
use crate::data::Db;
use crate::solve::{Flow, Plan};
use crate::workshop::Workshop;
use unicode_width::UnicodeWidthStr;

pub fn num(x: f64) -> String {
    let a = x.abs();
    let digits = if a >= 1000.0 { 0 } else if a >= 100.0 { 1 } else if a >= 1.0 { 2 } else { 3 };
    let s = format!("{x:.digits$}");
    if s.contains('.') {
        let t = s.trim_end_matches('0').trim_end_matches('.');
        if t == "-0" { "0".into() } else { t.into() }
    } else {
        s
    }
}

pub fn watts(w: f64) -> String {
    if w >= 1e9 {
        format!("{} GW", num(w / 1e9))
    } else if w >= 1e6 {
        format!("{} MW", num(w / 1e6))
    } else {
        format!("{} kW", num(w / 1e3))
    }
}

pub fn is_power(db: &Db, item: &str) -> bool {
    db.items.get(item).is_some_and(|i| i.power)
}

pub fn amount(db: &Db, flow: &Flow) -> String {
    if is_power(db, &flow.item) { watts(flow.rate * 1e6) } else { num(flow.rate) }
}

pub fn rate(db: &Db, flow: &Flow) -> String {
    amount(db, flow) + if is_power(db, &flow.item) { "" } else { "/s" }
}

pub fn percent(x: f64) -> String {
    format!("{}{}%", if x > 0.0 { "+" } else { "" }, num(x * 100.0))
}

pub fn table(head: &[&str], right: &[bool], rows: &[Vec<String>]) -> String {
    let mut width: Vec<usize> = head.iter().map(|h| h.width()).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            width[i] = width[i].max(cell.width());
        }
    }
    let line = |cells: Vec<&str>| {
        let mut out = String::new();
        for (i, cell) in cells.iter().enumerate() {
            let pad = " ".repeat(width[i] - cell.width());
            if i > 0 {
                out.push_str("  ");
            }
            if right[i] {
                out.push_str(&pad);
                out.push_str(cell);
            } else {
                out.push_str(cell);
                out.push_str(&pad);
            }
        }
        out.trim_end().to_string() + "\n"
    };
    let mut out = line(head.to_vec());
    let total = width.iter().sum::<usize>() + 2 * width.len().saturating_sub(1);
    out.push_str(&("-".repeat(total) + "\n"));
    for row in rows {
        out.push_str(&line(row.iter().map(String::as_str).collect()));
    }
    out
}

pub fn plan(db: &Db, config: &Config, workshop: &Workshop, plan: &Plan) -> String {
    let mut out = String::new();
    let goals: Vec<String> =
        workshop.goals.iter().map(|g| format!("{} {}", db.title(&g.item), g.amount.label())).collect();
    out.push_str(&format!("{}\n\n", goals.join(", ")));

    let has_modules = plan.lines.iter().any(|l| !l.setup.modules.is_empty());
    let has_beacons = plan.lines.iter().any(|l| !l.setup.beacons.is_empty());
    let mut head = vec!["Recipe", "Machine", "Build", "Exact"];
    let mut right = vec![false, false, true, true];
    for (show, title) in [(has_modules, "Modules"), (has_beacons, "Beacons")] {
        if show {
            head.push(title);
            right.push(false);
        }
    }
    head.push("Output");
    right.push(false);
    let rows: Vec<Vec<String>> = plan
        .lines
        .iter()
        .map(|l| {
            let mut row = vec![
                db.title(&l.recipe),
                machine_label(db, &l.setup),
                l.machines_ceil().to_string(),
                num(l.machines),
            ];
            if has_modules {
                row.push(modules_label(&l.setup.modules));
            }
            if has_beacons {
                row.push(beacons_label(&l.setup.beacons));
            }
            let made: Vec<String> =
                l.outputs.iter().map(|f| format!("{} {}", db.title(&f.item), rate(db, f))).collect();
            row.push(made.join(", "));
            row
        })
        .collect();
    out.push_str(&table(&head, &right, &rows));

    for (title, flows) in [("Imports", &plan.imports), ("Surplus", &plan.surplus)] {
        if !flows.is_empty() {
            let rows: Vec<Vec<String>> = flows
                .iter()
                .map(|f| vec![db.title(&f.item), amount(db, f), belts(db, config, f)])
                .collect();
            out.push_str(&format!("\n{}", table(&[title, "per second", "belts"], &[false, true, true], &rows)));
        }
    }
    out.push('\n');
    if plan.electricity > 0.0 {
        out.push_str(&format!("Electricity: {}", watts(plan.electricity)));
        out.push_str(if has_beacons { ", beacons not included\n" } else { "\n" });
    }
    if plan.electricity_made > 0.0 {
        out.push_str(&format!("Electricity made: {}\n", watts(plan.electricity_made)));
    }
    for f in &plan.fuel {
        out.push_str(&format!("Fuel: {} {}/s\n", db.title(&f.item), num(f.rate)));
    }
    for w in &plan.warnings {
        out.push_str(&format!("Warning: {w}\n"));
    }
    out
}

pub fn machine_label(db: &Db, setup: &Setup) -> String {
    let title = db.title(&setup.machine);
    match db.qualities.get(&setup.quality) {
        Some(q) if q.level > 0 => format!("{title} ({})", q.title.to_lowercase()),
        _ => title,
    }
}

pub fn belts(db: &Db, config: &Config, flow: &Flow) -> String {
    if db.items.get(&flow.item).is_some_and(|i| i.fluid || i.power) {
        return String::new();
    }
    num(flow.rate / config.belt_rate(db))
}
