import { base, db, h, image, isPower, itemIcon, itemKind, itemPath, itemRate, num, share, short, slot, svg, title, tr } from "./core.js";
import type { Child } from "./core.js";
import type { Drawing, GraphLink, GraphNode } from "./types.js";

type Edge = { a: number; b: number; back: boolean };
type Space = (dummyU: boolean, dummyV: boolean, heightU: number, heightV: number) => number;
interface Layout {
  edges: Edge[];
  chains: number[][];
  column: number[];
  columns: number;
  size: number[];
  y: number[];
  height: number;
}
interface Icon {
  path: string;
  name: string;
}
interface NodeInfo {
  kind: GraphNode["kind"];
  item: string;
  icon: Icon;
  machine?: Icon;
  name: string;
  text: string;
  rate?: string;
  word: string;
  label: string;
  details: string[];
}

function rankNodes(count: number, links: GraphLink[]): { edges: Edge[]; rank: number[] } {
  const edges: Edge[] = links.map((l) => ({ a: l.from, b: l.to, back: false }));
  const seen: number[] = new Array(count).fill(0);
  const visit = (v: number) => {
    seen[v] = 1;
    links.forEach((l, i) => {
      if (l.from !== v) return;
      if (seen[l.to] === 1) edges[i] = { a: l.to, b: v, back: true };
      else if (!seen[l.to]) visit(l.to);
    });
    seen[v] = 2;
  };
  const targets = new Set(links.map((l) => l.to));
  const all = [...Array(count).keys()];
  for (const v of [...all.filter((v) => !targets.has(v)), ...all]) if (!seen[v]) visit(v);

  const rank: number[] = new Array(count).fill(0);
  for (let moved = true; moved; ) {
    moved = false;
    for (const { a, b } of edges) if (rank[b] <= rank[a]) { rank[b] = rank[a] + 1; moved = true; }
  }
  for (let pass = 0; pass < 3; pass++) {
    for (const v of all.slice().sort((x, y) => rank[y] - rank[x])) {
      const next = edges.filter((e) => e.a === v);
      if (next.length > edges.filter((e) => e.b === v).length) rank[v] = Math.min(...next.map((e) => rank[e.b])) - 1;
    }
  }
  const first = Math.min(...rank);
  return { edges, rank: rank.map((r) => r - first) };
}

function orderLayers(layers: number[][], left: number[][], right: number[][]): number[][] {
  const place: number[] = [];
  const index = (list: number[][]) => list.forEach((layer) => layer.forEach((v, i) => { place[v] = i; }));
  const pairs = (u: number, v: number, side: number[][]) => {
    let n = 0;
    for (const a of side[u]) for (const b of side[v]) if (place[a] > place[b]) n += 1;
    return n;
  };
  const crossings = () => {
    let n = 0;
    for (const layer of layers) for (let i = 0; i < layer.length; i++) for (let j = i + 1; j < layer.length; j++) n += pairs(layer[i], layer[j], right);
    return n;
  };
  index(layers);
  let best = { n: crossings(), layers: layers.map((l) => l.slice()) };
  for (let t = 0; t < 30 && best.n; t++) {
    const forward = t % 2 === 0;
    const side = forward ? left : right;
    for (const layer of forward ? layers : layers.slice().reverse()) {
      const mean = new Map(layer.map((v) => [v, side[v].length ? side[v].reduce((s, u) => s + place[u], 0) / side[v].length : place[v]]));
      layer.sort((u, v) => mean.get(u)! - mean.get(v)!);
      layer.forEach((v, i) => { place[v] = i; });
    }
    for (let better = true, round = 0; better && round < 8; round++) {
      better = false;
      for (const layer of layers) {
        for (let i = 0; i + 1 < layer.length; i++) {
          const [u, v] = [layer[i], layer[i + 1]];
          if (pairs(v, u, left) + pairs(v, u, right) < pairs(u, v, left) + pairs(u, v, right)) {
            [layer[i], layer[i + 1], place[u], place[v]] = [v, u, i + 1, i];
            better = true;
          }
        }
      }
    }
    const n = crossings();
    if (n < best.n) best = { n, layers: layers.map((l) => l.slice()) };
  }
  return best.layers;
}

