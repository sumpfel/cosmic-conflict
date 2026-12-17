# Cosmic Conflict — Status & Roadmap

_Last updated: 2026-12-17 (session 3h: translated names, new sounds, the assistant ARIA)._

## Session 1 (2026-11-09) — foundation modelled on MMM

- Workspace like MMM: `cc_core`, `cc_protocol`, `cc_sim`, `cc_server`, client `cosmic-conflict`.
  MMM's TCP transport, deterministic RNG, server lifecycle and client networking were reused.
- **Star system:** sun, one home globe per player, symmetric neutral planets (3 sizes),
  deposits over the whole surface of every planet, 7 biomes with terrain relief and seas.
- **Simulation:** ground units on globes (great circles), ships in space (around planets and the
  sun, low orbit over planets), extractors on deposits, income, housing, training queues,
  construction with several builders, colony ships founding outposts, weapons with ground/space
  targeting, auto-targeting, defeat/victory, surrender.
- **Client:** home screen with a lit globe, host/join, lobby (colours, system settings, seed,
  chat, ready), loading on a background thread, space scene (star field, sun with bloom, globes
  with atmospheres), orbit camera, planet list and labels, selection (click, box, double click),
  right-click orders, building placement with a green/red ghost, build/train panels, notices,
  tracers and explosions, end screen. Sounds reused from MMM (CC0 + MMM's own).
- Tests: 24 (generation determinism / fairness / no overlaps, sphere geometry, content
  validation, simulation scenarios, a full match over TCP).

## Session 2 (2026-11-16) — procedural Blender models with CC0 photo materials

- **Pipeline** (see ARCHITECTURE.md → 3D asset pipeline): `tools/fetch_textures.py` downloads 14
  CC0 PBR texture sets (Poly Haven, ambientCG) and writes the credits from the APIs;
  `tools/blender/build_models.py` + `cc_kit.py` generate all 17 models (7 units, 7 buildings,
  3 deposits) from seeded Python in ~1 min: bevels, weighted normals, greebles, panels, vents,
  noise rocks, prism crystals, Cycles-baked AO, one mesh per material slot. `preview.py`
  renders Cycles contact sheets (`docs/models_preview.jpg`).
- **Client:** `game/model_assets.rs` loads the GLBs, decodes + mip-maps the textures on a thread
  (Bevy `jpeg` feature), AO on the second UV channel, team-coloured slots per player; the
  primitive models remain the fallback. Loading waits for the models. 2 new tests.
- Models: hover tank, ducted-fan drone, power-armour trooper, reverse-joint flak walker, fighter,
  bomber, colony ship (habitat ring, cargo pods, radiators); octagonal command centre with
  control tower, landed outpost module, derrick extractor, geodesic habitat, saw-tooth factory,
  gantry shipyard with launch ring, twin-gun turret; iron-ore boulders, crystal cluster, gas vent.
- Notes / ideas: the sun has no shadows yet (a directional shadow light aimed from the sun at
  the focused planet would add a lot of realism); turret heads and walker legs are static (the
  generators could export pivot nodes like MMM's horse); unique per-model texture bakes (edge
  wear, grime, decals) would be the next realism step.

### Session 2b (2026-11-16) — tilted planet camera + free camera

- The planet view no longer looks straight down at the globe's centre: it pivots around a point
  on the surface, leans ~50° towards the horizon by default and can be turned (Q / E, middle
  drag) and tilted from top view to almost ground level (middle drag, Ctrl + wheel, T presets).
  Zooming out to the whole globe straightens the view again; the system view is unchanged.
- WASD pans relative to the screen (parallel transport over the sphere); Shift + middle drag
  drags the ground. **Q / E now turn instead of zoom** (zoom: wheel, PageUp / PageDown).
- Free camera (C): fly anywhere, horizon levelled to the nearest planet, speed scales with the
  altitude, cannot enter planets or the sun; C returns to the planet view of whatever it looks
  at, without a jump. Mode switches and F (focus selection) are eased.
- The camera stays outside the terrain and outside a rough ellipsoid around every building.
- 5 camera tests (pan round trip, pan direction, tilt / no roll, free ↔ planet round trip).
- Ideas: persist the preferred tilt in `settings.ron`; edge scrolling; building heights from the
  model bounds instead of the footprint estimate.

### Session 2c (2026-11-16) — research tree, arsenal, combat model, sensors

- **Research** (`data/research.ron`, `cc_core::research`): 38 techs in 7 fields, tiers 1–4,
  researched in Research Labs (queue of 5 per lab, parallel labs, prerequisites may be queued
  earlier in the same lab, refunds). Techs unlock units / buildings and change stats through
  tag-matched effects; `research::Stats` gives the effective numbers, shared by simulation and
  client. Protocol v2 (`Research` / `CancelResearch`, techs, shields and lab queues in snapshots).
- **Combat model** (`data/combat.ron`): 5 damage kinds × 4 armour classes, flat armour with a 20 %
  floor, regenerating shields (ion tears them down), splash, shield and repair auras,
  self-repair research.
- **Arsenal**: 12 new units (Lancer, Scout Rover, Siege Mortar; robots Sentinel, Mender, Wraith
  Infiltrator, Juggernaut; ships Recon Probe, Missile Frigate, Ion Disruptor, Surveyor,
  Battlecruiser) and 11 new buildings (Research Lab, Robotics Bay; defences Laser Turret,
  Missile Battery, Bunker, Plasma Cannon, Shield Generator; sensors Radar Station, Seismic
  Sensor, Deep-Space Array, Gravimetric Beacon) — 23 Blender generators in
  `tools/blender/models_arsenal.py`, 4 new emissive / dome slots.
- **Sensors for the fog-of-war work** (done by a teammate): sight / radar / seismic / deep-space
  / detection ranges on everything, research upgrades, `Sim::sensors_of`, `Sim::targetable_by`.
  Stealth already matters in combat (only detected cloaked units can be targeted; firing
  reveals them for 2 s; cloaked units hold fire when idle).
- **Client**: research tree window (R) drawn as a graph — tiers left to right, a lane per field,
  curved prerequisite paths, hover highlights the whole path, click queues the tech in the best
  lab; lab panel with queue and quick-start buttons; build menu grouped by category with 🔒 and
  the missing tech / building; unit and building stats (armour class, shields, weapon kind,
  splash, sensors, auras, stealth); shield bars; sensor range rings on the globe for selected
  own things; tracers per damage kind. Dev helpers `CC_SHOWCASE` and `CC_SELECT`.
- Tests: 45 in the workspace (content: every tech does something, every effect matches,
  damage formula; research stats and prerequisites; simulation scenarios listed in
  ARCHITECTURE.md).
- Balance is a first guess: armour was rescaled to 0–5 after the first test showed troopers doing
  minimum damage to plain turrets. Needs play-testing (and bots).
- Ideas: carriers launching fighters, mines, a jammer that hides friendlies from radar, walls,
  orbital defence platforms, an Ion Cannon defence, research-dependent visuals (shield bubble
  flashes on hits, upgraded hull plates).

### Session 2d (2026-11-17) — realistic planet rendering, sun shadows, graphics settings

- **Planet surface shader** (`assets/shaders/planet.wesl`, own lighting from the true sun
  direction of every planet): detail noise and bump mapping in metres (octaves fade with the
  pixel size), rock with strata on steep slopes, exaggerated relief shading, baked cavity AO
  (mesh UV0), water with sun glint, scrolling waves, shore foam and sky reflection, frozen seas
  with cracks, drifting lava crust over a glowing melt, glowing acid, thin branching lava
  fissures on volcanic land, sunlight reddened near the terminator, blue sky light in shadows,
  cloud shadows, and the directional shadow map.
- **Sun shadows**: a directional light from the sun to the focused planet with cascades fitted
  to the visible part of the globe, cross-faded with the old point light (same illuminance, so
  only the shadows appear). Buildings, units, ships and mountains cast shadows; the planet's
  night side shadows its units. In system view the point light alone lights everything.
- **Atmosphere shell** (`atmosphere.wesl`) replaces the five halo spheres: ray-marched Rayleigh +
  Mie single scattering with the planet's shadow in the air, rays stopped at the scene depth
  (depth prepass), and a **cloud layer** composited inside it (domain-warped, eroded billows,
  drifting, lit with reddened sunlight, dark at night, thinning out as the camera comes down).
- **Sun**: boiling granulation, spots and limb darkening; a soft additive corona with streamers.
- **Graphics settings** (window from the main menu and the in-game menu, saved in
  `settings.ron`): presets Low / Medium / High (default) / Ultra and single options — planet
  surface, shadows (off, 1024–4096 px, 2–4 cascades), atmosphere steps, clouds, planet mesh
  resolution (next match), anti-aliasing (off / FXAA / MSAA 4x), bloom; plus volume and camera
  speed sliders (roadmap item 10). Measured on the dev GPU (shared, ~38 % busy before): Low and
  Medium add ~2 %, High ~10 %, Ultra ~20–55 % GPU load at 60 fps.
- Dev helpers: `CC_GRAPHICS=low|medium|high|ultra`, `CC_SETTINGS=1`, `CC_FOCUS=<planet id>`,
  `CC_FPS=1`. 5 new tests (settings compatibility / presets, planet layers, upload threshold,
  sea mask + cavity) — 50 in the workspace.
- Pitfalls found: Bevy draws `AlphaMode::Add` as premultiplied (an additive shader must output
  alpha 0); transparent shells around the sun must be `NotShadowCaster` (the shadow light starts
  in the sun); a material in the depth prepass hides everything behind it.
- Ideas: city lights on the night side around bases; eclipses are already physically there
  (other planets cast into the shadow map) but rare; triplanar CC0 rock textures for the
  closest zoom; a gas giant biome; quality auto-detection on first start.

### In-game chat (2026-11-16, teammate)

- **In-game text chat** (`ui/hud.rs`, `chat_ui`): bottom left. While closed the last 6 lines show
  for 10 s and fade, clicks pass through. **Enter** opens it with the full history and an input;
  Enter sends, Esc / click outside closes (the draft is kept). A click sounds on messages from
  others. Camera/order keys are blocked while typing (`egui_wants_keyboard_input`).
- No protocol change: the server already relayed `LobbyCmd::Chat` in every phase. `ChatLog` lines
  now carry an arrival time (`net::ChatLine`). `tcp_match` test checks chat during a match.
- Verified on Windows: `cargo test --workspace --no-default-features -j 2` green, tried in-game
  with two clients (host + join on 127.0.0.1).
- **Next:** proximity chat once first-person mode exists — `All` / `Nearby` channels, the server
  filters recipients by distance to the possessed unit (needs a protocol bump).

### First-person mode (2026-11-30, teammate) — SCRUM-45

- **HUD button "First person"** (top bar) → `GameCommand::EnterFirstPerson { planet }`: the
  server spawns the player's **Commander** (`data/units.ron`, `avatar: true`, trooper model, not
  trainable, no housing) next to an own command centre / outpost on the focused planet, else at
  home, and names it in `PlayerSnap::avatar`. Each entry spawns a fresh one at the base.
