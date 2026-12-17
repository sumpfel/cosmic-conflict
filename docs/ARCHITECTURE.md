# Cosmic Conflict — Architecture

The structure follows the owner's MMM project (`sumpfel/MMM` + `sumpfel/MMM-backend`), merged
into one Cargo workspace.

## Crates

| Crate | Depends on | Purpose |
|---|---|---|
| `cc_core` | serde, ron, libm, glam | Resources, content database (`data/*.ron`, embedded with `include_str!`, validated, FNV-1a hash), research tree + effective stats (`research.rs`), combat rules (`CombatRules::hit`), match settings, **star-system generation** (`system.rs`), sphere geometry (`geo.rs`), deterministic RNG + 3D noise (`rng.rs`). No engine. |
| `cc_protocol` | cc_core, postcard | `ClientMsg` / `ServerMsg`, `GameCommand`, `Snapshot`; TCP transport with `[u32 len][postcard]` frames and a thread per direction (taken from MMM). |
| `cc_sim` | cc_core, cc_protocol | The authoritative simulation. |
| `cc_bot` | core, protocol, sim | Computer opponents: decide from the `Sim` state, act through `Sim::command`. Example `arena` (bots against bots, headless). |
| `cc_server` | core, protocol, sim, bot | Lobby (humans + bots) + match lifecycle, LAN discovery responder. Library (the client embeds it for Skirmish / Host) and binary `cc-server`. |
| `cosmic-conflict` (`crates/game`) | bevy 0.20, bevy_egui 0.43, all of the above | Rendering, UI, input, the client-side mirror of the match. |

## Networking

- **Server-authoritative**, 20 Hz ticks (`TICK_RATE`). Clients only send intents; `Sim::command`
  validates ownership, costs, requirements and placement.
- A full `Snapshot` (players with their finished research, units and buildings with shields,
  lab research queues, changed deposits, shots) goes to everyone every 2 ticks (10 Hz).
  Per-player messages (`Notice`) go only to that player. No fog of war yet.
- `PROTOCOL_VERSION` 2: `GameCommand::Research { building, tech }` / `CancelResearch`,
  `MAX_RESEARCH_QUEUE`.
- `PROTOCOL_VERSION` 3: first person — `EnterFirstPerson { planet }`, `LeaveFirstPerson`,
  `AvatarMove { dir }` (client-moved avatar, the server limits each step to
  `cc_sim::AVATAR_STEP_SECS` of sprinting), `PlayerSnap::avatar`.
- `PROTOCOL_VERSION` 4: personal ship — `Board`, `Disembark`, `ShipMove { pos }`,
  `PlayerSnap::{ship, piloting}`; landing pads from `StarSystem::landing_pad`.
- `PROTOCOL_VERSION` 5: `LobbyPlayer::bot` / `MatchPlayer::bot` (`BotConfig { difficulty,
  style }`), `LobbyCmd::Bots(Vec<BotConfig>)` (host; reconciled by position, bots sorted by id,
  `Kick` removes a bot), `SystemSize::Huge`.
- **LAN discovery** (`cc_protocol::discovery`): the client broadcasts `CCQUERY3` to UDP
  `DISCOVERY_PORT` (47901) every 1.5 s while the join screen is open (and to 127.0.0.1); a server
  with `ServerConfig::lan` answers `CCREPLY3` + postcard `ServerInfo` (name, TCP port, host, humans,
  bots, seats, size, in match, protocol, content hash). Only one server per machine can own the
  port; others are still reachable by address.
- The star system is generated from the seed on server and clients; `MapReady { map_hash }`
  checks they agree. `PROTOCOL_VERSION` and the content hash are checked on `Hello`.
- Lifecycle: `Lobby → Loading → Running → GameOver → Lobby`.

## Positions on globes

- A planet is a centre + radius. Anything on its surface is a **unit direction** from the centre
  (`Loc::Ground { planet, dir }`); ships use world positions (`Loc::Space { pos }`).
- Ground units move with `geo::step_towards` (great circle, angle = metres / radius). Ships fly
  straight and are pushed out of planet and sun spheres (`Sim::move_towards`).
