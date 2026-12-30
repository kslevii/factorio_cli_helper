import {
  api, attempt, byId, data, db, decimal, flatten, h, image, isPower, itemIcon, itemRate, lang, languages, load, locale, machineIcon, num, numbered,
  parseNumber, percent, percentInput, perSecond, qualityIcon, recipeIcon, setState, setTotal, share, slot, smog, state, svg, title, toast, total, tr,
  watts,
} from "./core.js";
import type { Child, Lang, Props } from "./core.js";
import { flowView } from "./graph.js";
import type {
  BeaconSet, Drawing, Entry, Flow, FlowRow, Goal, Line, LinePlan, MachineRow, ModuleStack, Place, Plan, SaveFile, ScanResult, State,
  Surface, Workshop,
} from "./types.js";

type PageKind = "shop" | "total" | "save" | "settings";
type Mode = "table" | "scheme" | "sankey";
type Module = Omit<ModuleStack, "count">;

let page: { kind: PageKind; name: string | null } = { kind: "shop", name: null };
const savedMode = localStorage.getItem("mode");
let mode: Mode = savedMode === "scheme" || savedMode === "sankey" ? savedMode : "table";
let iconsOnly = localStorage.getItem("icons-only") === "true";
let totalBusy = false;
let switchingGame = false;
const scan: { saves: SaveFile[] | null; loading: boolean; busy: boolean; name: string; result: ScanResult | null } = {
  saves: null, loading: false, busy: false, name: "", result: null,
};

function units(item: string): Record<string, string> {
  if (isPower(item)) return { MW: tr("MW"), x: tr("machines") };
  const all = { s: tr("per second"), m: tr("per minute"), x: tr("machines") };
  return db().items[item]?.fluid ? all : { s: all.s, m: all.m, b: tr("belts"), x: all.x };
}
function splitAmount(text: string): { n: number; unit: string } {
  const [, n, unit] = text.match(/^([\d.]+)(.*)$/) ?? ["", "", ""];
  return { n: Number(n), unit: unit === "/m" ? "m" : ["b", "x", "MW"].includes(unit) ? unit : "s" };
}
function joinAmount(n: number, unit: string): string {
  return n + (unit === "s" ? "/s" : unit === "m" ? "/m" : unit);
}

function defaultAmount(item: string): string {
  const { power, fluid } = db().items[item];
  return state.default_amount[power ? "power" : fluid ? "fluid" : "item"];
}
const usualRecipe = (item: string): string => state.own_recipes[item] ?? data.recipes_for[item][0];

const current = (name = page.name): Entry | undefined => state.workshops.find((e) => e.workshop.name === name);
function entry(name = page.name): Entry {
  const found = current(name);
  if (!found) throw new Error(tr("No workshops yet"));
  return found;
}

function go(kind: PageKind, name?: string | null): void {
  page = { kind, name: name || null };
  const hash = kind === "shop" ? "#" + encodeURIComponent(name || "") : "#/" + kind;
  if (location.hash !== hash) history.replaceState(null, "", hash);
  render();
}

function sortShops(): void {
  const order = (e: Entry): number => e.workshop.order ?? Number.MAX_SAFE_INTEGER;
  state.workshops.sort((a, b) => order(a) - order(b) || a.workshop.name.localeCompare(b.workshop.name, lang));
}

let saving: Promise<unknown> = Promise.resolve();
// One click can save twice: the field it leaves and the button itself. The second change must start from the first one.
function save<T>(action: () => Promise<T>): Promise<T | undefined> {
  const result = saving.then(() => attempt(action));
  saving = result;
  return result;
}

function edit(change: (workshop: Workshop) => void, name = page.name): Promise<Entry | undefined> {
  const target = entry(name);
  return save(async () => {
    const old = entry(target.workshop.name);
    const old_name = old.workshop.name;
    const workshop = structuredClone(old.workshop);
    change(workshop);
    const saved = await api<Entry>("/api/workshop", { old_name, workshop });
    // The same object, because buttons drawn before a rename find the workshop through it.
    Object.assign(old, saved);
    sortShops();
    if (page.kind === "shop" && page.name === old_name) go("shop", saved.workshop.name);
    else render();
    return saved;
  });
}

function setConfig(key: string, value: string | number): Promise<true | undefined> {
  return save(async () => {
    setState(await api<State>("/api/config", { key, value: String(value) }));
    render();
    return true as const;
  });
}

const dialog = byId("dialog") as HTMLDialogElement;
function setSpaceAge(on: boolean): void {
  switchingGame = true;
  render();
  save(async () => {
    await api<State>("/api/config", { key: "space_age", value: on ? "on" : "off" });
    await load(lang);
  }).then(() => { switchingGame = false; render(); });
}

function openDialog(heading: string, body: Child, footer?: Child): void {
  dialog.replaceChildren(
    h("header", {}, h("h2", { id: "dialog-title" }, heading),
      h("button", { class: "btn", type: "button", onclick: () => dialog.close() }, tr("Close"))),
    h("div", { class: "body", tabindex: "-1" }, body),
    footer ? h("footer", {}, footer) : "",
  );
  dialog.setAttribute("aria-labelledby", "dialog-title");
  if (!dialog.open) dialog.showModal();
  (dialog.querySelector<HTMLElement>("[autofocus]") ?? dialog.querySelector<HTMLElement>(".body"))?.focus();
}
const closeDialog = (): void => dialog.close();
dialog.addEventListener("click", (e) => {
  if (e.target === dialog) closeDialog();
});

const plain = (text: string): string => text.toLowerCase().replaceAll("ё", "е").replace(/пластин\S*/g, "плит");

interface Choice extends Place {
  name: string;
  found: string;
  icon: () => Child;
  row: () => Child;
}

let openGroup = "";
function picker(label: string, hint: string, autofocus: boolean, choices: Choice[], choose: (name: string) => unknown, used: string[] = []): HTMLElement {
  choices.sort((a, b) => a.order - b.order);
  const groups = Object.keys(db().groups).filter((g) => choices.some((c) => c.group === g)).sort((a, b) => db().groups[a].order - db().groups[b].order);
  const input = h("input", { class: "search", type: "search", autofocus, placeholder: hint, "aria-label": label });
  const button = (c: Choice, kind: string, props: Props, ...children: Child[]) =>
    h("button", { class: kind + (used.includes(c.name) ? " on" : ""), type: "button", onclick: () => choose(c.name), ...props }, children);
  const tabs = groups.map((g) => h("button", { type: "button", onclick: () => { openGroup = g; input.value = ""; update(); } }, db().groups[g].title));
  const pages = groups.map((g) => h("div", { class: "menu" }, choices.filter((c) => c.group === g).map((c, i, all) =>
    button(c, "slot", { title: c.title, "aria-label": c.title, style: c.subgroup !== all[i - 1]?.subgroup && "grid-column-start: 1" }, c.icon()))));
  const list = h("div", { class: "found" });
  let found: Choice[] = [];
  const update = () => {
    const words = plain(input.value).split(/\s+/).filter(Boolean);
    found = !words.length ? [] : choices.filter((c) => words.every((w) => c.found.includes(w))).sort((a, b) => a.title.length - b.title.length);
    const open = words.length ? null : groups.includes(openGroup) ? openGroup : groups[0];
    groups.forEach((g, i) => { tabs[i].setAttribute("aria-pressed", String(g === open)); pages[i].classList.toggle("open", g === open); });
    list.classList.toggle("open", words.length > 0);
    list.replaceChildren(...(found.length ? found.slice(0, 40).map((c) => button(c, "pick", {}, c.row())) : [h("p", { class: "sub" }, tr("Nothing found"))]));
    list.scrollTop = 0;
  };
  input.addEventListener("input", update);
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && found[0]) choose(found[0].name);
  });
  update();
  return h("div", { class: "picker" }, input, h("div", { class: "tabs", role: "group" }, tabs), h("div", { class: "pages" }, pages, list));
}

