use super::app::{App, Focus, Message, Screen};
use super::modal::{Modal, Picker, Prompt};
use crate::config::{beacons_label, modules_label};
use crate::report::{self, belts, machine_label, num, percent, watts};
use crate::solve::{Flow, LinePlan, Plan};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Clear, List, ListItem, Paragraph, Row, Table, Wrap};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const MIN: (u16, u16) = (60, 16);

fn fit(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.into();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        used += w;
        out.push(c);
    }
    if width > 0 {
        out.push('…');
    }
    out
}

fn right(text: &str, width: usize) -> String {
    let text = fit(text, width);
    format!("{}{text}", " ".repeat(width.saturating_sub(text.width())))
}

fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}

fn block(title: &str, focused: bool) -> Block<'_> {
    let style = if focused { Style::new().fg(Color::Cyan) } else { dim() };
    let title_style = if focused { style.add_modifier(Modifier::BOLD) } else { Style::new() };
    Block::bordered().border_style(style).title(Span::styled(format!(" {title} "), title_style))
}

fn highlight(focused: bool) -> Style {
    if focused {
        Style::new().add_modifier(Modifier::REVERSED)
    } else {
        Style::new().add_modifier(Modifier::BOLD)
    }
}

fn hints(keys: &[(&str, &str)], width: usize) -> Line<'static> {
    let mut spans = vec![];
    let mut used = 0;
    for (key, what) in keys {
        let gap = if used == 0 { 0 } else { 2 };
        let size = gap + key.width() + 1 + what.width();
        if used + size > width {
            break;
        }
        used += size;
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(key.to_string(), Style::new().fg(Color::Yellow)));
        spans.push(Span::raw(format!(" {what}")));
    }
    Line::from(spans)
}