- The simulation uses the base sphere; the terrain relief (`Planet::height`, 3D noise sampled on
  the unit sphere) is cosmetic and identical on every client, so units and buildings stand on the
  drawn ground.
- Determinism rules for `cc_core::system` / `rng`: only `+ - * /`, `sqrt`, `floor` and `libm`
  (never `f32::sin` etc.), own RNG and noise.

## Simulation (`cc_sim`)

`Sim::step()`: economy (income, extraction, population) → training (housing check) → research
(lab queues) → detection (who can target which stealthed unit) → units (orders: Idle with
auto-targeting, Move, Attack, Build, Found) → building weapons → separation (ground units along
the surface, ships in space) → hits (shields, then hull) → recovery (shield recharge, auras,
self-repair, stealth timers) → deaths → defeat/victory (2 Hz).

Entities live in `BTreeMap`s (deterministic order). Tests in `crates/cc_sim/src/tests.rs` cover
walking around a globe, mining on the far side, placement, training/housing, colonising,
flying around planets, combat and victory, research (unlocks, prerequisites, queue, refunds,
upgrades), armour vs. bunkers, shields and ion damage, splash, stealth and detection, repair
auras and the sensor API.

### Research, stats and combat

- `data/research.ron` → `TechDef { field, tier, cost, time, requires, effects }`; units and
  buildings list the techs they need in `tech`. Validation: prerequisites come from lower tiers
  (no cycles), effects must match some unit or building (tests), weapon filters only on weapon
  stats.
- **Every number the simulation uses comes from `research::Stats`** — the player's effective
  `UnitStats` / `BuildingStats` per kind (`(base + Σ add) × Π mul` over the finished techs whose
  effect tags match). `Sim` keeps one `Arc<Stats>` per player and rebuilds it in
  `complete_research`; the client builds the same from `PlayerSnap::techs` (`ClientWorld::stats_of`).
  Implicit tags: units get `unit` + `ground`/`ship`, buildings get `building`.
- `data/combat.ron` → `CombatRules`: multipliers per damage kind vs armour class and shields,
  `min_damage`, `shield_delay`, `splash_damage`, `reveal_time`. `CombatRules::hit` is the single
  damage formula (unit-tested in `cc_core`). Hits are collected during the step (`Hit { target,
  damage, kind }`, splash adds more) and applied after movement.
- Auras (`Aura { radius, shield, shield_regen, repair }`) on units / finished buildings affect the
  owner's buildings and units on the same planet; the strongest value per component counts.

### Sensors for fog of war (interface for the fog-of-war work)

- `Sensors { sight, radar, seismic, deep, detect }` on every unit and building (data), scaled by
  research. Intended meaning: see GAME_DESIGN.md §6. Only `detect` is used by the simulation so
  far (stealth targeting); hiding things from clients is the fog-of-war feature.
- `Sim::sensors_of(id) -> Option<(owner, world_pos, Sensors)>`: effective ranges (buildings under
  construction only have half their sight). `Sim::targetable_by(id, player)`: false for a
  stealthed enemy unit no detector of `player` sees (and that has not fired in the last 2 s).
- Ranges are straight-line distances in metres (home planet radius 60 m: radar 80 covers ~45 %
  of the globe, seismic 100 ~70 %); the client draws them as rings on the surface for selected
  own things (`input::draw_overlays`).
- Snapshots still go to everyone; enemy cloaked units are therefore drawn by clients until the
  server filters per player.

## Computer opponents (`cc_bot`)

- `Bot::new(&sim, player, BotConfig, seed)`, `Bot::tick(&mut sim)` before every `Sim::step` (the
  server keeps the bots in `Phase::Loading/Running`). `cc_bot::resolve` turns `BotStyle::Random`
  into a concrete style (seeded); the server resolves before `StartGame`, so clients see it.
- `Profile` (per difficulty): decision intervals (economy 0.5–3 s, army 0.4–2.5 s), drones per
  planet, construction sites, labs, building factor, first attack, attack ratio, expansions,
  invasions, gather / focus fire / retreat / adapt, army cap, misjudgement. Insane = Brutal +
  `PlayerInit::bonus` 1.5 (income and mining in `Sim::economy`).