function itemPicker(choose: (item: string) => unknown, autofocus = false): Child {
  const items = Object.entries(db().items).filter(([name]) => data.recipes_for[name]?.length);
  return picker(tr("Item search"), tr("Item name"), autofocus, items.map(([name, item]) => ({
    ...item, name, found: `${plain(item.title)} ${name}`, icon: () => itemIcon(name), row: () => [slot(itemIcon(name)), item.title],
  })), choose);
}
const pickItem = (heading: string, choose: (item: string) => unknown): void => openDialog(heading, itemPicker(choose, true));

function shopIcon(workshop: Workshop): Child {
  const item = workshop.icon ?? workshop.goals[0]?.item;
  return item ? itemIcon(item) : null;
}

function changeShop(name: string): void {
  const { workshop } = entry(name);
  let icon: string | undefined;
  const preview = h("div", {});
  const show = (item?: string) => {
    icon = item;
    preview.replaceChildren(slot(shopIcon({ ...workshop, icon })));
  };
  const apply = () => {
    closeDialog();
    edit((w) => {
      w.name = input.value.trim() || w.name;
      w.icon = icon;
    }, name);
  };
  const input = h("input", { value: name, autofocus: true, maxlength: 80, "aria-label": tr("Workshop name") });
  input.addEventListener("keydown", (e) => { if (e.key === "Enter") apply(); });
  show(workshop.icon);
  openDialog(tr("Workshop"), [
    h("div", { class: "naming" }, preview, input),
    h("p", { class: "sub" }, tr("Icon")),
    itemPicker(show),
  ], [
    h("button", { class: "quiet", type: "button", onclick: () => show() }, tr("Icon of the goal")),
    h("button", { class: "btn main", type: "button", onclick: apply }, tr("Done")),
  ]);
}

function reorderShops(names: string[]): void {
  const before = state.workshops;
  state.workshops = names.flatMap((name) => current(name) ?? []);
  render();
  save(async () => {
    setState(await api<State>("/api/order", names));
    return true;
  }).then((saved) => {
    if (!saved) state.workshops = before;
    render();
  });
}

function dragShops(list: HTMLElement): void {
  let moved = false;
  const shown = new Map([...list.children].map((row, i) => [row, state.workshops[i]]));
  // The icon is a picture, the browser would start dragging it on its own.
  list.addEventListener("dragstart", (e) => e.preventDefault());
  list.addEventListener("click", (e) => { if (moved) e.stopPropagation(); }, true);
  list.addEventListener("pointerdown", (down) => {
    const row = (down.target as Element).closest("li");
    if (!row || down.button) return;
    moved = false;
    const before = [...list.children];
    const grab = down.clientY - row.getBoundingClientRect().top;
    const stop = new AbortController();
    const finish = (keep: boolean) => {
      stop.abort();
      if (!moved) return;
      const after = [...list.children];
      if (keep && after.some((other, i) => other !== before[i])) reorderShops(after.flatMap((other) => shown.get(other)?.workshop.name ?? []));
      else render();
    };
    const move = (e: PointerEvent) => {
      // The release of the button can be missed outside the window.
      if (!e.buttons) return finish(false);
      if (!moved && Math.abs(e.clientY - down.clientY) < 5) return;
      moved = true;
      row.classList.add("dragged");
      const next = [...list.children].find((other) => {
        const { top, height } = other.getBoundingClientRect();
        return other !== row && e.clientY < top + height / 2;
      }) ?? null;
      if (row.nextElementSibling !== next) list.insertBefore(row, next);
      row.style.transform = "";
      row.style.transform = `translateY(${e.clientY - grab - row.getBoundingClientRect().top}px)`;
    };
    window.addEventListener("pointermove", move, { signal: stop.signal });
    window.addEventListener("pointerup", () => finish(true), { signal: stop.signal });
    window.addEventListener("pointercancel", () => finish(false), { signal: stop.signal });
  });
}

function newShop(): void {
  pickItem(tr("What to produce"), (item) => attempt(async () => {
    const saved = await api<Entry>("/api/workshop", {
      workshop: { name: title(item), goals: [{ item, amount: defaultAmount(item) }], lines: [{ recipe: usualRecipe(item) }] },
    });
    state.workshops.push(saved);
    sortShops();
    closeDialog();
    go("shop", saved.workshop.name);
  }));
}

function addGoal(): void {
  pickItem(tr("Add a goal"), async (item) => {
    closeDialog();
    await edit((w) => {
      if (w.goals.some((g) => g.item === item)) throw new Error(tr("This goal already exists"));
      w.goals.push({ item, amount: defaultAmount(item) });
      const made = w.lines.some((l) => db().recipes[l.recipe]?.outputs.some((o) => o.item === item));
      if (!made) w.lines.push({ recipe: usualRecipe(item) });
    });
  });
}

const hasQuality = (): boolean => Object.keys(db().qualities).length > 1;
function qualityRow(current: string, choose: (quality: string) => unknown): Child {
  if (!hasQuality()) return null;
  const all = Object.entries(db().qualities).sort((a, b) => a[1].level - b[1].level);
  return h("div", { class: "row small", role: "group", "aria-label": tr("Quality") }, all.map(([name, q]) =>
    h("button", { class: "slot" + (name === current ? " on" : ""), type: "button", title: q.title, "aria-label": q.title,
      "aria-pressed": String(name === current), onclick: () => choose(name) }, image(`quality/${name}`, name))));
}

function recipeRow(name: string, icon = recipeIcon(name)): Child {
  const r = db().recipes[name];
  return [slot(icon), r.title,
    h("span", { class: "row small" }, r.inputs.map((i) => slot(itemIcon(i.item), { count: i.amount, label: title(i.item) }))),
    h("span", { class: "sub nowrap" }, tr("{n} s", { n: num(r.time) }))];
}

function pickRecipe(index: number): void {
  const { workshop } = entry();
  const line = workshop.lines[index];
  const item = db().recipes[line.recipe]?.outputs[0]?.item;
  openDialog(tr("Recipe"), h("div", {}, (data.recipes_for[item] || []).map((name) =>
    h("button", { class: "pick", type: "button", "aria-pressed": String(name === line.recipe),
      onclick: () => { closeDialog(); edit((w) => { w.lines[index] = { recipe: name }; }); } }, recipeRow(name)))));
}

function addRecipe(): void {
  const used = entry().workshop.lines.map((l) => l.recipe);
  const choices = Object.entries(db().recipes).filter(([name]) => data.machines_for[name].length).map(([name, recipe]) => {
    // Many buildings give electricity and heat, so here they are told apart by their own pictures.
    const icon = () => (recipe.kind === "Power" ? numbered(machineIcon(data.machines_for[name][0]), name) : recipeIcon(name));
    const products = recipe.outputs.map((o) => title(o.item));
    return { ...recipe, name, found: `${plain([recipe.title, ...products].join(" "))} ${name}`, icon, row: () => recipeRow(name, icon()) };
  });
  openDialog(tr("Add a recipe"), picker(tr("Recipe search"), tr("Recipe or product"), true, choices, (name) => {
    if (used.includes(name)) return toast(tr("The workshop already has this recipe"));
    closeDialog();
    edit((w) => { w.lines.push({ recipe: name }); });
  }, used));
}