- **Controls** (`game/first_person.rs`): WASD walk, Shift sprint, mouse look (cursor locked),
  Space jump; **Esc** → `LeaveFirstPerson`, the avatar is removed and the planet view eases back
  to where it stood. **Dying** sends you back to command mode with a notice.
- **One ground rule**: walk up anything up to 45°; steeper ground in front (cliff, wall,
  building) is climbed at 3.5 m/s while you keep walking into it, then you step onto the top.
  Gravity points to the planet's centre and grows with its radius (smaller moons: higher
  jumps). Buildings are solid boxes from their GLB bounds (`model_box`).
- **Network**: the client moves the avatar and sends `AvatarMove { dir }` 10×/s; the server
  accepts at most 0.6 s of sprinting (+2 m) per message (no teleports). Avatars take no
  orders, are not pushed by separation, and are normal targets for enemy weapons.
  `PROTOCOL_VERSION` 3.
- Dev helper: `CC_FIRST_PERSON=1` steps out as soon as the match runs.
- Tests: `first_person_avatar_spawns_moves_and_dies`, `enemies_shoot_at_an_avatar` (sim),
  `AvatarMove` round trip (protocol), roof footprint (`first_person::tests`).
- Ideas: a sidearm for the Commander (shoot from first person), proximity chat (`Nearby`
  channel), fall damage, a third-person toggle, head bob / footstep sounds.

