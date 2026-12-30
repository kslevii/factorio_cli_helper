# fac

A production calculator for Factorio: workshops, modules, beacons, quality. Runs in the browser and in the terminal. Recipes of Factorio 2.1.28 are built in, the game is needed only to read saves.

## Web

```bash
fac web
```

Opens the workshops in the browser.

A workshop has three views: "Table", "Diagram" (who gives how much to whom and what share of the item it is) and "Sankey" (the same, the width of a band equals the flow). The "All workshops" page adds up electricity, pollution, fuel and machines of all workshops. It has the same three views: in the combined diagram the output of some workshops covers the imports of others, "left over" is what nobody took and "missing" is what the workshops need but do not make enough of. A click on a node of a diagram shows what it takes and gives. "Icons only" in "Sankey" hides all the text, then a node shows its text when you point at it.

The table shows how many full belts each item takes and how many inserters the machines need. The belt and the inserter are chosen in the settings. A click on the inserter in the table changes it for the whole workshop.

Items are chosen from tabs and rows as in the crafting menu of the game, typing searches in all of them at once. "Add a recipe" adds any recipe to a workshop: cracking next to oil processing, a second way to make an item, another kind of a power plant. How much of it runs is decided by the calculation. This button is only on the page, the terminal calculates workshops with such recipes too.

Workshops in the side panel are moved by dragging. The pencil next to a workshop changes its name and icon, until then the icon is the one of the first goal.

The fuel of a workshop is changed by clicking it in the "Energy and pollution" panel. Until one is chosen, `fac set fuel` applies.

The page speaks English and Russian, item and machine titles included. The first visit follows the browser language, the switch is at the bottom of the side panel.

Workshops and settings are shared with the terminal. The server listens on `127.0.0.1` only.

## Installation

Building needs Rust and Node.js 18 or newer (compiles the web page).

```bash
npm ci --prefix assets/web
cargo install --path . --root ~/.local
```

## Recipes and icons

The recipes with and without Space Age are built in. So are 130 icons, cut from the pictures on the [artwork page](https://www.factorio.com/game/artwork) of Factorio. The pictures of electricity and heat are drawn for `fac`. Other items, Space Age included, show the first letters of their name.

`fac sync` reads the recipes and all icons from the installed game, this takes about two minutes. It is needed for mods, for another version of the game and for the full set of icons. What it has read replaces the built-in data. To go back, delete `data.json`, `data-without-space-age.json` and `icons` in `~/.config/fac`.

If Factorio is in an unusual place: `fac set factorio /path/to/the/executable`.

Factorio pictures belong to Wube Software and are subject to the [terms of the game](https://www.factorio.com/terms-of-service).

## Commands

```bash
fac web                               # workshops in the browser
fac                                   # the same in the terminal, help on ?
fac iron plate 15/s                   # quick calculation
fac electronic-circuit 1b --all       # the whole chain down to raw materials
fac iron-plate 1b -m electric-furnace -M p3 -b 8s3
fac electricity 40MW --all            # a power plant: steam engines, boilers, pumps, coal
fac save                              # statistics of the newest save
fac save gleba --use-bonuses          # another save, research bonuses go to the settings
fac sync                              # read recipes and icons from the installed game
```

Items are found by prototype name and by their English or Russian title in the game.

Amount: `15/s`, `900/m`, `1b` (belt), `10x` (machines), `40MW` (only electricity and heat, `kW` and `GW` are read too). Without an amount it is `1/s`, `100/s` for fluids and `10MW` for electricity and heat, `fac set unit` changes the unit.

Modules: `p3` fills all slots, `2p3,2s3` splits them, `p3@legendary` sets the quality. Letters: s speed, p productivity, e efficiency, q quality.

Beacons: `8s3` is eight beacons full of speed module 3. `4s3,4s2` is two sets. `8@epic:s3+e3` sets the beacon quality and mixes modules.

## Settings

`fac config` shows them, `fac set` changes them:

```bash
fac set furnace electric-furnace      # default furnace
fac set assembler assembling-machine-3
fac set belt fast-transport-belt
fac set inserter fast-inserter
fac set inserter_hand 3               # items in the hand, depends on research
fac set bulk_inserter_hand 4          # the same for bulk ones, a stack inserter carries 4 more
fac set unit belt                     # new goals in belts: second, minute, belt or machine
fac set modules p3                    # in all machines
fac set modules.electric-furnace 2p2  # only in this one
fac set beacons 8s3
fac set recipe.iron-plate casting-iron
fac set bonus.mining 30%
fac set space_age off                 # play without the expansion
fac set furnace                       # reset
```

`space_age` is on by default. If you play without the expansion, turn it off: its content disappears and base recipes get their original ingredients. `fac sync` reads both sets of recipes, the one without the expansion with its mods disabled. Your mod list is not changed. The same switch is in the settings of the web page and of the terminal interface. `fac save` always reads a save with the mods enabled in the game.

Modules forbidden for a recipe are skipped. Files are stored in `~/.config/fac`, the `FAC_HOME` variable sets another folder.

## How it calculates

- Speed, productivity and consumption follow the formulas of Factorio 2.1. `tests/engine.rs` checks them against measurements taken from game 2.1.28.
- A workshop is solved as a linear program: meet the goals with the least imports. That is why oil with cracking and loops like Kovarex enrichment work.
- The number of beacons means "how many reach each machine". Beacon power is not included in the total: it depends on the layout.
- Inserters are counted for a machine that takes everything from the chosen belt and puts everything on it. It is the smallest number by speed: ingredients on several belts may need more. Their speed is measured in game 2.1.28: a bulk inserter that moves 30 items/s between chests puts only 7 on a yellow belt. 564 measurements are in `tests/fixtures/inserters_2_1_28.json`, the error is below 3% for putting on a belt and below 13% for taking from it.
- Pollution is the machine's base value multiplied by its energy consumption and the pollution bonus of modules. 28 measurements from the game are in `tests/fixtures/pollution_2_1_28.json`. Spores of agricultural towers are not counted.
- Furnace fuel is taken from the same workshop if it makes any, otherwise it is shown apart from the imports.
- Oil and other fluid fields are calculated at a yield of 100%.

## Electricity

Electricity and heat are made like items, by steam engines with boilers, steam turbines with heat exchangers, nuclear reactors and heating towers.

- `power:nuclear-reactor:2` is a reactor with two working neighbours, each of them adds 100% of heat. The number of neighbours, up to three, is chosen with the recipe. Four reactors in a square have two neighbours each.
- What a workshop makes and what it uses are two numbers, nothing is subtracted: a plant of 40 MW with electric drills for its coal makes 40 MW and uses 1.8 MW.
- Fuel cells are counted for the exact number of reactors. In the game a reactor burns its cell also when nobody takes the heat.
- Quality multiplies the power, the fuel and the pollution of these buildings. `tests/engine.rs` compares all of them with measurements from game 2.1.28, they are in `tests/fixtures/power_2_1_28.json`.
- There are no solar panels, accumulators, fusion, heat for machines on Aquilo and turbines on steam of 165 degrees.

## Saves

`fac save` copies a save to a temporary folder, loads the copy in the installed game without a window together with a small mod (`assets/fac-export`) and samples the state of machines for 10 game seconds. The original file and the mods folder are not changed.