function settle(want: number[], weight: number[], gap: (i: number, j: number) => number): number[] {
  const shift = [0];
  for (let i = 1; i < want.length; i++) shift[i] = shift[i - 1] + gap(i - 1, i);
  const blocks: { sum: number; w: number; n: number }[] = [];
  want.forEach((y, i) => {
    blocks.push({ sum: (y - shift[i]) * weight[i], w: weight[i], n: 1 });
    for (let k = blocks.length - 1; k > 0 && blocks[k - 1].sum / blocks[k - 1].w > blocks[k].sum / blocks[k].w; k--) {
      const last = blocks.pop()!;
      blocks[k - 1] = { sum: blocks[k - 1].sum + last.sum, w: blocks[k - 1].w + last.w, n: blocks[k - 1].n + last.n };
    }
  });
  return blocks.flatMap((b): number[] => Array(b.n).fill(b.sum / b.w)).map((q, i) => q + shift[i]);
}

function layout(count: number, links: GraphLink[], height: (v: number) => number, thickness: (i: number) => number, space: Space): Layout {
  const { edges, rank } = rankNodes(count, links);
  const size = Array.from({ length: count }, (_, v) => height(v));
  const column = rank.slice();
  const left = Array.from({ length: count }, (): number[] => []);
  const right = Array.from({ length: count }, (): number[] => []);
  const chains = edges.map(({ a, b }, i) => {
    const chain = [a];
    for (let r = rank[a] + 1; r < rank[b]; r++) {
      chain.push(size.length);
      size.push(thickness(i));
      column.push(r);
      left.push([]);
      right.push([]);
    }
    chain.push(b);
    chain.slice(1).forEach((v, k) => { left[v].push(chain[k]); right[chain[k]].push(v); });
    return chain;
  });
  let layers = Array.from({ length: Math.max(...column) + 1 }, (): number[] => []);
  const added = new Set<number>();
  const add = (v: number) => {
    if (added.has(v)) return;
    added.add(v);
    layers[column[v]].push(v);
    right[v].forEach(add);
  };
  [...column.keys()].sort((u, v) => column[u] - column[v]).forEach(add);
  layers = orderLayers(layers, left, right);

  const dummy = (v: number) => v >= count;
  const y: number[] = [];
  const gap = (layer: number[]) => (i: number, j: number) => (size[layer[i]] + size[layer[j]]) / 2 + space(dummy(layer[i]), dummy(layer[j]), size[layer[i]], size[layer[j]]);
  for (const layer of layers) settle(layer.map(() => 0), layer.map(() => 1), gap(layer)).forEach((at, i) => { y[layer[i]] = at; });
  const pull = (u: number, v: number) => (dummy(u) && dummy(v) ? 6 : dummy(u) || dummy(v) ? 2 : 1);
  for (let t = 0; t < 60; t++) {
    const sides = t > 50 ? [left, right] : t % 2 ? [right] : [left];
    for (const layer of t % 2 ? layers.slice().reverse() : layers) {
      const want: number[] = [];
      const weight: number[] = [];
      for (const v of layer) {
        const near = sides.flatMap((side) => side[v].map((u) => [y[u], pull(u, v)]));
        const w = near.reduce((s, n) => s + n[1], 0);
        want.push(w ? near.reduce((s, n) => s + n[0] * n[1], 0) / w : y[v]);
        weight.push(w || 0.5);
      }
      settle(want, weight, gap(layer)).forEach((at, i) => { y[layer[i]] = at; });
    }
  }
  const top = Math.min(...y.map((at, v) => at - size[v] / 2));
  const bottom = Math.max(...y.map((at, v) => at + size[v] / 2));
  return { edges, chains, column, columns: layers.length, size, y: y.map((at) => at - top), height: bottom - top };
}