impl App {
    pub fn render(&mut self, frame: &mut Frame) {
        let area = frame.area();
        if area.width < MIN.0 || area.height < MIN.1 {
            let text = format!("The terminal is too small: at least {}x{} is needed", MIN.0, MIN.1);
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), area);
            return;
        }
        let [title, body, energy, status, keys] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(area);
        self.render_title(frame, title);
        match self.screen {
            Screen::Main => self.render_main(frame, body),
            Screen::Settings => self.render_settings(frame, body),
        }
        self.render_energy(frame, energy);
        self.render_status(frame, status);
        self.render_hints(frame, keys);
        match self.modal.clone() {
            Some(Modal::Pick(mut picker)) => {
                self.render_picker(frame, body, &mut picker);
                self.modal = Some(Modal::Pick(picker));
            }
            Some(Modal::Prompt(prompt)) => render_prompt(frame, body, &prompt),
            Some(Modal::Confirm(confirm)) => {
                let inner = popup(frame, body, "Confirm", 60, 5);
                let text = vec![
                    Line::raw(confirm.text.clone()),
                    hints(&[("Enter", "delete"), ("Esc", "cancel")], inner.width as usize),
                ];
                frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), inner);
            }
            Some(Modal::Help { scroll }) => {
                let scroll = render_help(frame, body, scroll);
                self.modal = Some(Modal::Help { scroll });
            }
            None => {}
        }
    }

    fn render_title(&self, frame: &mut Frame, area: Rect) {
        let name = match self.screen {
            Screen::Main => self.current().map_or(String::new(), |w| w.name.clone()),
            Screen::Settings => "Settings".into(),
        };
        let version = format!("Factorio {} ", self.db.game_version);
        let left = (area.width as usize).saturating_sub(version.width() + 8);
        let line = Line::from(vec![
            Span::styled(" fac ", Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
            Span::styled(fit(&name, left), Style::new().add_modifier(Modifier::BOLD)),
        ]);
        frame.render_widget(line, area);
        frame.render_widget(Line::styled(version, dim()).right_aligned(), area);
    }

    fn render_main(&mut self, frame: &mut Frame, area: Rect) {
        let left = if area.width >= 110 { 28 } else { 18 };
        let [shops, right] =
            Layout::horizontal([Constraint::Length(left), Constraint::Fill(1)]).areas(area);
        self.render_shops(frame, shops);
        let Some(goals) = self.current().map(|w| w.goals.len() as u16) else {
            return render_welcome(frame, right);
        };
        let plan = self.plan.take().unwrap_or_default();
        let flows = plan.imports.len().max(plan.outputs.len() + plan.surplus.len()) as u16;
        let goals = (goals.max(1) + 2).min(5);
        let flows = (flows.max(1) + 2).min((right.height / 3).max(5));
        let [top, middle, bottom] = Layout::vertical([
            Constraint::Length(goals),
            Constraint::Fill(1),
            Constraint::Length(flows),
        ])
        .areas(right);
        let [imports, outputs] =
            Layout::horizontal([Constraint::Percentage(55), Constraint::Fill(1)]).areas(bottom);
        self.render_goals(frame, top, &plan);
        self.render_lines(frame, middle, &plan);
        self.render_imports(frame, imports, &plan);
        self.render_outputs(frame, outputs, &plan);
        self.plan = Some(plan);
    }

    fn render_shops(&mut self, frame: &mut Frame, area: Rect) {
        let focused = self.focus == Focus::Shops;
        let width = area.width.saturating_sub(2) as usize;
        let items: Vec<ListItem> =
            self.shops.iter().map(|w| ListItem::new(fit(&w.name, width))).collect();
        let list = List::new(items)
            .block(block("Workshops", focused))
            .highlight_style(highlight(focused));
        frame.render_stateful_widget(list, area, &mut self.shop);
    }

    fn render_goals(&mut self, frame: &mut Frame, area: Rect, plan: &Plan) {
        let focused = self.focus == Focus::Goals;
        let width = (area.width.saturating_sub(2)) as usize;
        let rows: Vec<Row> = self
            .current()
            .map(|w| w.goals.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|g| {
                let label = g.amount.label();
                let rate = plan.outputs.iter().find(|f| f.item == g.item);
                let exact = rate.map(|f| report::rate(&self.db, f)).filter(|r| *r != label);
                let value = match exact {
                    Some(rate) => format!("{label} = {rate}"),
                    None => label,
                };
                let title = fit(&self.db.title(&g.item), width.saturating_sub(value.width() + 2));
                Row::new(vec![Cell::from(Line::from(vec![
                    Span::raw(title + "  "),
                    Span::styled(value, Style::new().fg(Color::Green)),
                ]))])
            })
            .collect();
        if rows.is_empty() {
            let text = "No goals: g adds one";
            frame.render_widget(Paragraph::new(text).style(dim()).block(block("Goals", focused)), area);
            return;
        }
        let table = Table::new(rows, [Constraint::Fill(1)])
            .block(block("Goals", focused))
            .row_highlight_style(highlight(focused));
        frame.render_stateful_widget(table, area, &mut self.goal);
    }

    fn render_lines(&mut self, frame: &mut Frame, area: Rect, plan: &Plan) {
        let focused = self.focus == Focus::Lines;
        let inner = area.width.saturating_sub(2) as usize;
        let lines = self.current().map(|w| w.lines.clone()).unwrap_or_default();
        if lines.is_empty() {
            let text = "No recipes: add a goal (g) or make something from the imports (Enter)";
            let text = Paragraph::new(text).style(dim()).wrap(Wrap { trim: true });
            frame.render_widget(text.block(block("Recipes", focused)), area);
            return;
        }
        let cells: Vec<LineCells> =
            lines.iter().enumerate().map(|(i, l)| self.line_cells(&l.recipe, plan, i)).collect();
        let need = |head: &str, limit: usize, get: fn(&LineCells) -> &String| {
            cells.iter().map(|c| get(c).width()).chain([head.width()]).max().unwrap_or(0).min(limit)
        };
        let wide = inner >= 100;
        let build = need("Build", 7, |c| &c.build);
        let exact = need("Exact", 7, |c| &c.exact);
        let show = |get: fn(&LineCells) -> &String| wide || cells.iter().any(|c| !get(c).is_empty());
        let modules = if show(|c| &c.modules) {
            need("Modules", if wide { 24 } else { 8 }, |c| &c.modules)
        } else {
            0
        };
        let beacons = if show(|c| &c.beacons) {
            need("Beacons", if wide { 24 } else { 8 }, |c| &c.beacons)
        } else {
            0
        };
        let output = if wide {
            need("Output/s", 40, |c| &c.output)
        } else {
            need("Output/s", 9, |c| &c.rate)
        };
        let numbers = [build, exact, modules, beacons, output];
        let gaps = 1 + numbers.iter().filter(|w| **w > 0).count();
        let rest = inner.saturating_sub(numbers.iter().sum::<usize>() + gaps);
        let machine = need("Machine", rest, |c| &c.machine);
        let recipe = need("Recipe", rest, |c| &c.recipe).min((rest / 2).max(rest - machine));
        let machine = machine.min(rest - recipe);
        let widths = [recipe, machine, build, exact, modules, beacons, output];
        let shown = |i: &usize| widths[*i] > 0;
        let head = ["Recipe", "Machine", "Build", "Exact", "Modules", "Beacons", "Output/s"];
        let header = Row::new((0..widths.len()).filter(shown).map(|i| {
            let number = i == 2 || i == 3 || (i == 6 && !wide);
            if number { right(head[i], widths[i]) } else { fit(head[i], widths[i]) }
        }))
        .style(dim());
        let own = Style::new().fg(Color::Cyan);
        let mark = |mine: bool| if mine { own } else { Style::new() };
        let rows: Vec<Row> = cells
            .iter()
            .zip(&lines)
            .map(|(c, l)| {
                let output = if wide { fit(&c.output, output) } else { right(&c.rate, output) };
                let row = [
                    Cell::from(fit(&c.recipe, recipe)),
                    Cell::from(fit(&c.machine, machine))
                        .style(mark(l.machine.is_some() || l.quality.is_some())),
                    Cell::from(right(&c.build, build))
                        .style(Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
                    Cell::from(right(&c.exact, exact)),
                    Cell::from(fit(&c.modules, modules)).style(mark(l.modules.is_some())),
                    Cell::from(fit(&c.beacons, beacons)).style(mark(l.beacons.is_some())),
                    Cell::from(output),
                ];
                Row::new(row.into_iter().enumerate().filter(|(i, _)| shown(i)).map(|(_, c)| c))
            })
            .collect();
        let detail = self
            .line
            .selected()
            .and_then(|i| line_plan(plan, i, &lines.get(i)?.recipe))
            .map(|l| self.line_detail(l))
            .unwrap_or_default();
        let detail = if detail.is_empty() { detail } else { format!(" {detail} ") };
        let widths = widths.into_iter().filter(|w| *w > 0).map(|w| Constraint::Length(w as u16));
        let table = Table::new(rows, widths)
            .column_spacing(1)
            .header(header)
            .block(
                block("Recipes", focused)
                    .title_bottom(Line::styled(fit(&detail, inner), Style::new())),
            )
            .row_highlight_style(highlight(focused));
        frame.render_stateful_widget(table, area, &mut self.line);
    }

    fn line_cells(&self, recipe: &str, plan: &Plan, i: usize) -> LineCells {
        let title = self.db.title(recipe);
        let Some(l) = line_plan(plan, i, recipe) else {
            return LineCells { recipe: title, machine: "no machine".into(), ..Default::default() };
        };
        let main = self.main_output(l);
        let rate = main.map(|f| report::amount(&self.db, f)).unwrap_or_default();
        let output = l
            .outputs
            .iter()
            .map(|f| {
                let amount = report::amount(&self.db, f);
                if l.outputs.len() == 1 { amount } else { format!("{amount} {}", self.db.title(&f.item)) }
            })
            .collect::<Vec<_>>()
            .join(", ");
        LineCells {
            recipe: title,
            machine: machine_label(&self.db, &l.setup),
            build: l.machines_ceil().to_string(),
            exact: num(l.machines),
            modules: modules_label(&l.setup.modules),
            beacons: beacons_label(&l.setup.beacons),
            rate: if l.outputs.len() > 1 { format!("{rate}+") } else { rate },
            output,
        }
    }

    fn main_output<'a>(&self, l: &'a LinePlan) -> Option<&'a Flow> {
        let goals = self.current().map(|w| w.goals.as_slice()).unwrap_or_default();
        l.outputs
            .iter()
            .find(|f| goals.iter().any(|g| g.item == f.item))
            .or_else(|| l.outputs.iter().max_by(|a, b| a.rate.total_cmp(&b.rate)))
    }

    fn line_detail(&self, l: &LinePlan) -> String {
        let speed = self.db.recipes.get(&l.recipe).map_or(0.0, |r| r.time) * l.rates.crafts_per_sec;
        let names = format!("{}: {}", self.db.title(&l.recipe), machine_label(&self.db, &l.setup));
        let mut parts = vec![names, format!("speed {}", num(speed))];
        if l.rates.effect.productivity > 0.0 {
            parts.push(format!("prod. {}", percent(l.rates.effect.productivity)));
        }
        if l.rates.power > 0.0 {
            parts.push(format!("{} per machine", watts(l.rates.power + l.rates.drain)));
        }
        parts.join(", ")
    }

    fn render_imports(&mut self, frame: &mut Frame, area: Rect, plan: &Plan) {
        let focused = self.focus == Focus::Imports;
        let title = "Imports: per second, belts";
        if plan.imports.is_empty() {
            let text = Paragraph::new("Nothing to import").style(dim());
            frame.render_widget(text.block(block(title, focused)), area);
            return;
        }
        let width = area.width.saturating_sub(2) as usize;
        let widths = self.flow_widths(&plan.imports, &[], width);
        let rows: Vec<Row> = plan.imports.iter().map(|f| self.flow_row(f, widths, None)).collect();
        let table = Table::new(rows, widths.map(|w| Constraint::Length(w as u16)))
            .column_spacing(1)
            .block(block(title, focused))
            .row_highlight_style(highlight(focused));
        frame.render_stateful_widget(table, area, &mut self.import);
    }

    fn flow_widths(&self, a: &[Flow], b: &[Flow], width: usize) -> [usize; 3] {
        let flows = || a.iter().chain(b);
        let rate = flows().map(|f| report::amount(&self.db, f).width()).max().unwrap_or(0);
        let belt = flows().map(|f| belts(&self.db, &self.config, f).width()).max().unwrap_or(0);
        [width.saturating_sub(rate + belt + 3), rate + 1, belt]
    }

    fn flow_row(&self, flow: &Flow, widths: [usize; 3], style: Option<Color>) -> Row<'static> {
        let style = style.map_or(Style::new(), |c| Style::new().fg(c));
        Row::new(vec![
            Cell::from(fit(&self.db.title(&flow.item), widths[0])).style(style),
            Cell::from(right(&report::amount(&self.db, flow), widths[1])),
            Cell::from(right(&belts(&self.db, &self.config, flow), widths[2])),
        ])
    }

    fn render_outputs(&self, frame: &mut Frame, area: Rect, plan: &Plan) {
        let width = area.width.saturating_sub(2) as usize;
        let title = if plan.surplus.is_empty() { "Output" } else { "Output, surplus in yellow" };
        let widths = self.flow_widths(&plan.outputs, &plan.surplus, width);
        let made = plan.outputs.iter().map(|f| self.flow_row(f, widths, Some(Color::Green)));
        let extra = plan.surplus.iter().map(|f| self.flow_row(f, widths, Some(Color::Yellow)));
        let rows: Vec<Row> = made.chain(extra).collect();
        let hidden = rows.len().saturating_sub(area.height.saturating_sub(2) as usize);
        let mut block = block(title, false);
        if hidden > 0 {
            block = block.title_bottom(Line::raw(format!(" {hidden} more ")).right_aligned());
        }
        let table = Table::new(rows, widths.map(|w| Constraint::Length(w as u16)))
            .column_spacing(1)
            .block(block);
        frame.render_widget(table, area);
    }

    fn render_settings(&mut self, frame: &mut Frame, area: Rect) {
        let settings = self.settings();
        let label = settings.iter().map(|s| self.setting_label(s).width()).max().unwrap_or(0).min(40);
        let value = (area.width as usize).saturating_sub(label + 4);
        let rows: Vec<Row> = settings
            .iter()
            .map(|s| {
                Row::new(vec![
                    Cell::from(fit(&self.setting_label(s), label)),
                    Cell::from(fit(&self.setting_value(s), value))
                        .style(Style::new().fg(Color::Green)),
                ])
            })
            .collect();
        let table = Table::new(rows, [Constraint::Length(label as u16), Constraint::Fill(1)])
            .column_spacing(2)
            .block(block("Defaults for all workshops", true))
            .row_highlight_style(highlight(true));
        frame.render_stateful_widget(table, area, &mut self.setting);
    }

    fn render_energy(&self, frame: &mut Frame, area: Rect) {
        let Some(plan) = self.plan.as_ref().filter(|_| self.current().is_some()) else { return };
        let mut parts = vec![];
        if plan.electricity > 0.0 {
            let beacons = plan.lines.iter().any(|l| !l.setup.beacons.is_empty());
            let note = if beacons { " without beacons" } else { "" };
            parts.push(format!("Electricity: {}{note}", watts(plan.electricity)));
        }
        if plan.electricity_made > 0.0 {
            parts.push(format!("Electricity made: {}", watts(plan.electricity_made)));
        }
        if !plan.fuel.is_empty() {
            let fuel: Vec<String> = plan
                .fuel
                .iter()
                .map(|f| format!("{} {}/s", self.db.title(&f.item), num(f.rate)))
                .collect();
            parts.push(format!("Fuel: {}", fuel.join(", ")));
        }
        let text = fit(&parts.join("   "), area.width as usize - 1);
        frame.render_widget(Line::raw(format!(" {text}")), area);
    }

    fn render_status(&self, frame: &mut Frame, area: Rect) {
        let width = area.width as usize - 1;
        let (text, color) = match (&self.message, &self.plan) {
            (Some(Message::Error(text)), _) => (text.clone(), Color::Red),
            (Some(Message::Info(text)), _) => (text.clone(), Color::Green),
            (None, Some(plan)) if !plan.warnings.is_empty() => {
                let more = plan.warnings.len() - 1;
                let first = &plan.warnings[0];
                let tail = if more > 0 { format!(" (and {more} more)") } else { String::new() };
                (fit(first, width - tail.width()) + &tail, Color::Yellow)
            }
            _ => return,
        };
        let text = text.replace('\n', " ");
        frame.render_widget(Line::styled(format!(" {}", fit(&text, width)), color), area);
    }

    fn render_hints(&self, frame: &mut Frame, area: Rect) {
        let keys: &[(&str, &str)] = match (&self.modal, self.screen) {
            (Some(Modal::Pick(p)), _) if p.quality.is_some() => {
                &[("Enter", "select"), ("←→", "quality"), ("letters", "filter"), ("Esc", "cancel")]
            }
            (Some(Modal::Pick(_)), _) => {
                &[("Enter", "select"), ("↑↓", "list"), ("letters", "filter"), ("Esc", "cancel")]
            }
            (Some(Modal::Prompt(_)), _) => {
                &[("Enter", "done"), ("Ctrl+U", "clear"), ("Esc", "cancel")]
            }
            (Some(Modal::Confirm(_)), _) => &[("Enter", "delete"), ("Esc", "cancel")],
            (Some(Modal::Help { .. }), _) => &[("↑↓", "scroll"), ("Esc", "close")],
            (None, Screen::Settings) => &[
                ("Enter", "change"),
                ("o", "modules for a machine"),
                ("b", "beacons for a machine"),
                ("d", "remove"),
                ("Esc", "back"),
            ],
            (None, Screen::Main) if self.shops.is_empty() => {
                &[("n", "new workshop"), ("s", "settings"), ("?", "help"), ("q", "quit")]
            }
            (None, Screen::Main) => match self.focus {
                Focus::Shops => &[
                    ("n", "new"),
                    ("Enter", "open"),
                    ("r", "rename"),
                    ("d", "delete"),
                    ("s", "settings"),
                    ("?", "help"),
                    ("q", "quit"),
                ],
                Focus::Goals => &[
                    ("Enter", "amount"),
                    ("a", "add"),
                    ("d", "delete"),
                    ("Tab", "next"),
                    ("?", "help"),
                    ("q", "quit"),
                ],
                Focus::Lines => &[
                    ("Enter", "menu"),
                    ("m", "machine"),
                    ("o", "modules"),
                    ("b", "beacons"),
                    ("r", "recipe"),
                    ("d", "remove"),
                    ("?", "help"),
                    ("c", "chain"),
                ],
                Focus::Imports => &[
                    ("Enter", "make in the workshop"),
                    ("c", "whole chain"),
                    ("Tab", "next"),
                    ("?", "help"),
                    ("q", "quit"),
                ],
            },
        };
        let width = area.width as usize - 1;
        let mut line = hints(keys, width);
        line.spans.insert(0, Span::raw(" "));
        frame.render_widget(line, area);
    }

    fn render_picker(&self, frame: &mut Frame, area: Rect, picker: &mut Picker) {
        let rows = picker.all.len().clamp(3, 18) as u16;
        let extra = 2 + u16::from(picker.quality.is_some());
        let inner = popup(frame, area, &picker.title, 76, rows + extra + 2);
        let [input, quality, gap, list] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(extra - 2),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(inner);
        render_input(frame, input, &picker.input, "Search: ");
        if let Some(q) = &picker.quality {
            let line = Line::from(vec![
                Span::raw("Quality: "),
                Span::styled(
                    format!("← {} →", self.quality_title(q)),
                    Style::new().fg(Color::Yellow),
                ),
            ]);
            frame.render_widget(line, quality);
        }
        frame.render_widget(Line::styled("─".repeat(gap.width as usize), dim()), gap);
        if picker.rows.is_empty() {
            frame.render_widget(Line::styled("Nothing found", dim()), list);
            return;
        }
        let width = list.width as usize;
        let longest = picker.rows.iter().map(|r| r.title.width()).max().unwrap_or(0);
        let title = longest.min(width * 3 / 5);
        let detail = width.saturating_sub(title + 2);
        let items: Vec<ListItem> = picker
            .rows
            .iter()
            .map(|r| {
                let name = fit(&r.title, title);
                let pad = " ".repeat(title - name.width() + 2);
                ListItem::new(Line::from(vec![
                    Span::raw(name + &pad),
                    Span::styled(fit(&r.detail, detail), dim()),
                ]))
            })
            .collect();
        let widget = List::new(items).highlight_style(highlight(true));
        frame.render_stateful_widget(widget, list, &mut picker.state);
    }
}