function pickMachine(index: number): void {
  const line = entry().workshop.lines[index];
  const setup = entry().plan.lines[index].setup;
  const apply = (change: (line: Line) => void) => edit((w) => change(w.lines[index])).then(() => current() && pickMachine(index));
  openDialog(tr("Machine"), [
    h("div", {}, data.machines_for[line.recipe].map((name) => {
      const m = db().machines[name];
      return h("button", { class: "pick", type: "button", "aria-pressed": String(name === setup.machine),
        onclick: () => apply((l) => { l.machine = name; }) },
        slot(machineIcon(name)), m.title,
        h("span", { class: "sub" }, tr("speed {speed}, module slots {slots}", { speed: num(m.speed), slots: m.uses_modules ? m.module_slots : 0 })));
    })),
    hasQuality() && h("div", {}, h("p", { class: "sub" }, tr("Machine quality")), qualityRow(setup.quality, (q) => apply((l) => { l.quality = q; }))),
  ], [
    (line.machine || line.quality) && h("button", { class: "quiet", type: "button",
      onclick: () => apply((l) => { delete l.machine; delete l.quality; }) }, tr("Reset to the settings")),
    h("button", { class: "btn main", type: "button", onclick: closeDialog }, tr("Done")),
  ]);
}

const spread = (stacks: ModuleStack[], size: number): (Module | null)[] => {
  const all = stacks.flatMap(({ name, quality, count }) => Array.from({ length: count }, () => ({ name, quality })));
  return Array.from({ length: size }, (_, i) => all[i] ?? null);
};
function gather(slots: (Module | null)[]): ModuleStack[] {
  const out: ModuleStack[] = [];
  for (const s of slots) {
    if (!s) continue;
    const same = out.find((m) => m.name === s.name && m.quality === s.quality);
    if (same) same.count += 1;
    else out.push({ ...s, count: 1 });
  }
  return out;
}

function slotEditor(size: number, allowed: string[], stacks: ModuleStack[], changed: (stacks: ModuleStack[]) => void): HTMLElement {
  const slots = spread(stacks, size);
  let active: number | null = null;
  let quality = stacks[0]?.quality || "normal";
  const root = h("div", { class: "stack" });
  const put = (value: Module | null) => {
    if (active === null) slots.fill(value);
    else slots[active] = value;
    changed(gather(slots));
    draw();
  };
  const draw = () => root.replaceChildren(...flatten([
    h("div", { class: "row" }, Array.from({ length: size }, (_, i) => {
      const m = slots[i];
      const label = m ? title(m.name) : tr("Empty slot");
      return h("button", { class: "slot" + (active === i ? " on" : m ? "" : " void"), type: "button", title: label,
        "aria-label": tr("Slot {n}: {label}", { n: i + 1, label }), "aria-pressed": String(active === i),
        onclick: () => { active = active === i ? null : i; draw(); } },
        m ? itemIcon(m.name) : null, m ? qualityIcon(m.quality) : null);
    })),
    h("p", { class: "sub" }, active === null ? tr("The module goes into all slots. To change a single one, click its slot.") : tr("Changing slot {n}.", { n: active + 1 })),
    h("div", { class: "grid" }, allowed.map((name) =>
      h("button", { class: "slot", type: "button", title: title(name), "aria-label": title(name), onclick: () => put({ name, quality }) }, itemIcon(name))),
      h("button", { class: "btn", type: "button", onclick: () => put(null) }, tr("Remove"))),
    qualityRow(quality, (q) => {
      quality = q;
      slots.forEach((m, i) => { if (m && (active === null || active === i)) slots[i] = { ...m, quality: q }; });
      changed(gather(slots));
      draw();
    }),
  ]));
  draw();
  return root;
}

function fuelsLike(item: string): string[] {
  const kinds = db().items[item].fuel_categories;
  return Object.entries(db().items).filter(([, i]) => i.fuel_value > 0 && i.fuel_categories.some((c) => kinds.includes(c)))
    .sort((a, b) => a[1].fuel_value - b[1].fuel_value).map(([name]) => name);
}

function pickFuel(flow: Flow): void {
  const { workshop } = entry();
  const heat = flow.rate * db().items[flow.item].fuel_value;
  const choose = (change: (workshop: Workshop) => void) => { closeDialog(); edit(change); };
  openDialog(tr("Workshop fuel"), h("div", {}, fuelsLike(flow.item).map((name) => {
    const value = db().items[name].fuel_value;
    return h("button", { class: "pick", type: "button", "aria-pressed": String(name === flow.item), onclick: () => choose((w) => { w.fuel = name; }) },
      slot(itemIcon(name)), title(name), h("span", { class: "sub" }, tr("{energy} MJ, needs {rate}", { energy: num(value / 1e6), rate: perSecond(heat / value) })));
  })), workshop.fuel && h("button", { class: "quiet", type: "button", onclick: () => choose((w) => { delete w.fuel; }) }, tr("Reset to the settings")));
}

const insertersBySpeed = (): string[] => Object.entries(db().inserters)
  .sort((a, b) => b[1].swing - a[1].swing || a[1].hand - b[1].hand).map(([name]) => name);

function pickInserter(): void {
  const { workshop, plan } = entry();
  const choose = (change: (workshop: Workshop) => void) => { closeDialog(); edit(change); };
  openDialog(tr("Workshop inserter"), h("div", {}, insertersBySpeed().map((name) => {
    const { from_belt, to_belt } = state.inserters[name];
    return h("button", { class: "pick", type: "button", "aria-pressed": String(name === plan.inserter), onclick: () => choose((w) => { w.inserter = name; }) },
      slot(itemIcon(name)), title(name), h("span", { class: "sub" }, tr("takes {take}, puts {put}", { take: perSecond(from_belt), put: perSecond(to_belt) })));
  })), workshop.inserter && h("button", { class: "quiet", type: "button", onclick: () => choose((w) => { delete w.inserter; }) }, tr("Reset to the settings")));
}

function pickModules(index: number): void {
  const line = entry().workshop.lines[index];
  const plan = entry().plan.lines[index];
  const size = db().machines[plan.setup.machine].module_slots;
  let modules = plan.setup.modules;
  openDialog(tr("Modules: {machine}", { machine: title(plan.setup.machine) }), slotEditor(size, plan.allowed_modules, modules, (m) => { modules = m; }), [
    line.modules && h("button", { class: "quiet", type: "button", onclick: () => { closeDialog(); edit((w) => { delete w.lines[index].modules; }); } }, tr("Reset to the settings")),
    h("button", { class: "btn main", type: "button", onclick: () => { closeDialog(); edit((w) => { w.lines[index].modules = modules; }); } }, tr("Apply")),
  ]);
}