const colors = new Map<string, Promise<string | null>>();
function iconColor(item: string): Promise<string | null> {
  let color = colors.get(item);
  if (!color) {
    color = new Promise((done) => {
      const img = new Image();
      img.onerror = () => done(null);
      img.onload = () => {
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = 24;
        const pen = canvas.getContext("2d", { willReadFrequently: true })!;
        pen.drawImage(img, 0, 0, 24, 24);
        const px = pen.getImageData(0, 0, 24, 24).data;
        const sum = [0, 0, 0, 0];
        for (let i = 0; i < px.length; i += 4) {
          const [r, g, b, a] = px.subarray(i, i + 4);
          const w = a * (12 + Math.max(r, g, b) - Math.min(r, g, b));
          sum[0] += r * w; sum[1] += g * w; sum[2] += b * w; sum[3] += w;
        }
        if (!sum[3]) return done(null);
        const [r, g, b] = sum.slice(0, 3).map((x) => x / sum[3] / 255);
        const [hi, lo] = [Math.max(r, g, b), Math.min(r, g, b)];
        const l = (hi + lo) / 2;
        const s = hi === lo ? 0 : (hi - lo) / (1 - Math.abs(2 * l - 1));
        const turn = hi === lo ? 0 : hi === r ? ((g - b) / (hi - lo) + 6) % 6 : hi === g ? (b - r) / (hi - lo) + 2 : (r - g) / (hi - lo) + 4;
        done(`hsl(${Math.round(turn * 60)} ${Math.round(Math.min(s * 1.25, 0.75) * 100)}% ${Math.round(Math.min(Math.max(l, 0.46), 0.68) * 100)}%)`);
      };
      img.src = itemPath(item);
    });
    colors.set(item, color);
  }
  return color;
}

const BOX = { w: 92, h: 52, gap: 96, wide: 150 };
const BAR = { w: 12, gap: 150, label: 104 };

// Nothing in the diagram takes electricity, so it cannot be told how much of it is left.
const isLeft = (plan: Drawing, item: string): boolean => !!plan.whole && item !== "electricity";
const goalName = (plan: Drawing, item: string): string => (isLeft(plan, item) ? tr("Left over") : tr("Goal"));
const importName = (plan: Drawing): string => (plan.whole ? tr("Unknown") : tr("Imports"));
const importWord = (plan: Drawing): string => (plan.whole ? tr("unknown") : tr("import"));

const itemImage = (item: string): Icon => ({ path: itemKind(item), name: item });

function nodeIcon({ path, name }: Icon, x: number, y: number, size: number): SVGImageElement {
  const label = short(name);
  const icon = svg("image", { href: `/icons/${path}.png`, x, y, width: size, height: size });
  icon.addEventListener("error", () => icon.replaceWith(
    svg("text", { class: "none", x: x + size / 2, y: y + size / 2 + 4, "text-anchor": "middle" }, label)), { once: true });
  return icon;
}

const sumRates = (links: GraphLink[]): number => links.reduce((s, l) => s + l.rate, 0);
const sumMissing = (links: GraphLink[]): number => links.reduce((s, l) => s + (l.missing ?? 0), 0);
const sumMade = (links: GraphLink[]): number => sumRates(links) - sumMissing(links);

function describe(plan: Drawing): NodeInfo[] {
  return plan.graph.nodes.map((node, v): NodeInfo => {
    if (node.kind === "line") {
      const line = plan.lines[node.line];
      const recipe = db().recipes[line.recipe];
      const main = recipe.outputs[0].item;
      const single = recipe.outputs.length === 1;
      const icon = recipe.kind === "Craft" && !single ? { path: `recipe/${base(line.recipe)}`, name: line.recipe } : itemImage(main);
      const details = [tr("{machine} x{build} (exactly {exact})", { machine: title(line.setup.machine), build: line.build, exact: num(line.machines) })];
      if (line.shops) details.push(tr("Workshops: {list}", { list: line.shops.map(([name, n]) => `${name} ${n}`).join(", ") }));
      return { kind: "line", item: main, icon, machine: { path: `entity/${line.setup.machine}`, name: line.setup.machine }, name: recipe.title,
        text: num(line.build), rate: single ? itemRate(main, sumMade(plan.graph.links.filter((l) => l.from === v))) : undefined,
        word: tr("machines: {n}", { n: num(line.build) }), label: `${recipe.title}: ${details.join(". ")}`, details };
    }
    const what = { import: importName(plan), goal: goalName(plan, node.item), surplus: tr("Surplus"), missing: tr("Missing") }[node.kind];
    const rate = itemRate(node.item, node.rate);
    return { kind: node.kind, item: node.item, icon: itemImage(node.item), name: title(node.item), text: rate, rate,
      word: { import: importWord(plan), goal: goalName(plan, node.item).toLowerCase(), surplus: tr("surplus"), missing: tr("missing") }[node.kind],
      label: `${what}: ${title(node.item)}, ${rate}`, details: [] };
  });
}