- `plan.rs` (per style): building rules (`kind, role Home|Colony|Beachhead, count, after s,
  min income`), research order (the rest follows, lowest tier first), ground and fleet mix
  (population shares). Unknown ids are skipped; a test checks all ids exist.
- Each decision builds a `View` (own units by role, own buildings, bases with their role, enemies
  with fighting values √(dps × toughness) against ground and space, shield-dome bonus) and spends
  a `Wallet` with holds: builders on unbuilt sites → army if threatened → housing → drones →
  extractors (the resource furthest below `income_mix`, near an idle drone) → plan buildings (+
  anti-air / detectors when needed, more defences / labs / yards when rich) → colony ships
  (expansion to the richest safe neutral planet, invasion site with ≥ 60 m to armed enemy
  things) → research (urgent answers first) → army (mix deficit, adapted; strength per
  population once housed out; 4 housing kept free).
- Military: per planet the ground army defends (enemies near own buildings), attacks enemy
  buildings on the same planet when `attack_ratio` stronger (beachheads always), else rallies;
  the fleet defends every base, otherwise `Home → Gather (150 m off the target) → Attack` on the
  enemy planet with the best value / defence ratio, retreats below half the local strength; a
  maxed-out army lowers its ratio after 75 s. `engage` scores targets by worth, danger, distance
  and wounds, focus fire shares targets up to ~4 s of damage.
- Arena (`cargo run --release -p cc_bot --example arena -- --minutes 40 --seed 7 --size medium
  brutal:balanced normal:rusher …`): 30 game minutes take ~3 s. Typical: Brutal beats Normal in
  ~18 min, Easy in ~13; Insane beats Brutal; equal strong bots can stall once every planet is
  mined out.

## Client (`crates/game/src`)