### Personal ship (2026-11-30, teammate)

- Every player starts with a **Skiff** (`personal_ship: true`, fighter model, not trainable)
  parked over a **landing pad** 20 m from the base (`StarSystem::landing_pad`: deterministic,
  on the first side without a deposit; buildings may not be placed on it, server + client).
  The client draws the pad (deck + ring in the player's colour) and walks / lands on it.
- In first person **E** next to the ship boards it (`Board`), **F** steps out once landed
  (`Disembark`, on any planet). **R** switches the flight mode:
  **Level** — hovers by itself, E up / Q down, WASD tilt and it drifts (thrust along the
  ship's up axis), mouse turns; **Race** — Q/E yaw, A/D roll, W/S pitch, wheel = throttle.
  Ticket said E for in/out *and* up — F was chosen for out (change in `first_person.rs`).
- Physics: every planet pulls with `g_surface · (R / d)²`; Race has more drag across the nose
  than along it; touching terrain / roofs / pads lands. Chase camera.
- Network: `ShipMove { pos }` 10×/s, limited like `AvatarMove`; shot down while flying →
  command mode; a destroyed ship is replaced on the pad when entering first person again.
  `PlayerSnap::{ship, piloting}`. `PROTOCOL_VERSION` 4.
- Test: `personal_ship_boards_flies_lands_and_is_lost`; client: gravity inverse-square test.
- Ideas: crash damage ∝ impact speed, ship weapons, engine sound, a cockpit view.

## Session 3 (2026-11-30) — computer opponents, new skirmish / host / join menus

- **`cc_bot`**: computer opponents with five difficulties (Easy, Normal, Hard, Brutal, Insane =
  Brutal + 50 % income) and five styles (Balanced, Rusher, Turtle, Armada, Expander) + Random.
  They use everything: drones and extractors on every planet they hold (the scarcest resource
  first), housing ahead of need, production / research / defence / sensor buildings from the
  style's plan, the whole research tree (answers to stealth, fleets and shields first), colony
  ships to the richest safe neutral planets, **invasions** (outpost far from the enemy base on
  its planet → factory → ground army), an army mix that counters the enemy, ground defence and
  attacks per planet, a fleet that defends, picks the softest valuable target, gathers, focuses
  fire and retreats. Arena results: Brutal beats Normal in ~18 min, Easy in ~13; Insane beats
  Brutal; Hard beats Normal; 4-player FFA works.
- **Server**: bots in the lobby (`LobbyCmd::Bots`, names, colours, kick removes), a joining human
  takes a bot's seat in a full lobby, bots tick before every step, LAN discovery responder,
  `cc-server --bots N --difficulty D --no-lan`. Protocol v5 (v3 before merging with first person / personal ship). `SystemSize::Huge` (4 neutral planets
  per player), `PlayerInit::bonus`.
- **Client menus** redone: main menu cards (name, colour), **Skirmish** (local server, starts at
  once) and **Host** setup screens with a live system preview map, size / seats / resources /
  start stock / seed each with 🎲, "Surprise me", opponents list (difficulty + style per bot, 🎲
  per bot, "Random opponents" = random count / difficulty / style, set all), network panel (game
  name, port, LAN visibility, the address friends type); **Join** with an automatic LAN game list
  (players, bots, size, status, ping), direct connect and recent addresses; **Lobby** with the
  same controls for the host, editable bots, ready state, copyable join address; loading screen
  lists the players with bot levels. The setup is remembered in `settings.ron`.
- **Bigger, resolution-independent interface**: the whole UI (menus and HUD) scales with the
  window (laid out for 1100 × 900 points; ~1.5× on a 1440p screen), bigger base fonts, an
  "Interface size" setting (75–200 %) in the settings window; menu pages scroll and stack into
  one column on narrow windows.
- Tests: 60 (UI zoom; bots build up, every style × difficulty plays, Brutal beats Easy, random style
  resolution, plan ids exist; lobby with bots over TCP incl. seat hand-over; LAN discovery;
  protocol round trips; settings).
- Known limits / ideas: once every deposit is mined out, two strong bots can stall (both fleets
  maxed behind defences) — ideas: ships that siege from outside turret range, deposit
  regeneration or metal-only late units; bots see everything (there is no fog of war yet — when
  it arrives, `Bot::view` must use the player's visibility); bots do not use probes, surveyors or
  infiltrator raids yet; teams / alliances (FFA only); a spectator mode to watch bots.

### Session 3b (2026-12-01) — free camera, planets by click, hidden ownership, sky, brightness

- **Free camera** (C or the new top-bar button) is no longer tied to a planet: right or middle
  drag looks around (cursor held meanwhile), out in space it turns freely (even over the top);
  only close to a planet does the horizon level to it. Flying accelerates and glides; Ctrl is
  slow, Shift fast. In the free camera a right **click** still gives orders (on release, when
  the mouse hardly moved).
- **Click a planet to go there**: in the system view, the free camera, or on another planet
  seen from the planet view, a left click on a globe (or within 22 px of a far one, or on its
  label) flies to its planet view (`OrbitCam::go_to_planet`); the planet under the cursor gets a
  breathing ring and "biome · click to go". Top bar: Free camera (C), System (Space), Home (H).
- **Ownership is hidden information**: the planet list (with everyone's colour dots) is gone;
  planet labels show only your own presence (your colour). Bugfix: labels and the box
  selection were drawn off by the UI zoom factor (since the scalable UI of session 3).
- **Sky** (`game/sky.rs`, `sky.wesl`): replaces the 9000 star quads — a Milky Way band with a
  warm core, star clouds and dark dust lanes, magenta / teal emission nebulae, distant spiral
  galaxies, three layers of anti-aliased, coloured, slightly twinkling stars (denser along the
  galaxy). The noise part is baked once into a cube map on 6 threads (~0.5 s at start-up); per
  pixel only stars remain (a first per-pixel version cost 5.5 ms/frame; baked: unmeasurable).
- **Planets no longer get darker when zooming in.** Measured causes: the bright clouds fade
  out near the ground while their shadows stayed, the near view looked through tens of metres
  of the densest air (teal haze), and twilight / night ground is dark. Fixes: cloud shadows fade
  with the clouds; view rays see thinner air close to the ground (`PlanetParams::view`); **eye
  adaptation** opens the exposure up to 2 stops when close to dim ground (`adapt_exposure`).
- Dev helpers: `CC_CAM_DIR=sun|night|x,y,z` (planet view pivot), `CC_FREE_CAM=x,y,z` +
  `CC_FREE_POS=x,y,z` (start in the free camera).
- Tests: 71 (+ half floats, cube map faces / seams, galaxy brightness, exposure boost, click
  to go from free / system view, free rotation in space vs. levelling near planets).
- Not done / ideas: enemy units and buildings are still visible everywhere (fog of war is the
  teammate's roadmap item 3 — until then ownership can be seen by flying there and looking);
  a lens flare / sun glare; a minimap that respects fog of war; cursor icon over planets.

### Session 3c (2026-12-14) — interface in the website's style

- The whole egui interface now looks like the project website (`website/css/style.css`, "technical
  data sheet"): near-black ink panels, warm paper text, hairlines instead of shadows, square
  corners, monospace capitals for labels and numbers, and one signal orange (player colour 7) for
  actions, the current choice and highlighted paths. The old cyan accent and rounded boxes are gone.
- **Fonts** as on the website, embedded: Archivo (one variable font used as regular, semibold,
  bold and the wide ExtraBold display cut for titles) and IBM Plex Mono — both SIL OFL 1.1, licence
  texts and `CREDITS.md` in `crates/game/assets/fonts`.
- `ui/theme.rs` holds the tokens and the shared widgets (see ARCHITECTURE.md).
- **Menus**: navigation bar with logo, crumbs and version on every screen; main menu with the big
  two-line title over the globe (left shade), numbered menu rows with arrows, a bottom readout with
  name, square colour swatches and key caps; setup / join / lobby pages with a page head, numbered
  sections, segmented choices with a die each, tags for state (you, host, ready, open, full), the
  orange "Start" call to action at the bottom right; loading screen with a sweeping progress line.
- **HUD**: the top bar is a readout (stock, income, population) with nav links (Commander,
  Research, Menu) underlined when active; camera buttons and the current location moved into a
  strip under the bar; notices moved to the right edge (they overlapped the selection panel);
  the selection panel has crop marks, hull / shield bars, a stats table and build / train /
  research **tiles** that carry their price; the research tree has square nodes (researched green,
  running / queued orange, available, locked) and numbered lanes; first-person and ship panels,
  box selection, planet labels, in-game menu and end screen restyled to match.
- Tests: 73 (+ the Archivo font is variable, every font family of the theme is bound).
- Ideas: the website's hatch pattern for empty states, a minimap in the same figure style, an
  Esc / F10 shortcut for the in-game menu, scaling the HUD panels down on narrow windows.

### Session 3d (2026-12-14) — website: real content, game screenshots, no external servers

- **Content**: all 9 pages of `website/` now carry real German text instead of placeholders, taken
  from GAME_DESIGN / STATUS / README: features, build-from-source download, controls and FAQ,
  concept and comparison, development figures / roadmap / devlog, combat numbers from
  `data/combat.ron`, hosting (ports 47900 TCP / 47901 UDP, `cc-server` options, troubleshooting),
  community and credits. Links point at the GitHub repo and its issues. Team names / photos,
  Impressum and Datenschutz are still open (marked in `website/README.md`).
- **Images**: 64 of 72 image slots are screenshots from the game (with the screenshot hook) or
  diagrams (crate architecture, network); `website/tools/make_images.py` crops / resizes them and
  documents the recipe for each shot. Only the team photos (and the optional logo) are missing.
- **Bug fix**: no slot image showed up in Chrome — `main.js` set `--bg-img: url("img/…")`, and a
  relative `url()` in a custom property resolves against the stylesheet (`css/img/…`). It now uses
  the absolute `img.src`.
- **Self-hosted**: fonts (`website/fonts`, WOFF2 subsets), Bootstrap, Bootstrap Icons (subset to
  the 15 icons used) and three.js (`website/vendor`, with licences) — no Google Fonts / CDN
  requests (privacy) and the site works offline, e.g. for a presentation.
- Lightbox for galleries and `data-zoomable` images (arrows, Esc, keyboard); the hero 3D model no
  longer covers the title.
- **Dev helpers** for screenshots: `CC_NO_HUD=1` hides the HUD and labels; `CC_SHOWCASE=battle`
  with a bot lands the bot's whole army next to my base (`Sim::dev_raid`) so a fight starts at once.
- Finding (not fixed): with a second player the home planet renders ~40 % darker than alone
  (units / buildings look unlit; clouds are not the cause). The ring radius grows with the player
  count (520 + 110 · players), so the sun's light / eye adaptation may be tuned for one distance —
  worth a look before 8-player matches.
- **Merged with main** (session 4 and the hyperspace intro): the intro (loading screen, jump,
  flash, decoding title, shake) now runs on the restyled home screen — title in the display cut,
  the numbered menu rows slide in with the light sweep. The eased hover of `ui::smooth` is built
  into every `theme` widget (`theme::fade`, `chosen_fade`: buttons, rows, tiles, segments,
  swatches); egui buttons and combo boxes go through `smooth` / `smooth_hover`. The planet type's
  pros and cons (`preview::planet_info`) show on the HUD's location readout.
  Then merged with the content foundation: the restyled HUD reads resources through
  `content.resources()` / `Amounts` (stock readout, price tiles) and hides `obsolete` entries.

## Session 4 (2026-12-14) — random solar systems with planet types by distance

- **Random planet count**: Small 1–2, Medium 2–3, Large 3–5, Huge 4–6 neutrals per player (still
  symmetric). They are spread in distance bands from close to the sun out to twice the home ring.
- **Type follows the orbit** (`Biome::for_distance`): lava / rock worlds near the sun, desert and
  toxic, temperate, ice, then **gas giants** and **ice giants** (bigger than homes, banded clouds
  with a storm, drifting bands in `planet.wesl`, `shape.w = 2`), some with **rings**
  (`planet_render::spawn_rings`, a tilted translucent annulus, cosmetic). Homes are all Terran.
- **Pros and cons** (`Biome::traits`, table in GAME_DESIGN.md §1): housing, extractor speed,
  construction speed, ground unit speed and the deposit mix per type; the simulation applies
  them. Terran is the baseline, so home balance is unchanged. Tooltips (lobby map, planet list)
  show the pros and cons. `PROTOCOL_VERSION` 6 (same seed, different system).
- Tests: `planet_types_follow_the_distance_from_the_sun` (core),
  `a_habitat_on_a_gas_giant_houses_fewer_than_at_home` (sim).
- Ideas: bots could weigh planet traits when picking colonies; a hazard on lava worlds (units
  standing in lava take damage); moons around giants.

## Content foundation (2026-12-14, backlog package 2)

- **Items** (`data/items.ron`, `cc_core::item`): metal, crystal, gas are rows; any item with
  `resource` works in `cost` / `income`, stock and top bar. The three-field `Cost` and
  `stock: [f32; 3]` are gone. Amounts are integer milli-units. `PROTOCOL_VERSION` 7.
- **Shared header** (`content::Def`) on units, buildings, items; `obsolete`, `icon` new.
  `start` replaces the hard-coded command centre and drone.
- **Inventory** (sorted vec) and `transfer()`; used by the player stock. Range and owner checks
  come with storages.
- Guide `docs/CONTENT.md`, skill `.claude/skills/add-content`.
- Open: deposit types are still the three of `cc_core::Res`; bot plans and the `CC_SHOWCASE`
  helper still name ids.

## Performance baseline (2026-12-14, ticket O1, with random solar systems)

`cargo run --release -p cc_bot --example bench` (options `--minutes`, `--seed`): 8 Brutal bots,
medium system, seed 7, 20 game minutes, peak 708 units / 1522 buildings. Compare before / after
on the same PC.

| Server work per tick (budget 50 ms) | p50 | p99 | max |
|---|---|---|---|
| whole tick | 3.31 ms | 11.57 ms | 38.95 ms |
| bots | 0.54 ms | 4.65 ms | 25.36 ms |
| simulation | 2.29 ms | 7.16 ms | 24.76 ms |
| snapshot + encode | 0.11 ms | 0.27 ms | 2.50 ms |

Snapshots: 472.2 KB/s per client (largest 81.3 KB), 3.8 MB/s server upload for 8 clients.
Network sends are not timed. Client FPS with 8 players: not measured yet.

## Session 3e (2026-12-15) — website main page (user story "Website Main page")

- **Logo**: `website/img/shared/logo.svg` — planet with a ring that passes behind and in front of
  it, in the site's paper / signal colours. Used in the navigation of all 9 pages, as the favicon
  and in the footer; it replaces the CSS stand-in planet (`.brand-mark`, now `.brand-logo`).
- **Start page**: new section "00 Wegweiser" under the key-data strip — four tiles (Download,
  Erklärung, Community, Team) with the menu's names, so visitors reach the subpages without the menu.
- **Footer template** (same on all pages): logo + short description + key facts (status,
  platform, licence), columns Spiel / Projekt and a Kontakt block (GitHub issues, Mitmachen →
  `community.html#mitmachen`, e-mail placeholder "folgt", school project). The e-mail and
  Impressum / Datenschutz are still to be filled in (`website/README.md`).
- **Responsive**: checked with headless Chromium at 320, 360, 390, 768, 820, 1024 and 1440 px; no page
  overflows sideways any more. Fixed along the way: the key-data strip was not centred on wide
  screens (`m-0` on a `.container`), the hero 3D view overlapped that strip on tablets (4:3 view
  taller than its stage), single-column grids now use `minmax(0, 1fr)` (subpage heads, `split`,
  `sec-head`, hangar), a flex figcaption with `<kbd>` keys, `g-5` rows wider than the container,
  team-card links that did not wrap, and long one-word headings ("Entwicklung",
  "Systemanforderungen.") on small phones.

### Session 3f (2026-12-17) — minigames in the lobby

- The lobby's right panel switches between **System** and **Arcade** (segments in its section
  head), so chat, players and the Ready / Start button stay in view while waiting.
- Three games (`ui/arcade.rs`), drawn with the egui painter in the website style and the
  player's colour: **Snake** (ore pellets in the resource colours worth 1 / 2 / 3, faster as it
  grows, walls and itself kill, may follow its own tail), **Meteors** (steer a ship through
  falling rocks that get bigger, faster and denser over two minutes; 10 points a second, 50 per
  crystal), **Breaker** (bat and ball, 5 × 12 blocks, the hit point on the bat sets the angle,
  3 lives, a cleared wall gives a bonus and a faster wave).
- Keys reach a game only while its board has the keyboard focus (click the board; Esc, Tab or a
  click elsewhere lets go and pauses), so typing in the chat never steers. Arrows / WASD, the
  mouse for Meteors and Breaker, Space launches, P pauses. Leaving the tab or starting the match
  pauses a running game; it comes back paused.
- Best score per game is saved in `settings.ron` (`arcade_best`); after a game **Share** posts
  "Arcade · Snake: 37 points" in the lobby chat (normal chat message, no protocol change).
- Dev helper: `CC_ARCADE=snake|meteors|breaker[:run]` (with `CC_AUTOSTART=lobby`) opens the
  arcade, `:run` starts the game at once (screenshots).
- Tests: 85 (+ snake moves / eats / grows / no reversing / wall / self / tail, meteors score and
  collisions, breaker bounces / bricks / lives / next wave, brick layout).
- Ideas: a shared high-score table for everyone in the lobby (needs a protocol message), the
  arcade on the loading screen, a two-player game between lobby members.

### Session 3g (2026-12-17) — Japanese, easy to add languages, a vocabulary game

- **`i18n`** (`crates/game/src/i18n.rs`, `docs/LANGUAGES.md`): the English text is the key, one RON file
  per language (`assets/lang/ja.ron`, ~700 texts: menus, settings, HUD, tooltips, notices, lobby
  messages, all unit / building / tech names and descriptions). The theme widgets translate what they
  draw, so call sites barely changed; `trf!` for sentences with values; server messages match keys with
  `{}`. A language = a file + one row in `LANGUAGES`. Picker in the settings and the main menu's bottom
  bar, saved in `settings.ron`, system language on first start, `CC_LANG=ja`.
- **Japanese font**: Noto Sans CJK JP cut to the used characters (`tools/make_lang_font.py`, 2 × 310 KiB,
  OFL, credited), appended to every font family so Latin text keeps Archivo / Plex Mono.
- **Vocabulary** in the lobby arcade (`ui/arcade/vocab.rs`): quiz of the game's own words with romaji
  readings, both directions, lives, streak, a timer, missed words repeat and are listed at the end.
- Tools: `tools/i18n_missing.py` (untranslated texts / stale keys), `CC_I18N_MISSING=1`.
- Tests: 44 in the game crate (+ placeholders, patterns, translation file checks incl. typo detection,
  quiz rules).
- Not translated: planet names, player names, the title "COSMIC CONFLICT", key cap names, the
  website (German only). Plural forms are one key each (`"{} human"`, `"{} humans"`). Ideas: German,
  a shared high-score table, sentences / listening in the quiz, kana practice.

### Session 3h (2026-12-17) — translated names, sounds, the assistant

- **Names**: planet names (32) and bot names (16) are translated (`ja.ron`); player names are never
  translated; the default name follows the language (`i18n::default_name`, a typed name stays).
- **Sounds** (`tools/synth_sounds.py`, numpy + ffmpeg, nothing recorded): 21 effects (select, order,
  place, error, building / unit / research done, alert, victory, defeat, comm open / close, five
  weapon sounds by damage kind, small and large explosion). `audio.rs`: per-sound gain and pitch
  spread, shots / explosions are positional (distance attenuation from the camera, loudest per kind per
  frame), `Sound::voice` for clips. The old CC0 files were removed.
- **ARIA** (`game/assistant.rs`): the client compares every snapshot with the world before it (no
  protocol change) and says: building / unit / research complete, colony founded, base / forces / ships
  under attack (planet named), building destroyed, population full, victory / defeat, welcome.
  Priorities, per-call cooldowns (attack 25 s, one attack call at a time), stale low-priority calls are
  dropped. Subtitle panel under the top bar (`hud::assistant_ui`); settings "Assistant: Subtitles /
  Voice". The server's text notices stay (they are the log); their sounds are muted while ARIA is on.
- **Voice**: 194 clips per language (`assets/audio/voice/<lang>/`, ~3.6 MB each) made by
  `tools/make_voice.py` (`--voice-lines` → espeak-ng → ffmpeg radio filter → loudnorm). Japanese
  names with kanji carry a kana `spoken` reading. See `docs/LANGUAGES.md`.
- Tests: 51 in the game crate (+ calls: unique clip names, wording, throttling / ordering, every call in
  every language is complete, kana-only speech, every clip exists).
- **Not verified by ear**: nobody has listened to the new effects or the voices (espeak-ng is clearly
  synthetic, Japanese especially; the radio filter and lead times before the voice are guesses).
  Replace `speak()` in `make_voice.py` with a better TTS and re-run to improve the voice.
- Ideas: UI to repeat / mute single call kinds, "we are winning/losing" calls, research suggestions,
  chat bubbles for the assistant, voices for more languages.

## Roadmap

1. ~~**Computer opponents**~~ (session 3); teams and alliances, spectators.
2. **Transports**: carry ground units to other planets (invasions); drop pods.
3. **Fog of war** enforced by the server (as in MMM) — in progress by a teammate; sensors,
   sensor buildings, stealth / detection and their research are in (session 2c).
4. Delta replication instead of full snapshots (MMM's `replicate.rs`).
5. Pathfinding on the sphere (impassable mountains / lava, a cube-sphere nav grid).
6. Planets orbiting the sun and rotating (positions from the tick; deterministic).
7. ~~Research tree, more units, capital ships, shields~~ (session 2c); carriers, mines,
   jammers, walls; animated turret heads.
8. Better art: ~~Blender-generated models, textures~~ (session 2); ~~sun shadows, a planet
   shader (atmospheric scattering, clouds, ocean specular)~~ (session 2d); animated parts
   (turret heads, walker legs), music.
9. Minimap / system map, control groups, rally points, attack-move.
10. ~~Settings screen~~ (session 2d); key bindings.

## Open questions for the owner

- Should ground units be able to fight ships only with dedicated anti-air, or should every
  unit shoot back?
- How large should planets feel (now 60 m home radius; units ~1–3 m)?
- Should neutral planets have native defenders?
- Should research be per player or shared by allied teammates (once there are teams)?
- Should radar contacts show the unit type, or only a blip with a size class?
