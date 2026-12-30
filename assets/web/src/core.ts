import type { Data, Drawing, State } from "./types.js";

const LANGUAGES = {
  en: { name: "English", locale: "en-US" },
  ru: { name: "Русский", locale: "ru-RU" },
};
export type Lang = keyof typeof LANGUAGES;
const isLang = (code: string | null | undefined): code is Lang => !!code && code in LANGUAGES;
export const languages = Object.entries(LANGUAGES).map(([code, { name }]) => ({ code: code as Lang, name }));

export let data: Data;
export let state: State;
export let total: Drawing | null = null;
export const setState = (next: State): void => { state = next; };
export const setTotal = (next: Drawing): void => { total = next; };

const saved = localStorage.getItem("lang");
export let lang: Lang = isLang(saved) ? saved : navigator.languages.map((l) => l.slice(0, 2)).find(isLang) ?? "en";
let catalog: Record<string, string> = {};

export const locale = (): string => LANGUAGES[lang].locale;

export function tr(text: string, values: Record<string, string | number> = {}): string {
  return (catalog[text] ?? text).replace(/\{(\w+)\}/g, (_, name: string) => String(values[name]));
}

export async function load(code: Lang): Promise<void> {
  const before = lang;
  lang = code;
  try {
    [catalog, data, state] = await Promise.all([
      code === "en" ? {} : api<Record<string, string>>(`/${code}.json`),
      api<Data>("/api/data"),
      api<State>("/api/state"),
    ]);
  } catch (e) {
    lang = before;
    throw e;
  }
  document.documentElement.lang = code;
}

export async function api<T>(path: string, body?: unknown): Promise<T> {
  const options: RequestInit = { headers: { "Accept-Language": lang } };
  if (body !== undefined) {
    total = null;
    options.method = "POST";
    options.body = JSON.stringify(body);
  }
  let response: Response;
  try {
    response = await fetch(path, options);
  } catch {
    throw new Error(tr("No connection to fac. Check that fac web is still running."));
  }
  const json = await response.json();
  if (!response.ok) throw new Error(json.error || tr("The server returned an error"));
  return json;
}

type Value = string | number | boolean | null | undefined;
type Handler = (event: never) => unknown;
export type Props = Record<string, Value | Handler>;
export type Child = Node | Value | Child[];

export const flatten = (children: Child[]): (Node | string)[] => children.flatMap((child) => {
  if (Array.isArray(child)) return flatten(child);
  if (child === null || child === undefined || typeof child === "boolean") return [];
  return [child instanceof Node ? child : String(child)];
});

function fill<T extends Element>(el: T, props: Props, children: Child[]): T {
  for (const [key, value] of Object.entries(props)) {
    if (value === undefined || value === null || value === false) continue;
    if (typeof value === "function") el.addEventListener(key.slice(2), value as EventListener);
    else if (key === "value" && "value" in el) el.value = String(value);
    else el.setAttribute(key, value === true ? "" : String(value));
  }
  el.append(...flatten(children));
  return el;
}

export function h<K extends keyof HTMLElementTagNameMap>(tag: K, props: Props, ...children: Child[]): HTMLElementTagNameMap[K] {
  return fill(document.createElement(tag), props, children);
}

export function svg<K extends keyof SVGElementTagNameMap>(tag: K, props: Props, ...children: Child[]): SVGElementTagNameMap[K] {
  return fill(document.createElementNS("http://www.w3.org/2000/svg", tag), props, children);
}

export const byId = (id: string): HTMLElement => document.getElementById(id) as HTMLElement;

let toastTimer: number | undefined;
export function toast(text: string, ok = false): void {
  const el = byId("toast");
  el.textContent = text;
  el.className = ok ? "show ok" : "show";
  // An open dialog covers everything that was shown before it.
  el.hidePopover();
  el.showPopover();
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => { el.className = ""; }, ok ? 2500 : 6000);
}

export async function attempt<T>(action: () => Promise<T>): Promise<T | undefined> {
  try {
    return await action();
  } catch (e) {
    toast(e instanceof Error ? e.message : String(e));
    return undefined;
  }
}