| Module | Role |
|---|---|
| `main.rs` | app, states `Menu → Loading → InGame`, `MenuScreen` (Main, Skirmish, Host, Join, Lobby), resources |
| `net.rs` | connection thread, message pump, embedded server (`HostedServer`: skirmish auto-start, bots sent after joining so the host keeps seat 0 and its colour), `LanBrowser` (discovery), `lan_address`, `CC_AUTOSTART` |
| `settings.rs` | persisted settings (RON in the OS config dir): name, address, recent addresses, colour, volume, camera speed, `Graphics` (preset + options), `HostSetup` (last match setup and bots) |
| `audio.rs` | sound effects and voice clips through the `Sound` resource (`ui` sounds, positional `at`, `voice`); effects are synthesised by `tools/synth_sounds.py` |
| `game/assistant.rs` | ARIA: finds events by diffing snapshots in `apply_snapshots`, queues `Call`s (priority, cooldown), plays sound + voice clip, subtitle drawn by `hud::assistant_ui`; `--voice-lines <lang>` lists all calls for `tools/make_voice.py` |
| `ui/menu.rs` | every screen has the navigation bar (logo, crumbs, version) and a page head (label, display title, lead); pages scroll and fall back to one column below ~980 pt width (`page`, `page_area`, `two_columns`, `page_foot`); main menu (title over the globe with a left shade, numbered rows, readout bar with name, colour swatches and controls), setup screen for skirmish / host (numbered sections: system settings as segmented choices with a die each, opponents list, network), join screen (LAN table, direct connect, recent), lobby (players + editable bots, colours, chat; right panel: system settings or the arcade), loading screen with the players |
| `ui/arcade.rs` | lobby minigames (Snake, Meteors, Breaker): game logic as plain state machines on a 28 × 16 unit board with an own xorshift RNG (unit-tested), `arcade_ui` draws the board with the painter, reads keys only while the board has the egui focus (focus lock filter for the arrows; losing focus pauses), keeps the best scores (`Settings::arcade_best`) and returns a chat line when a score is shared |
| `ui/mod.rs` | applies the theme once (the UI systems wait one frame, egui binds new fonts only at the next pass), `apply_ui_scale`: egui zoom = min(window height / 900, width / 1100) clamped to 1–2.4, × the player's "Interface size" (`Settings::ui_scale`, 75–200 %); keyboard zoom off; resource and player colours |
| `ui/preview.rs` | top-down map of the system the settings generate (cached), drawn as a figure with crop marks and a caption; home worlds in player colours |
| `ui/theme.rs` | the look of the website (`website/css/style.css`): colour tokens (ink, lines, paper, dim, faint, one signal orange), square corners, hairlines, no shadows; fonts embedded from `assets/fonts` (Archivo variable font as regular / semibold / bold / wide display via `FontTweak::coords`, IBM Plex Mono for labels); widgets shared by menu and HUD: section heads, primary / secondary buttons, menu rows, nav links, segmented choices, mode cells, swatches, die, ×, tags, key caps, stat bars, progress cells, build tiles, text fields with a focus line, readout cells, crop marks, shades |
| `ui/settings_window.rs` |
| `ui/hud.rs` | top bar as a readout (stock + income per resource, population) with nav links (Commander, Research, Menu; active ones underlined), camera strip under it (location, Free cam / System / Home), selection panel with crop marks (head, hull / shield bars, stats table, build / train / research tiles with prices, queues), research tree window (tiers × numbered field lanes, prerequisite paths, square nodes coloured by state), notices on the right under the camera strip (coloured edge by kind), first-person and ship panels, planet labels (only your own presence; positions divided by the egui zoom), in-game menu and end screen as menu rows. No planet list: who holds which planet is hidden information |
| `game/scene.rs` | camera (HDR, TonyMcMapface, `BASE_EV100`), sun (surface + corona shader), point light and directional shadow light, menu backdrop |
| `game/sky.rs` | deep-space sky on a sphere following the camera: galaxy + nebulae baked once into a 6 × 512² RGBA16F cube map on threads (Rust port of the shader noise), stars and distant galaxies per pixel in `sky.wesl` |
| `game/planet_mesh.rs` | displaced icosphere (40–79 subdivisions by setting) with biome vertex colours; UV0 = (cavity, sea mask) |
| `game/planet_render.rs` | planet / atmosphere / sun materials and their per-planet parameters, planet spawning, the sun light rig (point ↔ directional shadow light, cascades), applying the graphics settings (MSAA / FXAA, bloom, shadow map, depth prepass), eye adaptation (`adapt_exposure`) |
| `game/models.rs` | `Models`: parts (mesh + one material or one per player colour) per model key; primitive fallbacks built at start-up |
| `game/model_assets.rs` | loads the Blender GLBs + baked AO maps, decodes/mip-maps the CC0 textures on a thread, builds slot materials from `models/materials.ron`, swaps them into `Models` (`ready`) |
| `game/world.rs` | `ClientWorld`: applies snapshots, effective stats per player, spawns/despawns visuals, interpolates movement |
| `game/loading.rs` | regenerates the system on a background thread, spawns planets and deposits, sends the hash |
| `game/camera.rs` | planet view pivoting on a surface point (heading + tilt, parallel-transport panning, stays out of terrain and buildings), system view around the sun, free-flying camera (right / middle drag look with the cursor held, inertia, levels to a planet only close to it), `go_to_planet` for clicks on planets; eased mode switches |
| `game/first_person.rs` | first-person mode: waits for the server's avatar, cursor lock, mouse look, walking on the sphere, jumping, climbing (one slope rule over terrain + building boxes from the GLB bounds), gravity ∝ planet radius, position reports, back to the planet view on Esc / death; disables `orbit_camera` and `handle_input` while walking |
| `game/input.rs` | picking (screen-space, occluded by planets), selection, orders (free camera: on right release without a drag), placement ghost, planet under the cursor (`planet_under_cursor`: globe, ≥ 22 px disc or label) → click flies there, overlays (health and shield bars, sensor range rings, hovered planet ring) |
| `game/effects.rs` | tracers per damage kind (kinetic streaks, laser beams, ion arcs, plasma bolts; explosive / plasma impacts), explosions, order pings |

Bevy notes: `Sphere::mesh().ico(n)` subdivides each edge **linearly** (n ≤ 79); systems may have
at most 16 parameters (group them in tuples); `egui::TopBottomPanel` no longer exists in egui
0.36 (use an `Area`).

### Planet rendering (`game/planet_render.rs`, `assets/shaders/*.wesl`)

- Shaders are **WESL** (Bevy 0.20): `import bevy_pbr::render::...`, the material group is
  `@group(constants::MATERIAL_BIND_GROUP)`, `@if(DEF)` for shader defs, `super::planet_common`
  for the shared module (noise with analytic derivatives, ray / sphere, the cloud field).
