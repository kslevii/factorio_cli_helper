export interface Flow {
  item: string;
  rate: number;
}

export interface Place {
  title: string;
  group: string;
  subgroup: string;
  order: number;
}

export interface Item extends Place {
  fluid: boolean;
  power: boolean;
  fuel_value: number;
  fuel_categories: string[];
}

export interface Recipe extends Place {
  kind: "Craft" | "Mining" | "Pump" | "Power";
  time: number;
  inputs: { item: string; amount: number }[];
  outputs: { item: string; amount: number }[];
}

export interface Machine {
  title: string;
  speed: number;
  categories: string[];
  module_slots: number;
  uses_modules: boolean;
  uses_beacons: boolean;
}

export interface Db {
  space_age: boolean;
  items: Record<string, Item>;
  recipes: Record<string, Recipe>;
  machines: Record<string, Machine>;
  modules: Record<string, { title: string; category: string; tier: number }>;
  beacons: Record<string, { title: string; module_slots: number }>;
  belts: Record<string, { title: string; speed: number }>;
  inserters: Record<string, { title: string; swing: number; hand: number; max_hand: number }>;
  qualities: Record<string, { title: string; level: number }>;
  groups: Record<string, { title: string; order: number }>;
}

export interface Data {
  db: Db;
  recipes_for: Record<string, string[]>;
  machines_for: Record<string, string[]>;
  beacon: string;
  beacon_modules: string[];
}

export interface ModuleStack {
  name: string;
  quality: string;
  count: number;
}

export interface BeaconSet {
  beacon: string;
  quality: string;
  count: number;
  modules: ModuleStack[];
}

export interface Setup {
  machine: string;
  quality: string;
  modules: ModuleStack[];
  beacons: BeaconSet[];
}

export interface Goal {
  item: string;
  amount: string;
}

export interface Line {
  recipe: string;
  machine?: string;
  quality?: string;
  modules?: ModuleStack[];
  beacons?: BeaconSet[];
}

export interface Workshop {
  name: string;
  icon?: string;
  order?: number;
  fuel?: string;
  inserter?: string;
  goals: Goal[];
  lines: Line[];
}

export type GraphNode = { kind: "line"; line: number } | { kind: "import" | "goal" | "surplus" | "missing"; item: string; rate: number };

export interface GraphLink extends Flow {
  from: number;
  to: number;
  share: number;
  missing?: number;
}

export interface DrawingLine {
  recipe: string;
  setup: { machine: string };
  machines: number;
  build: number;
  shops?: [string, number][];
}

export interface Drawing {
  whole?: boolean;
  lines: DrawingLine[];
  graph: { nodes: GraphNode[]; links: GraphLink[] };
}

export interface LinePlan extends DrawingLine {
  setup: Setup;
  allowed_modules: string[];
  inserters: { input: number; output: number; total: number } | null;
  inputs: Flow[];
  outputs: Flow[];
  effect: { speed: number; productivity: number; consumption: number };
  electricity: number;
  pollution: number;
  fuel: Flow | null;
}

export interface Plan extends Drawing {
  lines: LinePlan[];
  imports: Flow[];
  outputs: Flow[];
  surplus: Flow[];
  electricity: number;
  electricity_made: number;
  pollution: number;
  fuel: Flow[];
  warnings: string[];
  inserter: string | null;
}

export interface Entry {
  workshop: Workshop;
  plan: Plan;
}

export interface Config {
  space_age: boolean;
  unit: "second" | "minute" | "belt" | "machine";
  furnace: string;
  assembler: string;
  drill: string;
  belt: string;
  belt_stack: number;
  inserter: string;
  fuel: string;
  prefer: string[];
  modules: Record<string, string>;
  beacons: Record<string, string>;
  recipes: Record<string, string>;
  research: { mining: number; recipes: Record<string, number> };
}

export interface State {
  config: Config;
  problems: string[];
  belt_rate: number;
  inserters: Record<string, { hand: number; from_belt: number; to_belt: number }>;
  hands: Partial<Record<"inserter_hand" | "bulk_inserter_hand", { now: number; min: number; max: number }>>;
  default_amount: { item: string; fluid: string; power: string };
  own_recipes: Record<string, string>;
  workshops: Entry[];
}

export interface SaveFile {
  name: string;
  size: number;
  modified: number;
}

export interface MachineRow {
  machine: string;
  machine_title: string;
  quality: string;
  recipe: string;
  recipe_title: string;
  product: string | null;
  modules: string;
  beacons: string;
  count: number;
  working: number;
  reason: string | null;
  rate: number;
  max_rate: number;
}

export interface FlowRow {
  item: string;
  title: string;
  made: number;
  used: number;
  deficit: boolean;
}

export interface Surface {
  title: string;
  evolution: number | null;
  power_made: number;
  power_used: number;
  low_power: boolean;
  machines: MachineRow[];
  flows: FlowRow[];
}

export interface ScanResult {
  name: string;
  summary: {
    play_seconds: number;
    research: { done: number; total: number; current_title: string | null; progress: number };
    rockets: number;
    bonuses: { title: string; value: number }[];
    surfaces: Surface[];
  };
}
