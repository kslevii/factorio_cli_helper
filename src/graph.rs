use crate::solve::{LinePlan, Plan};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Node {
    Line(usize),
    Import(String),
    Goal(String),
    Surplus(String),
}

#[derive(Debug, Clone)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    pub item: String,
    pub rate: f64,
    pub share: f64,
    pub missing: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
}

#[derive(Default)]
struct Sides {
    from: Vec<(usize, f64)>,
    to: Vec<(usize, f64)>,
}

pub fn graph(plan: &Plan) -> Graph {
    let mut graph = Graph::default();
    let mut items: BTreeMap<&str, Sides> = BTreeMap::new();
    for (index, line) in plan.lines.iter().enumerate().filter(|(_, l)| l.crafts > 0.0) {
        let node = graph.add(Node::Line(index));
        let mut net: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
        for f in &line.outputs {
            net.entry(&f.item).or_default().0 += f.rate;
        }
        for f in line.inputs.iter().chain(&line.fuel) {
            net.entry(&f.item).or_default().1 += f.rate;
        }
        for (item, (made, used)) in net {
            let rate = made - used;
            if rate.abs() > noise(made + used) {
                let sides = items.entry(item).or_default();
                if rate > 0.0 { sides.from.push((node, rate)) } else { sides.to.push((node, -rate)) }
            }
        }
    }
    for f in plan.outputs.iter().filter(|f| f.rate > 0.0) {
        let node = graph.add(Node::Goal(f.item.clone()));
        items.entry(&f.item).or_default().to.push((node, f.rate));
    }
    for (item, mut sides) in items {
        let sum = |list: &[(usize, f64)]| list.iter().map(|(_, rate)| rate).sum::<f64>();
        let extra = sum(&sides.from) - sum(&sides.to);
        if extra.abs() > noise(sum(&sides.from) + sum(&sides.to)) {
            if extra > 0.0 {
                sides.to.push((graph.add(Node::Surplus(item.into())), extra));
            } else {
                sides.from.push((graph.add(Node::Import(item.into())), -extra));
            }
        }
        let total = sum(&sides.from);
        for &(from, given) in &sides.from {
            for &(to, taken) in &sides.to {
                let share = taken / total;
                graph.links.push(Link { from, to, item: item.into(), rate: given * share, share, missing: 0.0 });
            }
        }
    }
    graph
}

#[derive(Debug, Clone)]
pub struct Group {
    pub recipe: String,
    pub machine: String,
    pub machines: f64,
    pub build: u32,
    pub shops: Vec<(String, u32)>,
}

#[derive(Debug, Clone, Default)]
pub struct Total {
    pub groups: Vec<Group>,
    pub graph: Graph,
}

pub fn total<'a>(shops: impl IntoIterator<Item = (&'a str, &'a Plan)>) -> Total {
    let mut out = Total::default();
    let mut flows: BTreeMap<(Node, Node, String), (f64, f64)> = BTreeMap::new();
    let mut spare: BTreeMap<String, Vec<(Node, f64)>> = BTreeMap::new();
    let mut goals = spare.clone();
    let mut needs = spare.clone();
    let mut makers = spare.clone();
    let mut givers = spare.clone();
    for (name, plan) in shops {
        let one = graph(plan);
        let nodes: Vec<Node> = one
            .nodes
            .iter()
            .map(|node| match node {
                Node::Line(i) => Node::Line(out.group(name, &plan.lines[*i])),
                other => other.clone(),
            })
            .collect();
        for link in one.links {
            let (from, to) = (nodes[link.from].clone(), nodes[link.to].clone());
            if matches!(from, Node::Line(_)) {
                makers.entry(link.item.clone()).or_default().push((from.clone(), link.rate));
                if matches!(to, Node::Goal(_) | Node::Surplus(_)) {
                    givers.entry(link.item.clone()).or_default().push((from.clone(), link.rate));
                }
            }
            match (&from, &to) {
                (Node::Import(_), _) => needs.entry(link.item).or_default().push((to, link.rate)),
                (_, Node::Goal(_)) => goals.entry(link.item).or_default().push((from, link.rate)),
                (_, Node::Surplus(_)) => spare.entry(link.item).or_default().push((from, link.rate)),
                _ => flows.entry((from, to, link.item)).or_default().0 += link.rate,
            }
        }
    }

    let sum = |list: &[(Node, f64)]| list.iter().map(|(_, rate)| rate).sum::<f64>();
    let mut send = |from: &Node, to: &Node, item: &str, rate: f64, missing: f64, scale: f64| {
        if rate > noise(scale) && from != to {
            let flow = flows.entry((from.clone(), to.clone(), item.into())).or_default();
            *flow = (flow.0 + rate, flow.1 + missing);
        }
    };
    let mut left: BTreeMap<String, f64> = needs.iter().map(|(item, list)| (item.clone(), sum(list))).collect();
    for (made, end) in [(spare, Node::Surplus as fn(String) -> Node), (goals, Node::Goal)] {
        for (item, from) in made {
            let (have, wanted) = (sum(&from), needs.get(&item).map_or(0.0, |list| sum(list)));
            let missing = left.entry(item.clone()).or_default();
            let given = have.min(*missing);
            *missing -= given;
            for (node, rate) in &from {
                for (to, need) in needs.get(&item).into_iter().flatten() {
                    send(node, to, &item, rate / have * given * need / wanted, 0.0, have);
                }
                send(node, &end(item.clone()), &item, rate * (1.0 - given / have), 0.0, have);
            }
        }
    }
    for (item, list) in &needs {
        let wanted = sum(list);
        let made = givers.get(item).or(makers.get(item));
        for (to, need) in list {
            let lack = left[item] * need / wanted;
            match made {
                Some(from) => from.iter().for_each(|(node, rate)| {
                    let part = lack * rate / sum(from);
                    send(node, to, item, part, part, wanted);
                }),
                None => send(&Node::Import(item.clone()), to, item, lack, 0.0, wanted),
            }
        }
    }

    let mut all: BTreeMap<&str, f64> = BTreeMap::new();
    let mut taken: BTreeMap<(&Node, &str), f64> = BTreeMap::new();
    for ((_, to, item), (rate, _)) in &flows {
        *all.entry(item).or_default() += rate;
        *taken.entry((to, item)).or_default() += rate;
    }
    let mut graph = Graph::default();
    for ((from, to, item), &(rate, missing)) in &flows {
        let share = taken[&(to, item.as_str())] / all[item.as_str()];
        let (from, to) = (graph.find(from), graph.find(to));
        graph.links.push(Link { from, to, item: item.clone(), rate, share, missing });
    }
    out.graph = graph;
    out
}

impl Total {
    fn group(&mut self, shop: &str, line: &LinePlan) -> usize {
        let machine = &line.setup.machine;
        let i = self.groups.iter().position(|g| g.recipe == line.recipe && g.machine == *machine).unwrap_or_else(|| {
            let (recipe, machine) = (line.recipe.clone(), machine.clone());
            self.groups.push(Group { recipe, machine, machines: 0.0, build: 0, shops: vec![] });
            self.groups.len() - 1
        });
        let group = &mut self.groups[i];
        group.machines += line.machines;
        group.build += line.machines_ceil();
        group.shops.push((shop.into(), line.machines_ceil()));
        i
    }
}

impl Graph {
    fn add(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    fn find(&mut self, node: &Node) -> usize {
        self.nodes.iter().position(|n| n == node).unwrap_or_else(|| self.add(node.clone()))
    }
}

fn noise(scale: f64) -> f64 {
    1e-7 * scale.max(1e-3)
}