- `PlanetParams` (12 × vec4, Rust and WGSL must match) per planet: centre + radius, rotation,
  relief / sea height / sea kind, sun direction + illuminance, shadow mix, atmosphere tint /
  density / top / scale height / haze, rock colour, cloud colour / coverage / height / opacity,
  quality (surface level, view and light steps, cloud octaves), view (air density along view
  rays: thinned close to the ground so close-ups are not drowned in haze). `base_params` fills the static
  part from the biome; `update_planet_materials` writes the rest every frame (only uploads when
  something changed noticeably).
- **Lighting split**: planet surfaces, atmospheres and clouds light themselves from the sun at
  the origin (correct for every planet at once). Units / buildings / ships use Bevy lights:
  `SunRig` cross-fades the point light (no shadows) and the `SunShadowLight` directional light
  (sun → focused planet, cascades fitted from the camera to past the horizon) by camera
  distance; both give `FOCUS_LUX` there. The planet shader samples the same shadow map
  (`fetch_directional_shadow`) on the focused planet.
- **Atmosphere shell**: a sphere 1 % larger than the air, `cull_mode: None`; the shader keeps
  front faces from outside and back faces from inside, marches from the camera to the ground /
  scene depth (`DepthPrepass` on the camera while the atmosphere or clouds are on) and writes
  premultiplied colour (alpha = cloud cover and extinction).
- **Eye adaptation** (`adapt_exposure`): `exposure_boost(mu, altitude, radius)` opens the
  camera exposure by up to 2 stops when the camera is close (< ~2 R) to a planet and looks at
  ground with a low sun or none (twilight, night), +¼ stop on sunlit ground; eased over ~0.4 s.
  Planet and atmosphere shaders multiply by `view.exposure`, so everything follows.
- Things that must not cast sun shadows: everything near the sun (corona, sky sphere),
  atmosphere shells. `AlphaMode::Add` shaders must return alpha 0 (premultiplied blending).

## 3D asset pipeline (Blender + Python)

```bash
python3 tools/fetch_textures.py                       # CC0 texture sets -> crates/game/assets/textures (+ CREDITS.md)
blender -b --python tools/blender/build_models.py     # all 40 models -> crates/game/assets/models (~2.5 min, CPU)
blender -b --python tools/blender/build_models.py -- tank fighter               # some
blender -b --python tools/blender/build_models.py -- --preview /tmp/m.png tank  # + Cycles contact sheet
blender -b --python tools/blender/build_models.py -- --variants 6 --seed 3 --out /tmp/v --preview /tmp/v.png fighter
blender -b --python tools/blender/preview.py -- /tmp/all.png crates/game/assets/models --ships fighter,bomber,colony_ship
```

- **Arsenal generators** (`tools/blender/models_arsenal.py`, merged into `MODELS`): the 23
  research-tree models — Lancer, Scout Rover, Siege Mortar, Sentinel, Mender, Wraith
  Infiltrator, Juggernaut, Recon Probe, Missile Frigate, Ion Disruptor, Surveyor, Battlecruiser,
  Research Lab, Robotics Bay, Laser Turret, Missile Battery, Bunker, Plasma Cannon, Shield
  Generator, Radar Station, Seismic Sensor, Deep-Space Array, Gravimetric Beacon. Extra slots for
  them: `Plasma`, `Laser`, `Ion` (emissive) and `Shield` (additive dome).
- **Generators** (`tools/blender/build_models.py`): one function per model key (the `model` names
  in `data/*.ron`, deposits are `deposit_<resource>`), all randomness from a seeded RNG
  (`zlib.crc32(key)`), so the game's files are reproducible (AO maps bit-identical, a few UV
  floats differ in the last bits); `--variants` shows what a generator can vary. Never hand-edit a GLB.
- **Kit** (`tools/blender/cc_kit.py`): bmesh primitives in **Blender coordinates — x right, y
  forward (nose / front door), z up** — box (taper, slope, wedge), beam, lathe, cylinder, sphere,
  torus, loft (superellipse fuselages), plate (extruded outlines: wings, fins), tube, noise
  rocks, lattice towers, crystals, greebles, vents, bolts; `sym()` mirrors, `around(n)` repeats.
  UVs are per loop in metres and scaled to each texture's physical size (`meta.json`).
  The glTF exporter turns this into y-up with the nose at −Z = the game's forward. Origin: ground
  contact (ground units, buildings, deposits; foundations go 0.3 m below) or centre (ships).