export function num(x: number): string {
  const a = Math.abs(x);
  const digits = a >= 1000 ? 0 : a >= 100 ? 1 : a >= 1 ? 2 : 3;
  return x.toLocaleString(locale(), { maximumFractionDigits: digits });
}
export function watts(w: number): string {
  if (w >= 1e9) return tr("{n} GW", { n: num(w / 1e9) });
  if (w >= 1e6) return tr("{n} MW", { n: num(w / 1e6) });
  return tr("{n} kW", { n: num(w / 1e3) });
}
export const smog = (x: number): string => tr("{n}/min", { n: num(x) });
export const perSecond = (x: number): string => tr("{n}/s", { n: num(x) });
export const percent = (x: number): string => (x > 0 ? "+" : "") + num(x * 100) + "%";
export const share = (x: number): string => (x < 0.01 ? "<1%" : Math.round(x * 100) + "%");
export const decimal = (x: number): string => String(x).replace(".", lang === "ru" ? "," : ".");
export const percentInput = (x: number): string => decimal(Number((x * 100).toFixed(6))) + "%";
export function parseNumber(text: string): number {
  const grouped = lang === "en" && /^\d{1,3}(,\d{3})+(\.\d+)?$/.test(text);
  return Number(grouped ? text.replaceAll(",", "") : text.replace(",", "."));
}

export const db = () => data.db;
export const isPower = (item: string): boolean => !!db().items[item]?.power;
export const itemRate = (item: string, rate: number): string => (isPower(item) ? watts(rate * 1e6) : perSecond(rate));
export function title(name: string): string {
  const { items, recipes, machines, modules, belts, beacons } = db();
  for (const table of [items, recipes, machines, modules, belts, beacons]) {
    if (table[name]) return table[name].title;
  }
  return name;
}

export const short = (name: string): string => title(name).slice(0, 3);
export function image(path: string, name: string): HTMLImageElement {
  const label = short(name);
  const img = h("img", { class: "icon", src: `/icons/${path}.png`, alt: "", loading: "lazy" });
  img.addEventListener("error", () => img.replaceWith(h("span", { class: "icon none" }, label)), { once: true });
  return img;
}
// The game has no pictures for "steam:500" and "power:nuclear-reactor:2", they get the usual one with the number on it.
const NUMBER = /:(\d+)$/;
export const base = (name: string): string => name.replace(NUMBER, "");
export function numbered(icon: HTMLElement, name: string): HTMLElement {
  const number = name.match(NUMBER)?.[1];
  return number ? h("span", { class: "numbered" }, icon, h("span", { class: "number" }, number)) : icon;
}
export const itemKind = (name: string): string => `${db().items[name]?.fluid ? "fluid" : "item"}/${base(name)}`;
export const itemPath = (name: string): string => `/icons/${itemKind(name)}.png`;
export const itemIcon = (name: string): HTMLElement => numbered(image(itemKind(name), name), name);
export const machineIcon = (name: string): HTMLImageElement => image(`entity/${name}`, name);
export function recipeIcon(name: string): HTMLElement {
  const recipe = db().recipes[name];
  return recipe && recipe.kind !== "Craft" && recipe.outputs[0]
    ? numbered(itemIcon(recipe.outputs[0].item), name)
    : numbered(image(`recipe/${base(name)}`, name), name);
}
export function qualityIcon(quality?: string): Child {
  if (!quality || quality === "normal") return null;
  const label = (db().qualities[quality]?.title ?? quality).slice(0, 1).toUpperCase();
  const img = h("img", { class: "quality", src: `/icons/quality/${quality}.png`, alt: "" });
  img.addEventListener("error", () => img.replaceWith(h("span", { class: `quality none ${quality}` }, label)), { once: true });
  return img;
}

export function slot(icon: Child, { count = 1, quality, label }: { count?: number; quality?: string; label?: string } = {}): HTMLElement {
  return h("span", { class: "slot", title: label }, icon, qualityIcon(quality), count > 1 ? h("span", { class: "badge" }, Number.isInteger(count) ? count : num(count)) : null);
}