#[derive(Default)]
struct LineCells {
    recipe: String,
    machine: String,
    build: String,
    exact: String,
    modules: String,
    beacons: String,
    rate: String,
    output: String,
}

fn line_plan<'a>(plan: &'a Plan, i: usize, recipe: &str) -> Option<&'a LinePlan> {
    plan.lines
        .get(i)
        .filter(|l| l.recipe == recipe)
        .or_else(|| plan.lines.iter().find(|l| l.recipe == recipe))
}

fn popup(frame: &mut Frame, area: Rect, title: &str, width: u16, height: u16) -> Rect {
    let width = width.min(area.width.saturating_sub(2));
    let height = height.min(area.height);
    let area = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    };
    let title = fit(title, width.saturating_sub(4) as usize);
    let block = block(&title, true);
    let inner = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    inner
}

fn render_input(frame: &mut Frame, area: Rect, input: &super::input::Input, label: &str) {
    let start = label.width() as u16;
    let room = area.width.saturating_sub(start) as usize;
    let (text, cursor) = input.window(room);
    let line = Line::from(vec![
        Span::styled(label.to_string(), dim()),
        Span::styled(text, Style::new().add_modifier(Modifier::BOLD)),
    ]);
    frame.render_widget(line, area);
    frame.set_cursor_position((area.x + start + cursor as u16, area.y));
}