- **Finish** (`Model.finish`): angle-limited bevel (40°, 2 segments) + weighted normals on hard
  surfaces → join → second UV map (smart project) → **Cycles AO bake** (with a ground plane for
  things on a planet) → `<key>_ao.png` (8-bit grey) → split by material → `<key>_<Slot>` meshes →
  GLB (placeholder materials, no textures, no tangents).
- **Slots** (`cc_kit.MATERIALS`, written to `models/materials.ron`): the contract between Blender
  and the game. `Team` = player colour tint, `Glow` = player colour light; `Window`/`Light`/
  `Engine`/`Crystal`/`Gas` emit; `Haze` is additive. Add a slot there, never in Rust.
- **Client** (`game/model_assets.rs`): textures are decoded to `CC_TEXTURE_SIZE` (default 512)
  with CPU mip chains (sRGB-correct albedo, renormalised normals), AO as R8 on `UvChannel::Uv1`,
  tangents generated at load. `poll_loading` waits for `Models::ready`; missing GLBs keep the
  primitive model. `model_assets::tests` checks that every model key has a GLB, an AO map and
  known slots, and that every texture set is complete.
- **Credits**: every downloaded asset is listed with author, licence and link in
  `assets/textures/CREDITS.md` (written from the APIs by `fetch_textures.py`); only CC0 sources.

## Development helpers

```bash
cargo run                                          # play
CC_AUTOSTART=1 cargo run                           # host on port 47999 and start a match at once
CC_AUTOSTART=1 CC_AUTOPLAY=1 cargo run             # ... and build extractors, a habitat, train drones
CC_AUTOSTART=lobby cargo run                       # host and stay in the lobby
CC_AUTOSTART=1 CC_BOTS=3 CC_BOT=brutal:rusher      # ... with computer opponents
CC_MENU=skirmish|host|join                         # open that menu screen
CC_SKIRMISH=1                                      # start the saved skirmish setup at once
CC_SEED=5 CC_SIZE=small|large|huge CC_START=high   # match settings for CC_AUTOSTART
CC_SYSTEM_VIEW=1 CC_CAM_DIST=1500                  # start in system view / at that camera distance
CC_CAM_TILT=72 CC_CAM_HEADING=35                   # planet view tilt / heading in degrees (0 = top view)
CC_SHOWCASE=1                                      # server: all research + one of every unit / building at the start
CC_SHOWCASE=research CC_SELECT=research_lab        # only tier 1 researched, research tree open, lab selected
CC_SHOWCASE=battle CC_BOTS=1                       # ... showcase + the 2nd player's army lands next to my base (fight at once)
CC_SELECT=radar_station                            # select my first unit / building of that id (rings, stats)
CC_SCREENSHOT=/tmp/x.png CC_SCREENSHOT_AFTER=10    # screenshot and quit
CC_NO_HUD=1                                        # hide the in-game HUD and planet labels (clean screenshots)
CC_WINDOW_SCALE=1 CC_MUTE=1 XDG_CONFIG_HOME=/tmp/cfg   # cheap, silent test runs with their own settings
CC_GRAPHICS=low|medium|high|ultra                  # graphics preset for this run (overrides settings.ron)
CC_SETTINGS=1                                      # open the settings window at start
CC_FOCUS=2                                         # start the planet view at planet id 2 instead of home
CC_FPS=1                                           # log the frame rate every 2 s (asks for no vsync)
CC_FIRST_PERSON=1                                  # step out into first person as soon as the match runs
cargo run -p cc_server -- --port 47900             # dedicated server (--name, --bots N, --difficulty D, --no-lan)
cargo run --release -p cc_bot --example arena -- hard:turtle brutal:armada   # bots against bots
```

Run the client through `cargo run` (the `dev` feature links Bevy dynamically; the binary alone
does not find `libbevy_dylib`). Crashes are written to `crash.log` in the settings folder.