function pickBeacons(index: number): void {
  const line = entry().workshop.lines[index];
  const size = db().beacons[data.beacon].module_slots;
  const fast = data.beacon_modules.filter((m) => db().modules[m].category === "speed").sort((a, b) => db().modules[b].tier - db().modules[a].tier)[0];
  const blank = (): BeaconSet => ({ beacon: data.beacon, quality: "normal", count: 8, modules: fast ? [{ name: fast, quality: "normal", count: size }] : [] });
  const sets = structuredClone(entry().plan.lines[index].setup.beacons);
  if (!sets.length) sets.push(blank());
  const list = h("div", { class: "stack" });
  const draw = () => list.replaceChildren(...sets.map((set, i) => h("div", { class: "set" },
    h("label", { class: "field" }, h("span", { class: "sub" }, tr("Beacon count")),
      h("input", { type: "number", min: 1, max: 100, value: set.count, onchange: ({ target }: { target: HTMLInputElement }) => {
        set.count = Math.max(1, Math.floor(Number(target.value)) || 1);
        target.value = String(set.count);
      } })),
    slotEditor(size, data.beacon_modules, set.modules, (m) => { set.modules = m; }),
    h("button", { class: "quiet", type: "button", onclick: () => { sets.splice(i, 1); draw(); } }, tr("Remove")),
    hasQuality() && h("div", {}, h("span", { class: "sub" }, tr("Beacon"))), qualityRow(set.quality, (q) => { set.quality = q; draw(); }))));
  draw();
  openDialog(tr("Beacons at each machine"), [
    list,
    h("button", { class: "btn", type: "button", onclick: () => { sets.push(blank()); draw(); } }, tr("Another set of beacons")),
  ], [
    line.beacons && h("button", { class: "quiet", type: "button", onclick: () => { closeDialog(); edit((w) => { delete w.lines[index].beacons; }); } }, tr("Reset to the settings")),
    h("button", { class: "btn", type: "button", onclick: () => { closeDialog(); edit((w) => { w.lines[index].beacons = []; }); } }, tr("No beacons")),
    h("button", { class: "btn main", type: "button", onclick: () => {
      if (sets.some((s) => !s.modules.length)) return toast(tr("Choose modules for the beacons"));
      closeDialog();
      edit((w) => { w.lines[index].beacons = sets; });
    } }, tr("Apply")),
  ]);
}

function goalView(goal: Goal, index: number, single: boolean): HTMLElement {
  const { n, unit } = splitAmount(goal.amount);
  const input = h("input", { type: "text", inputmode: "decimal", value: decimal(n), "aria-label": tr("Amount: {item}", { item: title(goal.item) }) });
  const select = h("select", { "aria-label": tr("Unit") }, Object.entries(units(goal.item))
    .map(([key, label]) => h("option", { value: key, selected: key === unit }, label)));
  const apply = () => edit((w) => {
    const value = parseNumber(input.value.trim());
    if (!(value > 0 && value < Infinity)) throw new Error(tr("The amount must be a number greater than zero"));
    w.goals[index].amount = joinAmount(value, select.value);
  })
    .then((ok) => { if (!ok) input.value = decimal(n); });
  input.addEventListener("change", apply);
  select.addEventListener("change", apply);
  return h("div", { class: "goal" }, slot(itemIcon(goal.item), { label: title(goal.item) }), title(goal.item), input, select,
    !single && h("button", { class: "quiet", type: "button", onclick: () => edit((w) => { w.goals.splice(index, 1); }) }, tr("Remove")));
}

const belts = (f: Flow): string => (db().items[f.item]?.fluid || isPower(f.item) ? "" : num(f.rate / state.belt_rate));

function flowCell(flow: Flow): HTMLElement {
  const { belt } = state.config;
  const count = belts(flow);
  return h("div", { class: "pair small" }, itemIcon(flow.item), h("span", { class: "rate", title: title(flow.item) }, itemRate(flow.item, flow.rate)),
    count && h("span", { class: "belts", title: tr("Full belts, {belt}: {n}", { belt: title(belt), n: count }) }, itemIcon(belt), count));
}

function insertersCell({ inserters }: LinePlan): Child {
  const { inserter } = entry().plan;
  if (!inserter || !inserters?.total) return h("span", { class: "sub" }, tr("none"));
  const { input, output, total } = inserters;
  const each = !output ? tr("{input} in per machine", { input })
    : !input ? tr("{output} out per machine", { output })
    : tr("{input} in, {output} out per machine", { input, output });
  return h("button", { class: "pair", type: "button", title: tr("Change the inserter of the workshop"), onclick: pickInserter },
    slot(itemIcon(inserter), { label: title(inserter) }),
    h("span", {}, h("span", { class: "count" }, total), h("div", { class: "sub each" }, each)));
}

function lineView(line: Line, plan: LinePlan, index: number): HTMLElement {
  const recipe = db().recipes[line.recipe];
  const machine = db().machines[plan.setup.machine];
  const variants = data.recipes_for[recipe?.outputs[0]?.item] || [];
  const effect = plan.effect;
  const effects = ([[tr("speed"), effect.speed], [tr("productivity"), effect.productivity], [tr("energy"), effect.consumption]] as const)
    .filter(([, v]) => Math.abs(v) > 1e-9).map(([k, v]) => `${k} ${percent(v)}`).join(", ");
  const name = recipe ? recipe.title : line.recipe;
  return h("tr", { class: plan.build === 0 ? "off" : null },
    h("td", {}, h("div", { class: "pair" }, slot(recipeIcon(line.recipe)),
      variants.length > 1
        ? h("button", { class: "quiet", type: "button", title: tr("Change the recipe"), onclick: () => pickRecipe(index) }, name)
        : h("span", {}, name))),
    h("td", {}, machine
      ? h("button", { class: "pair", type: "button", title: tr("Change the machine"), onclick: () => pickMachine(index) },
          slot(machineIcon(plan.setup.machine), { quality: plan.setup.quality }),
          h("span", {}, h("span", { class: "count" }, plan.build), h("div", { class: "sub" }, tr("exactly {n}", { n: num(plan.machines) }))))
      : h("span", { class: "warn" }, tr("no suitable machine"))),
    h("td", {}, insertersCell(plan)),
    h("td", {}, machine && machine.uses_modules && machine.module_slots
      ? h("button", { class: "row small", type: "button", title: effects || tr("Choose modules"), "aria-label": tr("Modules"), onclick: () => pickModules(index) },
          plan.setup.modules.length
            ? plan.setup.modules.map((m) => slot(itemIcon(m.name), { count: m.count, quality: m.quality, label: title(m.name) }))
            : h("span", { class: "slot void" }))
      : h("span", { class: "sub" }, tr("none"))),
    h("td", {}, machine && machine.uses_beacons
      ? h("button", { class: "row small", type: "button", title: tr("Choose beacons"), "aria-label": tr("Beacons"), onclick: () => pickBeacons(index) },
          plan.setup.beacons.length
            ? plan.setup.beacons.map((b) => [slot(machineIcon(b.beacon), { count: b.count, quality: b.quality, label: title(b.beacon) }),
                b.modules.map((m) => slot(itemIcon(m.name), { count: m.count, quality: m.quality, label: title(m.name) }))])
            : h("span", { class: "slot void" }))
      : h("span", { class: "sub" }, tr("none"))),
    h("td", { class: "flows" }, [...plan.inputs, ...(plan.fuel ? [plan.fuel] : [])].map(flowCell)),
    h("td", { class: "flows" }, plan.outputs.map(flowCell)),
    h("td", { class: "num" }, h("button", { class: "quiet", type: "button", "aria-label": tr("Remove recipe {name}", { name }), onclick: () => edit((w) => { w.lines.splice(index, 1); }) }, tr("Remove"))));
}

function flowTable(heading: string, flows: Flow[], action?: (flow: Flow) => Child): HTMLElement {
  return h("section", { class: "panel" }, h("h2", {}, heading), h("div", { class: "scroll" }, h("table", {},
    h("thead", {}, h("tr", {}, h("th", {}, tr("Item")), h("th", { class: "num" }, tr("Per second")), h("th", { class: "num" }, tr("Belts")), action && h("th", {}))),
    h("tbody", {}, flows.map((f) => h("tr", {},
      h("td", {}, h("div", { class: "pair small" }, slot(itemIcon(f.item)), title(f.item))),
      h("td", { class: "num" }, isPower(f.item) ? itemRate(f.item, f.rate) : num(f.rate)), h("td", { class: "num" }, belts(f)),
      action && h("td", { class: "num" }, action(f))))))));
}