fn render_prompt(frame: &mut Frame, area: Rect, prompt: &Prompt) {
    let inner = popup(frame, area, &prompt.title, 70, 5);
    let [input, _, hint] = Layout::vertical([Constraint::Length(1); 3]).areas(inner);
    render_input(frame, input, &prompt.input, "> ");
    frame.render_widget(Line::styled(fit(&prompt.hint, hint.width as usize), dim()), hint);
}

fn render_welcome(frame: &mut Frame, area: Rect) {
    let key = |k: &str| Span::styled(k.to_string(), Style::new().fg(Color::Yellow));
    let text = vec![
        Line::raw("No workshops yet."),
        Line::raw(""),
        Line::from(vec![Span::raw("Press "), key("n"), Span::raw(" to create the first one:")]),
        Line::raw("1. find an item, for example \"iron plate\";"),
        Line::raw("2. enter an amount: 15/s per second, 1b belt, 10x machines."),
        Line::raw(""),
        Line::from(vec![
            Span::raw("Default furnace, assembler and modules: "),
            key("s"),
            Span::raw("."),
        ]),
    ];
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: true }).block(block("Start", false)),
        area,
    );
}

const HELP: &str = "\
Keys also work in the Russian keyboard layout.

Everywhere
  Tab, ← →     switch between panels
  ↑ ↓          select a row, PgUp and PgDn page through
  n            new workshop
  g            add a goal to the workshop
  c            add the whole chain down to raw materials
  s            default settings
  ?, h, F1     this help
  q, Ctrl+C    quit, everything is already saved