function nodeCard(plan: Drawing, info: NodeInfo[], v: number, close: (e: MouseEvent) => void): HTMLElement {
  const node = info[v];
  const { links } = plan.graph;
  const ends = (list: GraphLink[], end: "from" | "to") => h("ul", {}, list.slice().sort((a, b) => b.rate - a.rate).map((l) => {
    const other = info[l[end]];
    const maker = end === "from" && other.name === title(l.item) ? other.machine : undefined;
    const icon = maker ?? other.icon;
    return h("li", { class: `pair of-${other.kind}`, title: other.label }, image(icon.path, icon.name),
      other.kind === "line" ? h("span", { class: "name" }, maker ? title(maker.name) : other.name) : h("span", { class: "name word" }, other.word),
      h("span", {}, itemRate(l.item, l.rate)), h("span", { class: "part sub" }, end === "to" && share(l.share)));
  }));
  const block = (heading: string, list: GraphLink[], end: "from" | "to"): Child => {
    if (!list.length) return null;
    if (node.kind !== "line") return [h("h3", {}, heading), ends(list, end)];
    const items = [...new Set(list.map((l) => l.item))].map((item) => list.filter((l) => l.item === item)).sort((a, b) => sumRates(b) - sumRates(a));
    return [h("h3", {}, heading), items.map((same) => {
      const { item } = same[0];
      const lacks = end === "to" && sumMissing(same) > 0;
      const all = links.filter((l) => l.item === item);
      return [
        h("div", { class: "pair item" }, itemIcon(item), h("span", { class: "name" }, title(item)), h("b", {}, itemRate(item, lacks ? sumMade(same) : sumRates(same)))),
        lacks && h("p", { class: "lack" }, tr("Needed {needed}, made {made}", { needed: itemRate(item, sumRates(all)), made: itemRate(item, sumMade(all)) })),
        ends(same, end)];
    })];
  };
  return h("section", { class: `card of-${node.kind}`, "aria-label": node.name },
    h("header", { class: "pair" }, slot(image(node.icon.path, node.icon.name)),
      h("div", { class: "name" }, h("h2", {}, node.name),
        node.kind !== "line" && h("p", {}, h("b", {}, node.text), " ", h("span", { class: "word" }, node.word)),
        node.details.map((text) => h("p", { class: "sub" }, text))),
      h("button", { class: "close", type: "button", "aria-label": tr("Close"), title: tr("Close"), onclick: close }, "\u00d7")),
    block(node.kind === "line" ? tr("Takes") : tr("Comes from"), links.filter((l) => l.to === v), "from"),
    block(node.kind === "line" ? tr("Gives") : tr("Goes to"), links.filter((l) => l.from === v), "to"));
}

function summary(plan: Drawing): HTMLElement {
  const list = (kind: "missing" | "surplus", name: string, nothing: string) => {
    const found = new Map(plan.graph.nodes.flatMap((n) => (n.kind === kind ? [[n.item, n.rate]] : [])));
    if (kind === "missing") for (const l of plan.graph.links) if (l.missing) found.set(l.item, (found.get(l.item) ?? 0) + l.missing);
    return h("div", { class: `row of-${kind}` }, found.size
      ? [h("span", { class: "word" }, name), [...found].sort((a, b) => b[1] - a[1]).map(([item, rate]) => h("span", { class: "part" }, itemIcon(item), title(item), h("b", {}, itemRate(item, rate))))]
      : h("span", { class: "sub" }, nothing));
  };
  return h("div", { class: "summary" },
    plan.whole && list("missing", tr("Missing"), tr("Nothing is missing")),
    list("surplus", tr("Surplus"), tr("No surplus")));
}

function ports(plan: Drawing, box: Layout, width: number[], sankey: boolean): { a: number; b: number }[] {
  const at = plan.graph.links.map(() => ({ a: 0, b: 0 }));
  const side = (v: number, end: "a" | "b", near: (chain: number[]) => number) => {
    const list = box.edges.map((_, i) => i).filter((i) => box.edges[i][end] === v).sort((i, j) => box.y[near(box.chains[i])] - box.y[near(box.chains[j])]);
    const total = list.reduce((s, i) => s + width[i], 0);
    let y = box.y[v] - total / 2;
    list.forEach((i, k) => {
      if (sankey) { at[i][end] = y + width[i] / 2; y += width[i]; }
      else at[i][end] = box.y[v] + ((k + 0.5) / list.length - 0.5) * (box.size[v] - 10);
    });
  };
  plan.graph.nodes.forEach((_, v) => { side(v, "a", (c) => c[1]); side(v, "b", (c) => c[c.length - 2]); });
  return at;
}