function shopView(): Child[] {
  const open = entry();
  const { workshop, plan } = open;
  const expand = (item?: string) => attempt(async () => {
    const next = await api<Entry>("/api/expand", { workshop, item });
    await edit((w) => { w.lines = next.workshop.lines; });
  });
  const makeHere = (f: Flow) => data.recipes_for[f.item]?.length
    ? h("button", { class: "quiet", type: "button", onclick: () => expand(f.item) }, tr("Make here")) : null;
  const rename = h("input", { class: "name", value: workshop.name, "aria-label": tr("Workshop name"), maxlength: 80 });
  rename.addEventListener("change", () => {
    if (!rename.value.trim()) rename.value = workshop.name;
    else edit((w) => { w.name = rename.value; });
  });
  rename.addEventListener("keydown", (e) => { if (e.key === "Enter") rename.blur(); });
  const table = () => [
    h("section", { class: "panel" }, h("div", { class: "scroll" }, h("table", { class: "lines" },
      h("thead", {}, h("tr", {}, [tr("Recipe"), tr("Machines"), tr("Inserters"), tr("Modules"), tr("Beacons"), tr("Used up"), tr("Output"), ""].map((t) => h("th", {}, t)))),
      h("tbody", {}, workshop.lines.map((l, i) => lineView(l, plan.lines[i], i)))))),
    h("div", { class: "below" },
      plan.imports.length ? flowTable(tr("Imports"), plan.imports, makeHere) : null,
      plan.surplus.length ? flowTable(tr("Surplus"), plan.surplus) : null,
      energyPanel(plan)),
  ];
  return [
    h("div", { class: "head" }, rename,
      h("button", { class: "btn", type: "button", onclick: addGoal }, tr("Add a goal")),
      h("button", { class: "btn", type: "button", onclick: addRecipe }, tr("Add a recipe")),
      plan.imports.some((f) => data.recipes_for[f.item]?.length) && h("button", { class: "btn", type: "button", onclick: () => expand() }, tr("Whole chain to raw materials")),
      h("button", { class: "btn danger", type: "button", onclick: () => removeShop(open) }, tr("Delete workshop"))),
    h("div", { class: "goals" }, workshop.goals.map((g, i) => goalView(g, i, workshop.goals.length === 1))),
    plan.warnings.length ? h("div", { class: "notes" }, plan.warnings.map((w) => h("p", { class: "warn" }, w))) : null,
    tabs(),
    mode === "table" ? table() : h("div", { class: "stack" }, diagram(plan), energyPanel(plan)),
  ];
}

function tabs(): HTMLElement {
  const modes: [Mode, string][] = [["table", tr("Table")], ["scheme", tr("Diagram")], ["sankey", tr("Sankey")]];
  const show = (name: Mode) => { mode = name; localStorage.setItem("mode", name); render(); };
  const hush = () => { iconsOnly = !iconsOnly; localStorage.setItem("icons-only", String(iconsOnly)); render(); };
  return h("div", { class: "row views" },
    h("div", { class: "tabs plain", role: "group", "aria-label": tr("View") }, modes.map(([name, text]) =>
      h("button", { type: "button", "aria-pressed": String(name === mode), onclick: () => show(name) }, text))),
    mode === "sankey" && h("div", { class: "tabs plain" },
      h("button", { type: "button", "aria-pressed": String(iconsOnly), onclick: hush }, tr("Icons only"))));
}

const diagram = (plan: Drawing): Child => flowView(plan, mode === "sankey", mode === "sankey" && iconsOnly);

const powerText = (power: number, beacons: boolean): string => (beacons ? tr("{power}, beacons not included", { power: watts(power) }) : watts(power));
const hasBeacons = (plan: Plan): boolean => plan.lines.some((l) => l.setup.beacons.length > 0);
const fuelList = (fuel: Flow[]) => fuel.map((f) => h("div", { class: "pair small" }, itemIcon(f.item), `${title(f.item)}, ${perSecond(f.rate)}`));

function energyPanel(plan: Plan): HTMLElement {
  const hauled = new Set(plan.graph.nodes.flatMap((n) => (n.kind === "import" ? [n.item] : [])));
  const fuel = (f: Flow) => {
    const values = { fuel: title(f.item), rate: perSecond(f.rate) };
    const text = hauled.has(f.item) ? tr("{fuel}, {rate}", values) : tr("{fuel}, {rate}, made right here", values);
    return fuelsLike(f.item).length > 1
      ? h("button", { class: "pair small", type: "button", title: tr("Change the fuel"), onclick: () => pickFuel(f) }, itemIcon(f.item), h("span", { class: "quiet" }, text))
      : h("div", { class: "pair small" }, itemIcon(f.item), text);
  };
  return h("section", { class: "panel" }, h("h2", {}, tr("Energy and pollution")), h("dl", { class: "facts" },
    h("dt", {}, tr("Electricity")), h("dd", {}, plan.electricity ? powerText(plan.electricity, hasBeacons(plan)) : tr("not needed")),
    plan.electricity_made > 0 && [h("dt", {}, tr("Electricity made")), h("dd", {}, watts(plan.electricity_made))],
    h("dt", {}, tr("Pollution")), h("dd", {}, plan.pollution ? smog(plan.pollution) : tr("none")),
    plan.fuel.length ? [h("dt", {}, tr("Fuel")), h("dd", {}, plan.fuel.map(fuel))] : null));
}

function loadTotal(): void {
  if (total || totalBusy) return;
  totalBusy = true;
  attempt(async () => setTotal(await api<Drawing>("/api/total")))
    .then(() => { totalBusy = false; if (total && page.kind === "total") render(); });
}