Workshops
  Enter        open, r rename, d delete

Goals
  Enter        change the amount, a add, d delete
  15/s  900/m  pieces per second or per minute
  1b           full belts
  10x          output of ten machines
  40MW         power, for electricity and heat

Recipes
  Enter        menu with all actions
  m            machine and its quality
  o            modules
  b            beacons
  r            another recipe for the same item
  0            reset everything to the settings
  d            remove the recipe, its product becomes an import
  Cyan marks what is set in the workshop itself.
  Everything else comes from the settings.
  A plus after the output means the recipe also makes other products.

Imports
  Enter, a     make this item inside the workshop

Modules: p3 in all slots, 2p3,2s3 mixed, p3@rare with quality.
  s speed, p productivity, e efficiency, q quality.
Beacons: 8s3 is 8 beacons with speed module 3 for each machine.
  Beacon quality and mixed modules: 8@epic:s3+e3.";

fn render_help(frame: &mut Frame, area: Rect, scroll: u16) -> u16 {
    let lines = HELP.lines().count() as u16;
    let inner = popup(frame, area, "Help", 76, lines + 2);
    let scroll = scroll.min(lines.saturating_sub(inner.height));
    frame.render_widget(Paragraph::new(HELP).scroll((scroll, 0)), inner);
    scroll
}