export function flowView(plan: Drawing, sankey: boolean, bare: boolean): Child {
  const { nodes, links } = plan.graph;
  if (!links.length) return h("p", { class: "empty" }, tr("The diagram appears once the workshop has something to make."));
  const info = describe(plan);
  const value = links.map((l) => l.rate * (db().items[l.item]?.fluid ? 0.1 : 1));
  const degree = (v: number, key: "from" | "to") => links.filter((l) => l[key] === v).length;

  let width: number[] = [];
  let box: Layout;
  if (sankey) {
    const load = (v: number, key: "from" | "to") => links.reduce((s, l, i) => s + (l[key] === v ? value[i] : 0), 0);
    const space: Space = (du, dv, hu, hv) => (du && dv ? 4 : Math.max(12, 30 - (hu + hv) / 2));
    const draw = (k: number) => {
      width = value.map((x) => Math.max(1.5, x * k));
      return layout(nodes.length, links, (v) => Math.max(4, load(v, "from") * k, load(v, "to") * k), (i) => width[i], space);
    };
    const { rank } = rankNodes(nodes.length, links);
    const columns: number[] = [];
    nodes.forEach((_, v) => { columns[rank[v]] = (columns[rank[v]] || 0) + Math.max(load(v, "from"), load(v, "to")); });
    box = draw(420 / Math.max(...columns.filter(Boolean)));
  } else {
    const top = Math.max(...value);
    width = value.map((x) => 1.5 + 3.5 * Math.sqrt(x / top));
    const space: Space = (du, dv) => (du && dv ? 10 : du || dv ? 14 : 20);
    box = layout(nodes.length, links, (v) => Math.max(BOX.h, degree(v, "to") * 17 + 8, degree(v, "from") * 7 + 10), () => 4, space);
  }

  const w = sankey ? BAR.w : BOX.w;
  const step = w + (sankey ? BAR.gap : box.edges.some((e) => e.back) ? BOX.wide : BOX.gap);
  const pad = 12;
  const x = (r: number) => pad + r * step;
  const at = ports(plan, box, width, sankey);
  const y = (v: number) => v + pad;
  const total = { w: x(box.columns - 1) + w + pad + (sankey ? BAR.label : 0), h: box.height + 2 * pad };
  const variable = (item: string) => `--c-${item.replace(":", "-")}`;
  const color = (item: string) => `var(${variable(item)}, #a39c90)`;

  const paths = links.map((link, i) => {
    const { a, b, back } = box.edges[i];
    const start = [x(box.column[a]) + w, y(at[i].a)];
    const end = [x(box.column[b]), y(at[i].b)];
    if (!sankey) (back ? start : end)[0] += back ? 7 : -7;
    const points = [start, ...box.chains[i].slice(1, -1).flatMap((v) => [[x(box.column[v]), y(box.y[v])], [x(box.column[v]) + w, y(box.y[v])]]), end];
    const line = (list: number[][], dy: number) => list.map(([px, py], k) => {
      if (!k) return `${px},${py + dy}`;
      const [qx, qy] = list[k - 1];
      return `C${(px + qx) / 2},${qy + dy} ${(px + qx) / 2},${py + dy} ${px},${py + dy}`;
    }).join("");
    // A filled shape: a thick stroke grows corners on steep bends.
    const d = sankey
      ? `M${line(points, -width[i] / 2)}L${line(points.slice().reverse(), width[i] / 2)}Z`
      : `M${line(points, 0)}`;
    const text = `${title(link.item)}: ${itemRate(link.item, link.rate)}, ${share(link.share)}. ${info[link.from].label} → ${info[link.to].label}`;
    const [tx, ty, way] = back ? [start[0] - 7, start[1], 1] : [end[0] + 7, end[1], -1];
    return svg("g", { class: "link", "data-from": link.from, "data-to": link.to },
      svg("title", {}, text),
      svg("path", sankey ? { d, fill: color(link.item) } : { d, fill: "none", stroke: color(link.item), "stroke-width": width[i] }),
      !sankey && [
        svg("path", { d: `M${tx},${ty}l${way * 9},-5v10z`, fill: color(link.item) }),
        svg("text", { x: tx + way * 12, y: ty - 4, "text-anchor": back ? "start" : "end" },
          itemRate(link.item, link.rate), link.share < 0.995 && svg("tspan", { class: "share", dx: 4 }, share(link.share))),
      ]);
  });

  const picture = svg("svg", { class: `flow${sankey ? " sankey" : ""}${bare ? " bare" : ""}`, viewBox: `0 0 ${total.w} ${total.h}`, style: `min-width:${Math.round(total.w * 0.72)}px;max-width:${Math.round(total.w * 1.15)}px`, role: "group", "aria-label": tr("Workshop diagram") });
  const canvas = h("div", { class: "canvas" }, picture);
  let pinned: number | null = null;
  let card: HTMLElement | null = null;
  const highlight = (v: number | null) => {
    picture.classList.toggle("picked", v !== null);
    const near = new Set([v]);
    picture.querySelectorAll<SVGElement>(".link").forEach((el) => {
      const [from, to] = [Number(el.dataset.from), Number(el.dataset.to)];
      const on = from === v || to === v;
      el.classList.toggle("on", on);
      if (on) near.add(from).add(to);
    });
    picture.querySelectorAll(".node").forEach((el, i) => el.classList.toggle("on", near.has(i)));
  };
  const place = () => {
    if (pinned === null || !card) return;
    const gap = 10;
    canvas.style.minHeight = "";
    const [all, node, size, view] = [canvas, boxes[pinned], card, canvas.parentElement!].map((el) => el.getBoundingClientRect());
    const right = Math.min(view.right, all.left + picture.getBoundingClientRect().width);
    const beside = node.right + gap + size.width <= right ? node.right + gap : node.left - gap - size.width;
    const below = beside < Math.max(view.left, all.left);
    const left = below ? Math.max(Math.min(node.left, right - size.width), view.left) : beside;
    const lowest = Math.min(all.bottom, window.innerHeight - gap) - size.height;
    const top = below ? node.bottom + gap : Math.max(Math.min(node.top, lowest), Math.max(all.top, gap));
    card.style.left = `${left - all.left}px`;
    card.style.top = `${top - all.top}px`;
    canvas.style.minHeight = `${top - all.top + size.height}px`;
  };
  const pin = (v: number | null) => {
    pinned = v;
    highlight(v);
    card?.remove();
    card = v === null ? null : nodeCard(plan, info, v, (e) => {
      pin(null);
      if (!e.detail) boxes[v].focus();
    });
    canvas.style.minHeight = "";
    document.removeEventListener("keydown", release);
    if (!card) return;
    document.addEventListener("keydown", release);
    canvas.append(card);
    place();
  };
  const release = (e: KeyboardEvent) => {
    if (!canvas.isConnected) document.removeEventListener("keydown", release);
    else if (e.key === "Escape" && !document.querySelector("dialog[open]")) pin(null);
  };
  const boxes = info.map((n, v) => {
    const [left, mid, tall] = [x(box.column[v]), y(box.y[v]), box.size[v]];
    const toggle = () => pin(pinned === v ? null : v);
    return svg("g", { class: `node ${n.kind}`, tabindex: 0, role: "button", "aria-label": n.label,
      onmouseenter: () => highlight(v), onmouseleave: () => highlight(pinned), onfocus: () => highlight(v), onblur: () => highlight(pinned), onclick: toggle,
      onkeydown: (e: KeyboardEvent) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); toggle(); } } },
      svg("title", {}, n.label),
      svg("rect", { x: left, y: mid - tall / 2, width: w, height: tall, rx: sankey ? 1 : 3, style: `--own:${color(n.item)}` }),
      sankey
        ? [svg("rect", bare ? { class: "hit", x: left, y: mid - 12, width: w + 30, height: 24 } : { class: "hit", x: left, y: mid - 15, width: w + BAR.label, height: 30 }),
           nodeIcon(n.icon, left + w + 6, mid - 12, 24),
           n.rate && svg("text", { x: left + w + 34, y: mid + 1 }, n.rate),
           svg("text", { class: "word", x: left + w + 34, y: mid + (n.rate ? 13 : 5) }, n.word)]
        : [nodeIcon(n.icon, left + 8, mid - 18, 36),
           n.machine
             ? [nodeIcon(n.machine, left + 55, mid - 21, 22), svg("text", { x: left + 66, y: mid + 18, "text-anchor": "middle" }, n.text)]
             // Power is wider than a rate, so its unit goes under the number.
             : n.text.split(" ").map((text, i, all) =>
                 svg("text", { x: left + 67, y: mid + (all.length > 1 ? 2 + i * 15 : 5), "text-anchor": "middle", class: i || text.length > 6 ? "long" : null }, text))]);
  });
  picture.append(...paths, ...boxes);
  for (const item of new Set([...links.map((l) => l.item), ...info.map((n) => n.item)])) {
    iconColor(item).then((c) => { if (c) picture.style.setProperty(variable(item), c); });
  }

  new ResizeObserver(place).observe(picture);
  const scroll = h("div", { class: "scroll" }, canvas);
  if (bare) return h("section", { class: "panel" }, scroll);
  const shown = new Set(info.map((n) => n.kind));
  const goals = [...new Set(info.flatMap((n) => (n.kind === "goal" ? [n.word] : [])))].join(", ");
  const kinds = [["line", tr("machine")], ["import", importWord(plan)], ["goal", goals], ["surplus", tr("surplus")], ["missing", tr("missing")]] as const;
  const legend = kinds.filter(([k]) => shown.has(k) && !(sankey && (k === "line" || k === "import")));
  return [
    h("section", { class: "panel" },
      summary(plan),
      scroll,
      h("p", { class: sankey ? "legend bars sub" : "legend sub" }, legend.map(([k, text]) => h("span", { class: "key-" + k }, text)),
        sankey && h("span", { class: "hint" }, tr("other nodes have the color of the item")),
        h("span", { class: "hint" }, sankey ? tr("The width of a band is items per second, fluids are drawn 10 times thinner.") : tr("The percentage is the share of the item that follows the arrow.")),
        sankey && links.some((l) => isPower(l.item)) && h("span", { class: "hint" }, tr("1 MW is as wide as 1 item per second.")),
        h("span", { class: "hint" }, tr("Click a node to see what it takes and gives.")))),
    splitTable(plan, info),
  ];
}