function totalView(): Child[] {
  const shops = state.workshops;
  const sum = <T>(list: T[], get: (item: T) => number): number => list.reduce((s, x) => s + get(x), 0);
  const built = (plan: Plan): number => sum(plan.lines, (l) => l.build);
  const electricity = sum(shops, (s) => s.plan.electricity);
  const made = sum(shops, (s) => s.plan.electricity_made);
  const pollution = sum(shops, (s) => s.plan.pollution);
  const merged = (lists: Flow[][]): Flow[] => {
    const all = new Map<string, number>();
    lists.flat().forEach((f) => all.set(f.item, (all.get(f.item) || 0) + f.rate));
    return [...all].map(([item, rate]) => ({ item, rate })).sort((a, b) => b.rate - a.rate);
  };
  const fuel = merged(shops.map((s) => s.plan.fuel));
  const beacons = shops.some((s) => hasBeacons(s.plan));
  const bar = (value: number, all: number, text: string) => h("td", { class: "num" }, value ? text : h("span", { class: "sub" }, tr("none")),
    value !== 0 && h("div", { class: "bar", style: `--part:${all > 0 && value > 0 ? value / all : 0}` }));

  const machines = new Map<string, { build: number; electricity: number; pollution: number; fuel: Flow[] }>();
  for (const line of shops.flatMap((s) => s.plan.lines)) {
    if (!line.build) continue;
    const m = machines.get(line.setup.machine) || { build: 0, electricity: 0, pollution: 0, fuel: [] };
    m.build += line.build;
    m.electricity += line.electricity;
    m.pollution += line.pollution;
    if (line.fuel) m.fuel.push(line.fuel);
    machines.set(line.setup.machine, m);
  }
  const byMachine = [...machines].sort((a, b) => b[1].electricity - a[1].electricity || b[1].pollution - a[1].pollution);
  const head = (first: string) => h("thead", {}, h("tr", {}, h("th", {}, first), [tr("Machine count"), tr("Electricity"), tr("Pollution")].map((t) => h("th", { class: "num" }, t)), h("th", {}, tr("Fuel"))));

  const heat = (f: Flow): number => f.rate * db().items[f.item].fuel_value;
  const allHeat = sum(fuel, heat);
  const burnt = fuel.map((f) => ({
    ...f,
    build: sum(shops.flatMap((s) => s.plan.lines), (l) => (l.fuel?.item === f.item ? l.build : 0)),
    shops: shops.map((s) => ({ shop: s.workshop, rate: s.plan.fuel.find((x) => x.item === f.item)?.rate || 0 })).filter((s) => s.rate).sort((a, b) => b.rate - a.rate),
  }));
  const fuelTable = () => h("section", { class: "panel" }, h("h2", {}, tr("By fuel")), h("div", { class: "scroll" }, h("table", {},
    h("thead", {}, h("tr", {}, h("th", {}, tr("Fuel")), [tr("Machine count"), tr("Per second"), tr("Belts"), tr("Power")].map((t) => h("th", { class: "num" }, t)), h("th", {}, tr("Workshops")))),
    h("tbody", {}, burnt.map((f) => h("tr", {},
      h("td", {}, h("div", { class: "pair small" }, slot(itemIcon(f.item)), title(f.item))),
      h("td", { class: "num" }, num(f.build)), h("td", { class: "num" }, num(f.rate)), h("td", { class: "num" }, num(f.rate / state.belt_rate)),
      bar(heat(f), allHeat, watts(heat(f))),
      h("td", {}, h("div", { class: "row small shares" }, f.shops.map((s) => h("button", { class: "part", type: "button", title: `${perSecond(s.rate)}`, onclick: () => go("shop", s.shop.name) },
        shopIcon(s.shop), h("span", { class: "quiet" }, s.shop.name), share(s.rate / f.rate)))))))))));
  if (mode !== "table") loadTotal();

  return [
    h("div", { class: "head" }, h("h1", {}, tr("All workshops"))),
    !shops.length ? h("p", { class: "empty" }, tr("No workshops yet, nothing to add up.")) : h("div", { class: "stack" },
      h("section", { class: "panel" }, h("dl", { class: "totals" },
        [[tr("Electricity"), powerText(electricity, beacons)], ...(made > 0 ? [[tr("Electricity made"), watts(made)]] : []), [tr("Pollution"), smog(pollution)], [tr("Machine count"), num(sum(shops, (s) => built(s.plan)))]]
          .map(([k, v]) => h("div", {}, h("dt", {}, k), h("dd", {}, v))),
        fuel.length ? h("div", {}, h("dt", {}, tr("Fuel")), h("dd", {}, fuelList(fuel))) : null)),
      tabs(),
      mode !== "table" ? (total ? diagram(total) : h("p", { class: "sub" }, tr("Calculating the combined diagram..."))) : [
      h("section", { class: "panel" }, h("h2", {}, tr("By workshop")), h("div", { class: "scroll" }, h("table", {}, head(tr("Workshop")),
        h("tbody", {}, shops.slice().sort((a, b) => b.plan.electricity - a.plan.electricity).map(({ workshop: w, plan }) => h("tr", {},
          h("td", {}, h("button", { class: "pair small", type: "button", onclick: () => go("shop", w.name) }, slot(shopIcon(w)), h("span", { class: "quiet" }, w.name))),
          h("td", { class: "num" }, num(built(plan))),
          bar(plan.electricity, electricity, watts(plan.electricity)), bar(plan.pollution, pollution, smog(plan.pollution)),
          h("td", { class: "nowrap" }, fuelList(plan.fuel)))))))),
      h("section", { class: "panel" }, h("h2", {}, tr("By machine")), h("div", { class: "scroll" }, h("table", {}, head(tr("Machine")),
        h("tbody", {}, byMachine.map(([name, m]) => h("tr", {},
          h("td", {}, h("div", { class: "pair small" }, slot(machineIcon(name)), title(name))),
          h("td", { class: "num" }, num(m.build)),
          bar(m.electricity, electricity, watts(m.electricity)), bar(m.pollution, pollution, smog(m.pollution)),
          h("td", { class: "nowrap" }, fuelList(merged([m.fuel]))))))))),
      fuel.length ? fuelTable() : null]),
  ];
}

async function removeShop(shop: Entry): Promise<void> {
  // The name may still be on its way to the disk.
  await saving;
  openDialog(tr("Delete workshop \"{name}\"?", { name: shop.workshop.name }), h("p", {}, tr("This cannot be undone.")), [
    h("button", { class: "btn", type: "button", onclick: closeDialog }, tr("Keep")),
    h("button", { class: "btn main", type: "button", onclick: () => save(async () => {
      setState(await api<State>("/api/delete", shop.workshop.name));
      closeDialog();
      go("shop", state.workshops[0]?.workshop.name);
    }) }, tr("Delete")),
  ]);
}

