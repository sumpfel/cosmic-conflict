# Plan — Items, Inventories, Equipment, Placeables, Terrain, Optimization

_Draft 2026-12-01, planning only (nothing implemented). Basis for the next sprint's work packages._

## 1. Goal

One content model that every teammate (and every teammate's Claude) can extend **by adding data
rows**, not by touching engine code. Items, buildings and units are rows built from **optional
components**; the simulation works on components, never on ids.

Four rules (binding once accepted):

1. **Everything is a row** in `data/*.ron` with a string `id`. Ids are never renamed or deleted
   (add a new one, mark the old one `obsolete: true`).
2. **Rows are built from optional components** (`#[serde(default)]`), so old rows stay valid when a
   component is added.
3. **Code acts on components, never on names.** Never `if id == "warehouse"`; always "everything
   with `storage`".
4. **One validator + test**: every id reference is resolved at load; a typo fails `cargo test`.

## 2. Content model

```
               ┌────────────────────── shared header ──────────────────────┐
               │ id · name · description · tags · model · icon · obsolete  │
               └───────────────────────────────────────────────────────────┘
        ItemDef                      BuildingDef                    UnitDef
   (data/items.ron)             (data/buildings.ron)            (data/units.ron)
   + components:                + components:                   + components:
     stack / mass                 storage                         cargo
     resource                     energy (+/-)                    equip_slots
     equip                        crafts (recipes)                vehicle (dock)
     tool                         hangar (docks units)            avatar
     deploy  ─────── places ───►  packable ─── packs into ──► item
     consumable                   extracts / pumps               (existing: weapon,
     energy_cell                  (existing: weapon, aura,         sensors, aura, …)
                                   sensors, income, …)
                 RecipeDef (data/recipes.ron): inputs → outputs, made in, time, tech
```

### 2.1 Item components

| Component | Meaning | Examples |
|---|---|---|
| `stack` / `mass` | max per stack, kg per unit; bulk resources have no stack limit | every item |
| `resource` | bulk good, shown in the planet stock bar, mined from deposits | metal, crystal, gas, water, ice |
| `equip(slot, modifiers)` | can be worn by an avatar/unit with that slot; modifiers reuse the research effect system | helmet, jetpack, shield belt |
| `tool(kind, power)` | active use while equipped: `Dig`, `Build`, `Repair`, `Weapon` | drill, welder, rifle |
| `deploy(target)` | place the item in the world → becomes that building/unit | turret kit → `laser_turret` |
| `consumable(effect)` | used up on use | medkit, fuel cell |
| `energy_cell(capacity)` | portable energy for tools/vehicles | battery |

### 2.2 Building and unit components (new)

| Component | On | Meaning |
|---|---|---|
| `storage(max_mass, filter?)` | building | holds items; `filter` = only tags (e.g. only `liquid` for a tank) |
| `energy(±rate)` | building | produces (+) or consumes (−) planet grid energy |
| `battery(capacity)` | building | stores grid energy |
| `crafts([recipe tags])` | building | runs recipes from `recipes.ron` |
| `hangar(slots, accepts)` | building | docks units: garage accepts `car`, ship station accepts `ship` |
| `packable(item)` | building | can be packed back into its kit item |
| `cargo(max_mass)` | unit | carries items (avatar bag, truck, cargo ship) |
| `equip_slots([..])` | unit | which equipment it can wear (avatar: head, body, hand, back) |
| `vehicle(dock)` | unit | needs a building with a matching `hangar` to be built / stored / refuelled |

### 2.3 How equipment and buildings connect — three patterns

```
 A  CARRIED TOOL          drill ──equip(hand)──► avatar         just take it, use it
                          (tool: Dig)                           (digs terrain, yields items)

 B  DEPLOYABLE            turret_kit ──deploy──► laser_turret   place anywhere valid;
                          (item in a bag)  ◄──pack── (building) pack it up again

 C  DOCKED VEHICLE        garage (hangar: car) ──builds/stores──► car (vehicle: garage)
                          ship_station (hangar: ship) ──────────► personal ship
                          no free dock = cannot build / cannot land and store
```

Every new piece of equipment is one of these three; no new pattern needs engine code.
The existing personal ship + landing pad becomes pattern C (landing pad = `hangar(1, ship)`).

## 3. Containers (inventories)

- **One type everywhere**: `Inventory { max_mass, filter, items }`. Lives on: nation stock of a
  planet, buildings with `storage`, units with `cargo` (avatar bag, vehicles, ships), item piles
  on the ground (dropped or from destroyed buildings).
- **Amounts are integers** (milli-units, `u32`/`u64`), not `f32`: no float drift, exact checks,
  cheap to diff over the network. Income of 1.5/s still works (1500 milli-units per second).
- **Layout**: a small sorted `Vec<(ItemKind, amount)>` instead of a `HashMap` — containers hold
  few kinds, so a short array is faster and smaller (see O4).
- **Every change goes through one function** `transfer(from, to, item, amount)` in `cc_sim`:
  checks range, capacity, filter, ownership; this is the only place that moves items, so bugs
  and cheats have one place to look.

## 4. Energy and water

- **Energy is a flow, not an item**: per planet, per nation, `produced − consumed` each second.
  Shortage → consumers run at `produced / consumed` speed (one rule for all, no special cases).
  `battery` buildings buffer it; `energy_cell` items carry it to tools and vehicles.
- **Water is a normal resource item**: from water deposits (pump building) and from seas
  (pump placed on a coast). Ice planets: ice deposits → melter recipe → water.

## 5. Terrain deformation (drill)

- Terrain today = `Planet::height(dir)` (procedural noise, deterministic).
- Add a **sparse edit layer** per planet: list of `Dig { dir, radius, depth }`.
  `height(dir) = noise(dir) − Σ edits nearby`. Same function for rendering, first-person
  collision and unit placement → all stay consistent automatically.
- Network: one small event per dig (not meshes). Deterministic (`libm` only).
- Client: re-mesh only the planet chunk(s) the edit touches.
- Digging into a deposit yields its resource into the digger's bag.
- **Other road**: voxel planets (caves, tunnels). Far more memory, network and code; not
  worth it unless caves become a design goal. Recommendation: sparse edits.

## 6. Open decisions (owner / team)

| # | Question | Default if nobody decides |
|---|---|---|
| D1 | Planet stock per planet, or one shared nation stock? | per planet; colony ship carries a starter cargo; cargo transport later (AP-E3) |
| D2 | Avatar bag limit by mass or by slots? | mass |
| D3 | Destroyed building: inventory lost or dropped as a pile? | dropped (50 %) |
| D4 | Can enemies take from piles / storages? | piles yes, storages only when destroyed |
| D5 | Are recipes researched or all open? | gated by `tech`, like buildings |

## 7. Work packages

Size: S ≈ 1 session, M ≈ 2–3, L ≈ 4+. "→" = depends on.

### Epic 0 — Prerequisite
| AP | Title | Size | Done when |
|---|---|---|---|
| 0.1 | Merge `scrum-45-first-person` + `ship-personal` into main | S | main builds, all tests green, bots still play |
| 0.2 | **Performance baseline** (= O1, do before any refactor) | S | numbers recorded in STATUS.md |

### Epic A — Content foundation
| AP | Title | Size | Done when |
|---|---|---|---|
| A1 | Shared def header + component pattern for units/buildings | M | existing rows load unchanged; all tests green |
| A2 | Item registry `data/items.ron`, `ItemKind`, validator | M | metal / crystal / gas are items; a new item needs one row only → A1 |
| A3 | Replace `Res`, `Cost {metal,crystal,gas}`, `stock: [f32;3]` with item amounts | L | costs / income / HUD / bots work with any resource item; protocol bumped → A2 |
| A4 | Recipes `data/recipes.ron` + `crafts` component | M | a building turns inputs into outputs over time → A2, B1 |

### Epic B — Containers
| AP | Title | Size | Done when |
|---|---|---|---|
| B1 | `Inventory` type + `transfer()` + unit tests | M | add/remove/capacity/filter covered by tests → A2 |
| B2 | Nation stock per planet (D1) | M | each planet has its own stock; HUD shows the focused planet's stock → A3, B1 |
| B3 | Building `storage` + warehouse / tank buildings | S | storage raises the planet's capacity or holds items → B1 |
| B4 | Avatar bag (`cargo`): pick up, drop, take from / put into a building | M | works in first person, server-checked range → B1 |
| B5 | Item piles on the ground (drop, destroyed buildings) | S | pile entity, visible, can be emptied → B1 |
| B6 | Inventory UI: bag window, building storage panel, planet stock bar | M | egui windows, drag or click transfer → B2–B4 |

### Epic C — Energy and water
| AP | Title | Size | Done when |
|---|---|---|---|
| C1 | Planet energy grid (`energy`, `battery`) + shortage slowdown | M | HUD shows balance; shortage slows consumers → A1 |
| C2 | Water resource: deposits, coast pump, ice melter recipe | S | water mined and used in a recipe → A3, A4 |
| C3 | Generator buildings (solar, reactor) + models | S | 2 generators with Blender generators → C1 |

### Epic D — Equipment and placeables
| AP | Title | Size | Done when |
|---|---|---|---|
| D1 | `equip` + `equip_slots`, modifiers via the research effect system | M | a worn item changes the avatar's stats → B4 |
| D2 | Pattern A: `tool` component + drill as first tool | M | drill equipped in hand, use = dig (needs E1) → D1 |
| D3 | Pattern B: `deploy` / `packable` + turret kit | M | kit placed as turret, packed back into kit → B4 |
| D4 | Pattern C: `hangar` / `vehicle`; garage + car; landing pad → ship station | L | car built at and stored in garage; ship docks at station → B1 |
| D5 | `consumable` + `energy_cell` (medkit, battery) | S | used up on use; powers a tool → D1, C1 |

### Epic E — Terrain and logistics
| AP | Title | Size | Done when |
|---|---|---|---|
| E1 | Sparse terrain edits (`Dig`) in `cc_core` + sim + protocol event | M | deterministic; first person and units follow the new ground → — |
| E2 | Client: re-mesh only touched planet chunks | M | dig visible within one frame, no full planet rebuild → E1 |
| E3 | Cargo transport between planets (cargo ship, load/unload) | M | goods move planet → planet (only if D1 = per planet) → B2 |

### Epic F — Docs so every Claude can add content
| AP | Title | Size | Done when |
|---|---|---|---|
| F1 | `docs/CONTENT.md`: how to add an item / building / unit / recipe, all components with examples | S | written alongside A1–A4, updated by every later AP |
| F2 | Link from `CLAUDE.md` + repo skill `.claude/skills/add-content/SKILL.md` | S | a fresh Claude adds a new item from the guide alone (test it) |
| F3 | Content lint test: every component used at least once, no orphan models / recipes | S | `cargo test` fails on broken content |

### Epic O — Optimization
Every O-package reports **before / after numbers from O1**; no "should be faster" claims.

| AP | Title | Size | Done when |
|---|---|---|---|
| O1 | Benchmark harness: headless 8-bot match, tick time p50/p99, snapshot bytes/s, client fps (`CC_FPS=1`) | S | one command prints the numbers; baseline stored |
| O2 | Spatial index per planet + space (sphere grid) for targeting, auras, sensors | M | today `auras()` checks every source against every entity each tick (O(n·m)); grid → neighbours only |
| O3 | Snapshot deltas + interest: send only changed entities; inventories only to their owner and only when changed (version counter) | L | bytes/s drop measured; inventories must not bloat snapshots |
| O4 | Data layout: `u16` kinds, sorted small vecs for inventories, precomputed per-player stats (exists) | S | part of B1; benchmark in tests |
| O5 | Slow systems at low rate: energy balance, storage, crafting at 2–5 Hz instead of every tick | S | tick time drop measured |
| O6 | Client: GPU instancing for repeated models, async chunk re-mesh (E2), LOD for far buildings | M | fps at 8 players measured |

## 8. Suggested order

```
Sprint N:    0.1 · 0.2/O1 · A1 · A2 · B1 · F1            (foundation, nothing visible breaks)
Sprint N+1:  A3 · B2 · B3 · B4 · B6 · C1 · O2           (inventories live, energy)
Sprint N+2:  A4 · C2 · D1 · D2 · E1 · E2 · O3 · O5       (crafting, drill digs)
Sprint N+3:  D3 · D4 · D5 · E3 · C3 · F2 · F3 · O6       (placeables, vehicles, transport)
```

Parallel tracks for the team after A2 + B1: energy (C), terrain (E1/E2), docs (F), optimization (O)
do not block each other.