function splitTable(plan: Drawing, info: NodeInfo[]): Child {
  const shareText = ({ kind, item }: NodeInfo, part: string) => (kind === "surplus" ? tr("{part} to surplus", { part })
    : kind !== "goal" ? part : isLeft(plan, item) ? tr("{part} left over", { part }) : tr("{part} to the goal", { part }));
  const items = new Map<string, Map<number, { rate: number; share: number }>>();
  for (const l of plan.graph.links) {
    const to = items.get(l.item) ?? new Map<number, { rate: number; share: number }>();
    items.set(l.item, to);
    const old = to.get(l.to) || { rate: 0, share: l.share };
    to.set(l.to, { rate: old.rate + l.rate, share: old.share });
  }
  const rows = [...items].filter(([, to]) => to.size > 1)
    .map(([item, to]) => ({ item, total: [...to.values()].reduce((s, t) => s + t.rate, 0), to: [...to].sort((a, b) => b[1].rate - a[1].rate) }))
    .sort((a, b) => b.to.length - a.to.length || b.total - a.total);
  if (!rows.length) return null;
  return h("section", { class: "panel" }, h("h2", {}, tr("What is split between consumers")), h("div", { class: "scroll" }, h("table", { class: "split" },
    h("thead", {}, h("tr", {}, h("th", {}, tr("Item")), h("th", { class: "num" }, tr("Per second")), h("th", {}, tr("Goes to")))),
    h("tbody", {}, rows.map((r) => h("tr", {},
      h("td", {}, h("div", { class: "pair small" }, slot(itemIcon(r.item)), title(r.item))),
      h("td", { class: "num" }, isPower(r.item) ? itemRate(r.item, r.total) : num(r.total)),
      h("td", {}, h("div", { class: "row small" }, r.to.map(([v, t]) =>
        h("span", { class: "part", title: tr("{node}. Takes {rate}", { node: info[v].label, rate: itemRate(r.item, t.rate) }) },
          Object.assign(image(info[v].icon.path, info[v].icon.name), { alt: info[v].label }), shareText(info[v], share(t.share))))))))))));
}