function settingsView(): Child[] {
  const c = state.config;
  const machines = (test: (category: string) => boolean): string[] => Object.entries(db().machines).filter(([, m]) => m.categories.some(test)).sort((a, b) => a[1].speed - b[1].speed).map(([n]) => n);
  const choice = (label: string, key: string, names: string[], current: string, icon: (name: string) => Child) => h("div", { class: "setting" }, h("span", {}, label), h("div", { class: "row" }, names.map((n) =>
    h("button", { class: "slot" + (n === current ? " on" : ""), type: "button", title: title(n), "aria-label": title(n), "aria-pressed": String(n === current), onclick: () => setConfig(key, n) }, icon(n)))));
  const text = (label: string, key: string, value: string, hint: string) => {
    const input = h("input", { value, placeholder: hint, "aria-label": label });
    input.addEventListener("change", async () => { if (!(await setConfig(key, input.value.trim() || "-"))) input.value = value; });
    return h("div", { class: "setting" }, h("span", {}, label), input);
  };
  const fuels = Object.entries(db().items).filter(([, i]) => i.fuel_categories.includes("chemical")).sort((a, b) => a[1].fuel_value - b[1].fuel_value).map(([n]) => n);
  const belts = Object.entries(db().belts).sort((a, b) => a[1].speed - b[1].speed).map(([n]) => n);
  const hand = (label: string, key: "inserter_hand" | "bulk_inserter_hand") => {
    const range = state.hands[key];
    return range && h("div", { class: "setting" }, h("span", {}, label), h("div", { class: "row" }, Array.from({ length: range.max - range.min + 1 }, (_, i) => range.min + i).map((n) =>
      h("button", { class: "slot" + (n === range.now ? " on" : ""), type: "button", "aria-pressed": String(n === range.now), onclick: () => setConfig(key, n) }, n))));
  };
  const inserter = state.inserters[c.inserter];
  const stack = state.inserters["stack-inserter"];
  const withSlots = Object.entries(db().machines).filter(([, m]) => m.uses_modules && m.module_slots).map(([n]) => n);
  const own = Object.keys({ ...c.modules, ...c.beacons }).filter((m) => m !== "*" && db().machines[m]);
  const bonuses = c.space_age ? Object.entries(c.research.recipes) : [];
  const instead = machines((x) => ["metallurgy", "electromagnetics", "cryogenics", "organic"].includes(x));
  const gameNote = c.space_age && !db().space_age ? tr("Space Age is not enabled in the game, so its recipes are not here.")
    : tr("Turn it off if you play without the expansion: its items, machines and quality disappear, and base recipes get their original ingredients.");
  return [
    h("div", { class: "head" }, h("h1", {}, tr("Settings"))),
    state.problems.length ? h("div", { class: "notes" }, state.problems.map((p) => h("p", { class: "warn" }, p))) : null,
    h("div", { class: "stack" },
      h("section", { class: "panel" }, h("h2", {}, tr("Game")),
        h("div", { class: "setting" }, h("span", {}, "Space Age"), h("div", { class: "tabs plain", role: "group", "aria-label": "Space Age" },
          ([[true, tr("On")], [false, tr("Off")]] as const).map(([on, label]) =>
            h("button", { type: "button", disabled: switchingGame, "aria-pressed": String(on === c.space_age), onclick: () => on !== c.space_age && setSpaceAge(on) }, label)))),
        h("p", { class: "sub" }, gameNote)),
      h("section", { class: "panel" }, h("h2", {}, tr("Goals")),
        h("div", { class: "setting" }, h("span", {}, tr("Unit of a new goal")), h("div", { class: "tabs plain", role: "group", "aria-label": tr("Unit of a new goal") },
          ([["second", tr("per second")], ["minute", tr("per minute")], ["belt", tr("belts")], ["machine", tr("machines")]] as const).map(([name, label]) =>
            h("button", { type: "button", "aria-pressed": String(name === c.unit), onclick: () => setConfig("unit", name) }, label)))),
        h("p", { class: "sub" }, tr("Fluids do not go on belts: with belts chosen, a fluid is set per second."))),
      h("section", { class: "panel" }, h("h2", {}, tr("Default machines")),
        choice(tr("Furnace"), "furnace", machines((x) => x === "smelting"), c.furnace, machineIcon),
        choice(tr("Assembling machine"), "assembler", machines((x) => x === "crafting").filter((n) => n.startsWith("assembling") || n === c.assembler), c.assembler, machineIcon),
        choice(tr("Mining drill"), "drill", machines((x) => x === "mining:basic-solid"), c.drill, machineIcon),
        choice(tr("Fuel"), "fuel", fuels, c.fuel, itemIcon),
        instead.length > 0 && h("div", { class: "setting" }, h("span", {}, tr("Use instead of them when they can run the recipe")), h("div", { class: "row" },
          instead.map((n) => {
            const on = c.prefer.includes(n);
            const next = on ? c.prefer.filter((p) => p !== n) : [...c.prefer, n];
            return h("button", { class: "slot" + (on ? " on" : ""), type: "button", title: title(n), "aria-label": title(n), "aria-pressed": String(on), onclick: () => setConfig("prefer", next.join(",") || "-") }, machineIcon(n));
          })))),
      h("section", { class: "panel" }, h("h2", {}, tr("Belt")),
        choice(tr("Type"), "belt", belts, c.belt, itemIcon),
        db().space_age && h("div", { class: "setting" }, h("span", {}, tr("Items per stack")), h("div", { class: "row" }, [1, 2, 3, 4].map((n) =>
          h("button", { class: "slot" + (n === c.belt_stack ? " on" : ""), type: "button", "aria-pressed": String(n === c.belt_stack), onclick: () => setConfig("belt_stack", n) }, n)))),
        h("p", { class: "sub" }, tr("A full belt carries {n} items per second", { n: num(state.belt_rate) }))),
      h("section", { class: "panel" }, h("h2", {}, tr("Inserter")),
        choice(tr("Type"), "inserter", insertersBySpeed(), c.inserter, itemIcon),
        hand(tr("Items in the hand"), "inserter_hand"),
        hand(tr("Items in the hand of bulk inserters"), "bulk_inserter_hand"),
        inserter && h("p", { class: "sub" }, tr("Takes {take} from a belt and puts {put} on it", { take: perSecond(inserter.from_belt), put: perSecond(inserter.to_belt) })),
        stack && state.hands.bulk_inserter_hand && h("p", { class: "sub" }, tr("Stack inserters carry {n} more than bulk ones", { n: stack.hand - state.hands.bulk_inserter_hand.now }))),
      h("section", { class: "panel" }, h("h2", {}, tr("Default modules and beacons")),
        h("p", { class: "sub" }, tr("s is speed, p productivity, e efficiency, the digit is the tier. p3 fills all slots, 2p3,2s3 splits them. 8s3 is eight beacons with speed module 3.")),
        text(tr("Modules in all machines"), "modules", c.modules["*"] || "", tr("for example p3")),
        text(tr("Beacons at all machines"), "beacons", c.beacons["*"] || "", tr("for example 8s3")),
        own.map((m) => [text(tr("{machine}: modules", { machine: title(m) }), `modules.${m}`, c.modules[m] || "", tr("same as all, 0 for no modules")), text(tr("{machine}: beacons", { machine: title(m) }), `beacons.${m}`, c.beacons[m] || "", tr("same as all, 0 for no beacons"))]),
        h("div", { class: "setting" }, h("span", {}, tr("Separately for a machine")), h("div", { class: "row small" }, withSlots.filter((m) => !own.includes(m)).map((m) =>
          h("button", { class: "slot", type: "button", title: title(m), "aria-label": title(m), onclick: () => setConfig(`modules.${m}`, "0") }, machineIcon(m)))))),
      h("section", { class: "panel" }, h("h2", {}, tr("Research bonuses")),
        h("p", { class: "sub" }, tr("They can be copied from a save on the \"Save file\" page.")),
        text(tr("Mining"), "bonus.mining", c.research.mining ? percentInput(c.research.mining) : "", "0%"),
        bonuses.map(([r, v]) => text(title(r), `bonus.${r}`, percentInput(v), "0%")))),
  ];
}

function duration(seconds: number): string {
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.round((seconds % 3600) / 60);
  return hours ? tr("{hours} h {minutes} min", { hours, minutes }) : tr("{minutes} min", { minutes });
}

function loadSaves(): void {
  if (scan.saves || scan.loading) return;
  scan.loading = true;
  attempt(async () => { scan.saves = await api<SaveFile[]>("/api/saves"); })
    .then(() => { scan.loading = false; scan.saves = scan.saves || []; if (page.kind === "save") render(); });
}

function readSave(name: string, use_bonuses: boolean): void {
  scan.busy = true;
  scan.name = name;
  render();
  attempt(async () => {
    scan.result = await api<ScanResult>("/api/scan", { name, use_bonuses });
    if (use_bonuses) {
      setState(await api<State>("/api/state"));
      toast(tr("Research bonuses are written to the settings"), true);
    }
  }).then(() => { scan.busy = false; if (page.kind === "save") render(); });
}

function saveView(): Child[] {
  loadSaves();
  const saves = scan.saves || [];
  const select = h("select", { "aria-label": tr("Save file"), disabled: scan.busy || !saves.length }, saves.map((s) =>
    h("option", { value: s.name, selected: s.name === scan.name },
      `${s.name}, ${new Date(s.modified * 1000).toLocaleString(locale(), { dateStyle: "medium", timeStyle: "short" })}`)));
  const head = h("div", { class: "head" }, h("h1", {}, tr("Save file")), select,
    h("button", { class: "btn main", type: "button", disabled: scan.busy || !saves.length, onclick: () => readSave(select.value, false) }, scan.busy ? tr("Reading...") : tr("Read")),
    scan.result && h("button", { class: "btn", type: "button", disabled: scan.busy, onclick: () => scan.result && readSave(scan.result.name, true) }, tr("Copy bonuses to the settings")));
  if (!scan.result) {
    const text = scan.busy ? tr("The game loads a copy of the save without a window and counts the machines. A large save takes longer.")
      : !scan.saves ? tr("Looking for saves...") : saves.length ? tr("Choose a save and press \"Read\". The save itself is not changed: the game opens a copy.") : tr("No saves found.");
    return [head, h("p", { class: "empty" }, text)];
  }
  const s = scan.result.summary;
  const facts: [string, string][] = [
    [tr("Save file"), scan.result.name],
    [tr("Play time"), duration(s.play_seconds)],
    [tr("Research"), tr("{done} of {total}", { done: s.research.done, total: s.research.total })],
  ];
  if (s.research.current_title) facts.push([tr("Researching now"), `${s.research.current_title}, ${Math.round(s.research.progress * 100)}%`]);
  if (s.rockets > 0) facts.push([tr("Rockets launched"), num(s.rockets)]);
  for (const b of s.bonuses) facts.push([b.title, percent(b.value)]);
  return [head,
    h("section", { class: "panel" }, h("dl", { class: "facts" }, facts.map(([k, v]) => [h("dt", {}, k), h("dd", {}, v)]))),
    s.surfaces.map(surfaceView)];
}

