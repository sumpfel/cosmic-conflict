# Adding content

Units, buildings, items and research are **rows in `data/*.ron`**. Adding one needs no engine
code unless you want a behaviour that does not exist yet. After every change:

```
cargo test --workspace
```

The loader checks every reference; a typo fails the tests with the row and the name.

## Rules

1. Everything is a row with a string `id`.
2. **Never rename or delete an id.** Add a new row and set `obsolete: true` on the old one: it
   still loads, but cannot be built or trained any more.
3. What a thing does comes from its **optional components**. A new component needs
   `#[serde(default)]`, so existing rows stay valid.
4. **Code acts on components, never on ids.** Not `if id == "warehouse"`, but "everything with
   `storage`".

## The shared header

Units, buildings and items all have it (`Def` in `cc_core::content`):

| Field | Meaning |
|---|---|
| `id` | permanent key |
| `name` | shown in the game |
| `description` | tooltip |
| `tags` | what research effects and inventory filters target |
| `model` | 3D model key (units and buildings; needs a generator in `tools/blender/`) |
| `icon` | reserved, not used yet |
| `obsolete` | no longer offered |

## New item (`data/items.ron`)

```ron
(
    id: "water",
    name: "Water",
    description: "Pumped from the sea.",
    mass: 1000,                              // grams per unit
    tags: ["liquid"],
    resource: Some((color: (80, 140, 255))), // stock item: top bar, cost, income
),
```

With `resource`, the item is in every player's stock and can be used right away:

```ron
cost: (metal: 100, water: 25),
income: (water: 0.5),
```

A new item starts at 0 in the stock. Keep `metal`, `crystal`, `gas` as the first three rows:
they are what deposits yield. A **new deposit type** is not a data row yet (it needs the world
generator, `cc_core::system`).

## New building (`data/buildings.ron`)

```ron
(
    id: "refinery",
    name: "Refinery",
    description: "Turns out a little gas.",
    group: Economy,
    cost: (metal: 200),
    time: 40.0,
    hp: 600.0,
    radius: 4.0,
    income: (gas: 0.5),
    sensors: (sight: 25.0),
    model: "factory",        // reuse a model, or add a generator
),
```

Then put `"refinery"` into the `builds` list of a unit (`data/units.ron`), or nobody can build it.

## New unit (`data/units.ron`)

```ron
(
    id: "heavy_drone",
    name: "Heavy Drone",
    domain: Ground,
    cost: (metal: 90),
    time: 16.0,
    pop: 2,
    hp: 90.0,
    speed: 6.0,
    radius: 1.0,
    sensors: (sight: 22.0),
    builds: ["extractor", "habitat"],
    model: "drone",
),
```

Then put `"heavy_drone"` into the `trains` list of a building.

## Components

| Component | On | What it does |
|---|---|---|
| `weapon` | unit, building | shoots (see `data/combat.ron`) |
| `sensors` | unit, building | sight, radar, seismic, deep, detect; `sight` is required |
| `aura` | unit, building | shield / repair field for own things nearby |
| `armor`, `armor_class`, `shield`, `shield_regen` | unit, building | damage handling |
| `builds` | unit | buildings it can construct |
| `colonizer` | unit | founds a building on another planet |
| `stealth` | unit | only detected enemies can target it |
| `avatar`, `personal_ship` | unit | the player's body and ship in first person |
| `start: 4` | unit | every player begins with this many |
| `trains` | building | units it produces |
| `requires` | building | finished buildings needed first |
| `income` | building | items per second while finished |
| `extracts`, `rate` | building | mines the deposit under it |
| `research` | building | runs research projects |
| `core` | building | losing the last one loses the match |
| `start: true` | building | the building every player begins with (exactly one) |
| `pop` | building | housing |
| `storage: Some((capacity: kg, filter: [tags]))` | building | holds items; the planet's stock is the sum over its storage buildings (see below) |
| `cargo: (metal: 200)` | unit (colonizer) | starter stock for the planet it founds; paid on top of `cost` |
| `tech` | unit, building | research needed first (`data/research.ron`) |
| `resource` | item | a stock item |
| `portable` | item | can be picked up, carried, held (`color`, box `size` in m) |
| `scatter` | item | how many lie around every home base at the start (portable only) |
| `weapon` | item | a firearm for first person: hold it, left click fires (same fields as a unit's `weapon`; needs `portable`) |
| `bag` | unit (avatar) | grams the avatar's bag holds |
| `mass` | item | weight in an inventory |

## Inventories

`cc_core::item::Inventory` is the one container type: `max_mass` in grams, `filter` (allowed
tags), `items`. Amounts are whole milli-units (`1.0` in a data file = `1000`). Items move only
through `cc_core::item::transfer`, which moves the whole amount or nothing. Containers: the
avatar's bag, item piles on the ground and **storage buildings**.

**Stock per planet.** There is no global stock. What a player owns on a planet is whatever lies
in its finished `storage` buildings there (`Sim::stock_at`). The command center and the outpost
are storages, so are the warehouse (solid goods) and the tank (liquids). Costs are paid from the
stock of the planet where they are spent (build site, training building, lab). Income and
mining go into the storages of the building's planet, and **a full storage stops the
extractor**. To use goods on another planet, carry them (the avatar's bag) or launch a colony
ship, whose `cargo` becomes the new outpost's first stock. A destroyed storage drops half of
its items as a pile. Rules for new content: give a building `storage` and it is a container;
the code never asks for an id.

## Not there yet

Recipes (`data/recipes.ron`), energy, equipment and vehicles are planned in
[PLAN_ITEMS.md](PLAN_ITEMS.md). Update this file when you add one of them.