function surfaceView(s: Surface): HTMLElement {
  const machineRow = (m: MachineRow) => h("tr", {},
    h("td", {}, h("div", { class: "pair small" }, slot(machineIcon(m.machine), { quality: m.quality, label: m.machine_title }),
      m.product ? itemIcon(m.product) : null, m.recipe ? m.recipe_title : m.machine_title)),
    h("td", { class: "num" }, m.count),
    h("td", { class: "num" }, h("span", { class: m.working >= 0.8 ? "good" : m.working < 0.3 ? "warn" : null }, Math.round(m.working * 100) + "%")),
    h("td", {}, m.reason || ""),
    h("td", {}, [m.modules, m.beacons && tr("beacons {list}", { list: m.beacons })].filter(Boolean).join(", ")),
    h("td", { class: "num" }, m.max_rate ? num(m.rate) : ""),
    h("td", { class: "num" }, m.max_rate ? num(m.max_rate) : ""));
  const flowRow = (f: FlowRow) => h("tr", {},
    h("td", {}, h("div", { class: "pair small" }, slot(itemIcon(f.item)), f.title)),
    h("td", { class: "num" }, num(f.made / 60)), h("td", { class: "num" }, num(f.used / 60)),
    h("td", { class: "num" }, h("span", { class: f.deficit ? "warn" : null }, (f.made > f.used ? "+" : "") + num((f.made - f.used) / 60))));
  const table = (heads: [string, 1?][], rows: Child[]) => h("div", { class: "scroll" }, h("table", {},
    h("thead", {}, h("tr", {}, heads.map(([t, right]) => h("th", { class: right ? "num" : null }, t)))), h("tbody", {}, rows)));
  const meta = [s.evolution !== null && s.evolution !== undefined && tr("biter evolution {n}%", { n: Math.round(s.evolution * 100) }),
    s.power_made > 0 && tr("electricity {power}", { power: watts(s.power_used) })].filter(Boolean).join(", ");
  return h("div", { class: "stack surface" },
    h("div", {}, h("h1", {}, s.title), meta && h("p", { class: "sub" }, meta), s.low_power && h("p", { class: "warn" }, tr("Not enough electricity"))),
    s.machines.length ? h("section", { class: "panel" }, h("h2", {}, tr("Machines")),
      table([[tr("Makes")], [tr("Count"), 1], [tr("Working"), 1], [tr("Idle because")], [tr("Modules")], [tr("Now, /s"), 1], [tr("Limit, /s"), 1]], s.machines.map(machineRow))) : null,
    s.flows.length ? h("section", { class: "panel" }, h("h2", {}, tr("Made and used, per second over the last 10 minutes")),
      table([[tr("Item")], [tr("Made"), 1], [tr("Used"), 1], [tr("Difference"), 1]], s.flows.map(flowRow))) : null);
}

function side(): void {
  const place = (icon: Child, label: string, active: boolean, onclick: () => void) =>
    h("button", { class: "place", type: "button", "aria-current": active ? "page" : null, onclick }, icon, h("span", { title: label }, label));
  const pencil = () => svg("svg", { viewBox: "0 0 16 16", "aria-hidden": "true" }, svg("path", { d: "M2.5 13.5l.8-3.3 7.9-7.9 2.5 2.5-7.9 7.9zM9.4 4.1l2.5 2.5" }));
  const shops = h("ul", { class: "shops" }, state.workshops.map((shop) => h("li", {},
    place(slot(shopIcon(shop.workshop)), shop.workshop.name, page.kind === "shop" && page.name === shop.workshop.name, () => go("shop", shop.workshop.name)),
    h("button", { class: "change", type: "button", title: tr("Change the name and icon"), "aria-label": tr("Change the name and icon"), onclick: () => changeShop(shop.workshop.name) }, pencil()))));
  dragShops(shops);
  byId("side").setAttribute("aria-label", tr("Workshops"));
  byId("side").replaceChildren(
    h("button", { class: "btn main", type: "button", onclick: newShop }, tr("New workshop")),
    shops,
    h("ul", { class: "foot small" },
      h("li", {}, place(slot(machineIcon("substation")), tr("All workshops"), page.kind === "total", () => go("total"))),
      h("li", {}, place(slot(machineIcon("radar")), tr("Save file"), page.kind === "save", () => go("save"))),
      h("li", {}, place(slot(machineIcon("assembling-machine-2")), tr("Settings"), page.kind === "settings", () => go("settings")))),
    h("div", { class: "tabs languages", role: "group", "aria-label": tr("Language") }, languages.map(({ code, name }) =>
      h("button", { type: "button", lang: code, disabled: scan.busy, "aria-pressed": String(code === lang), onclick: () => setLanguage(code) }, name))),
  );
}

let pressed = false;
let postponed = false;
// Leaving a field saves it, and a button that is replaced between press and release gets no click.
window.addEventListener("pointerdown", (e) => { pressed = !e.button; }, true);
const released = (): void => {
  if (!pressed) return;
  pressed = false;
  setTimeout(() => { if (postponed) render(); });
};
window.addEventListener("pointerup", released, true);
window.addEventListener("pointercancel", released, true);
// The release can be missed outside the window and in the native menu of a list.
window.addEventListener("pointermove", (e) => { if (!e.buttons) released(); }, true);
window.addEventListener("change", (e) => { if (e.target instanceof HTMLSelectElement) released(); }, true);

function render(): void {
  postponed = pressed;
  if (postponed) return;
  if (page.kind === "shop" && !current()) page.name = state.workshops[0]?.workshop.name || null;
  side();
  const views = { settings: settingsView, save: saveView, total: totalView };
  const view = page.kind !== "shop"
    ? views[page.kind]()
    : current()
      ? shopView()
      : [h("div", { class: "empty" }, h("h1", {}, tr("No workshops yet")),
          h("p", {}, tr("Choose an item to see how many machines and raw materials it needs.")),
          h("button", { class: "btn main", type: "button", onclick: newShop }, tr("Create the first workshop")))];
  byId("main").replaceChildren(...flatten(view));
  document.title = (page.kind === "shop" && page.name ? page.name + " - " : "") + tr("Factorio workshops");
}

function fromHash(): void {
  const hash = decodeURIComponent(location.hash.slice(1));
  const kind = (["settings", "save", "total"] as const).find((k) => hash === "/" + k);
  if (kind) page = { kind, name: null };
  else page = { kind: "shop", name: hash || null };
}
window.addEventListener("hashchange", () => { fromHash(); render(); });

function setLanguage(code: Lang): void {
  attempt(async () => {
    await load(code);
    localStorage.setItem("lang", code);
    render();
    if (scan.result) readSave(scan.result.name, false);
  });
}

attempt(async () => {
  await load(lang);
  fromHash();
  render();
}).then(() => {
  if (!state) byId("main").replaceChildren(h("p", { class: "empty" }, tr("Could not load the data. Reload the page.")));
});
