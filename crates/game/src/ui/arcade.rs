//! Minigames for the lobby, to pass the time while the others get ready: **Snake** (collect ore,
//! do not bite yourself), **Meteors** (steer a ship through falling rocks, catch crystals) and
//! **Breaker** (bat and ball against a wall of blocks), and **Vocabulary**, a quiz that teaches a
//! language of the game with the game's own words (`vocab`).
//!
//! The games are plain state machines on a board of `W` × `H` units with their own small random
//! generator, so the tests drive them frame by frame; `arcade_ui` draws the board, reads the
//! keys while the board has the keyboard focus (so typing in the chat never steers) and keeps
//! the best score of every game (`Settings::arcade_best`). Losing the focus pauses the game.

use std::collections::{BTreeMap, VecDeque};
use std::f32::consts::TAU;

mod vocab;

use bevy_egui::egui;
use egui::{Align, Color32, CursorIcon, EventFilter, FontId, Id, Key, Layout, Modifiers, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};

use super::theme::Tr as _;
use crate::i18n::tr;
use crate::trf;
use super::theme::{self, BAD, DIM, FAINT, GOOD, INK, INK_2, LINE, LINE_2, PAPER, SIGNAL, WARN, mono};
use super::res_color;
use crate::audio::{Sfx, Sound};

/// Board size in game units (all games share the aspect ratio; Snake has one cell per unit).
pub const W: f32 = 28.0;
pub const H: f32 = 16.0;
const COLS: i32 = W as i32;
const ROWS: i32 = H as i32;

// --- Shared pieces -------------------------------------------------------------------------------

/// xorshift64*: each run gets its own sequence, the tests a fixed one.
#[derive(Clone, Debug)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// [0, 1)
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }

    fn below(&mut self, n: u32) -> u32 {
        ((self.next() >> 32) % u64::from(n.max(1))) as u32
    }
}

/// Stable value in [0, 1) for `i` and a salt (rock outlines, background stars).
fn hash01(i: u32, salt: u32) -> f32 {
    let mut h = i.wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h % 10_000) as f32 / 10_000.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    fn delta(self) -> (i32, i32) {
        match self {
            Dir::Up => (0, -1),
            Dir::Down => (0, 1),
            Dir::Left => (-1, 0),
            Dir::Right => (1, 0),
        }
    }

    fn opposite(self) -> Dir {
        match self {
            Dir::Up => Dir::Down,
            Dir::Down => Dir::Up,
            Dir::Left => Dir::Right,
            Dir::Right => Dir::Left,
        }
    }
}

/// What the player does this frame.
#[derive(Clone, Debug, Default)]
pub struct Controls {
    /// Held: steer left / right (Meteors, Breaker).
    pub left: bool,
    pub right: bool,
    /// Pressed this frame, in order (Snake).
    pub turns: Vec<Dir>,
    /// The pointer moved over the board: its x in board units (Meteors, Breaker).
    pub pointer_x: Option<f32>,
    /// Space or a click (Breaker: launch the ball).
    pub action: bool,
    /// Where the board was clicked, in board units (Vocabulary; not the click that starts a run).
    pub click: Option<Vec2>,
    /// Where the pointer is over the board, in board units.
    pub pointer: Option<Vec2>,
    /// The answer key pressed, 0-based (Vocabulary: 1 – 4).
    pub choice: Option<usize>,
}

/// What happened this frame (for sounds).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Events {
    pub scored: bool,
    /// Lost a life but not the game.
    pub hit: bool,
    pub over: bool,
}

/// Moves `x` by the held keys, or towards the pointer, at `speed` units per second. The pointer
/// is followed only after it moved, so a mouse resting on the board does not fight the keys.
fn steer(x: &mut f32, target: &mut Option<f32>, c: &Controls, speed: f32, dt: f32) {
    if c.left || c.right {
        *target = None;
        *x += (f32::from(u8::from(c.right)) - f32::from(u8::from(c.left))) * speed * dt;
    } else {
        if let Some(px) = c.pointer_x {
            *target = Some(px);
        }
        if let Some(t) = *target {
            let max = speed * 1.5 * dt;
            *x += (t - *x).clamp(-max, max);
        }
    }
}

// --- Snake -----------------------------------------------------------------------------------------

pub struct Snake {
    /// Head first, in cells.
    pub body: VecDeque<(i32, i32)>,
    dir: Dir,
    /// Turns pressed faster than the snake moves, played one per step.
    turns: VecDeque<Dir>,
    pub food: (i32, i32),
    /// 0 metal, 1 crystal, 2 gas: worth 1, 2 and 3 points.
    pub food_kind: u8,
    grow: u32,
    clock: f32,
    pub score: u32,
    pub over: bool,
    rng: Rng,
}

impl Snake {
    pub fn new(seed: u64) -> Self {
        let body = (0..4).map(|i| (8 - i, ROWS / 2)).collect();
        let mut s = Snake { body, dir: Dir::Right, turns: VecDeque::new(), food: (0, 0), food_kind: 0, grow: 0, clock: 0.0, score: 0, over: false, rng: Rng::new(seed) };
        s.place_food();
        s
    }

    /// Seconds per cell: faster the longer it gets.
    fn interval(&self) -> f32 {
        (0.135 - 0.0022 * self.body.len() as f32).max(0.06)
    }

    fn turn(&mut self, d: Dir) {
        let last = self.turns.back().copied().unwrap_or(self.dir);
        if d != last && d != last.opposite() && self.turns.len() < 3 {
            self.turns.push_back(d);
        }
    }

    fn place_food(&mut self) {
        let free = (COLS * ROWS) as usize - self.body.len();
        if free == 0 {
            self.over = true;
            return;
        }
        let k = self.rng.below(free as u32) as usize;
        let body = &self.body;
        if let Some(cell) = (0..ROWS).flat_map(|y| (0..COLS).map(move |x| (x, y))).filter(|c| !body.contains(c)).nth(k) {
            self.food = cell;
        }
        let r = self.rng.unit();
        self.food_kind = if r < 0.7 { 0 } else if r < 0.92 { 1 } else { 2 };
    }

    fn update(&mut self, dt: f32, c: &Controls) -> Events {
        let mut ev = Events::default();
        if self.over {
            return ev;
        }
        for d in &c.turns {
            self.turn(*d);
        }
        self.clock += dt;
        while !self.over && self.clock >= self.interval() {
            self.clock -= self.interval();
            self.step(&mut ev);
        }
        ev
    }

    fn step(&mut self, ev: &mut Events) {
        if let Some(d) = self.turns.pop_front() {
            self.dir = d;
        }
        let (dx, dy) = self.dir.delta();
        let next = (self.body[0].0 + dx, self.body[0].1 + dy);
        // The tail moves away this step unless the snake grows, so the head may follow it.
        let solid = self.body.len() - usize::from(self.grow == 0);
        let wall = next.0 < 0 || next.1 < 0 || next.0 >= COLS || next.1 >= ROWS;
        if wall || self.body.iter().take(solid).any(|&p| p == next) {
            self.over = true;
            ev.over = true;
            return;
        }
        self.body.push_front(next);
        if self.grow > 0 {
            self.grow -= 1;
        } else {
            self.body.pop_back();
        }
        if next == self.food {
            self.score += 1 + u32::from(self.food_kind);
            self.grow += 2;
            ev.scored = true;
            self.place_food();
        }
    }
}

// --- Meteors ---------------------------------------------------------------------------------------

pub struct Rock {
    pub pos: Pos2,
    pub vel: Vec2,
    pub r: f32,
    angle: f32,
    spin: f32,
    /// Seed of the outline.
    shape: u32,
}

/// Height of the ship's centre.
pub const SHIP_Y: f32 = H - 1.4;
const SHIP_R: f32 = 0.45;

pub struct Meteors {
    pub ship: f32,
    target: Option<f32>,
    pub rocks: Vec<Rock>,
    /// Falling crystals: 50 points each.
    pub shards: Vec<Pos2>,
    spawn: f32,
    shard_clock: f32,
    /// Seconds survived: 10 points each.
    pub time: f32,
    pub bonus: u32,
    pub over: bool,
    rng: Rng,
}

impl Meteors {
    pub fn new(seed: u64) -> Self {
        Meteors { ship: W / 2.0, target: None, rocks: Vec::new(), shards: Vec::new(), spawn: 0.8, shard_clock: 3.0, time: 0.0, bonus: 0, over: false, rng: Rng::new(seed) }
    }

    pub fn score(&self) -> u32 {
        (self.time * 10.0) as u32 + self.bonus
    }

    /// 0 at the start, 1 after two minutes: more, bigger and faster rocks.
    fn level(&self) -> f32 {
        (self.time / 120.0).min(1.0)
    }

    fn update(&mut self, dt: f32, c: &Controls) -> Events {
        let mut ev = Events::default();
        if self.over {
            return ev;
        }
        self.time += dt;
        steer(&mut self.ship, &mut self.target, c, 17.0, dt);
        self.ship = self.ship.clamp(0.7, W - 0.7);

        let level = self.level();
        self.spawn -= dt;
        if self.spawn <= 0.0 {
            let rng = &mut self.rng;
            self.spawn = rng.range(0.5, 0.85) * (1.0 - 0.72 * level);
            let r = rng.range(0.35, 1.0 + 0.35 * level);
            let pos = pos2(rng.range(r, W - r), -r);
            let vel = vec2(rng.range(-1.5, 1.5), rng.range(4.0, 7.0) * (1.0 + 0.8 * level));
            let (angle, spin, shape) = (rng.range(0.0, TAU), rng.range(-2.0, 2.0), rng.next() as u32);
            self.rocks.push(Rock { pos, vel, r, angle, spin, shape });
        }
        self.shard_clock -= dt;
        if self.shard_clock <= 0.0 {
            self.shard_clock = self.rng.range(2.5, 5.0);
            self.shards.push(pos2(self.rng.range(1.0, W - 1.0), -0.5));
        }

        for rock in &mut self.rocks {
            rock.pos += rock.vel * dt;
            rock.angle += rock.spin * dt;
            if (rock.pos.x < rock.r && rock.vel.x < 0.0) || (rock.pos.x > W - rock.r && rock.vel.x > 0.0) {
                rock.vel.x = -rock.vel.x;
            }
        }
        self.rocks.retain(|r| r.pos.y - r.r < H);
        let ship = pos2(self.ship, SHIP_Y);
        let mut caught = 0;
        self.shards.retain_mut(|s| {
            s.y += 5.0 * dt;
            if s.distance(ship) < 0.9 {
                caught += 1;
                return false;
            }
            s.y < H + 0.5
        });
        if caught > 0 {
            self.bonus += 50 * caught;
            ev.scored = true;
        }
        // Rocks are a little smaller than they look: near misses feel fair.
        if self.rocks.iter().any(|r| r.pos.distance(ship) < r.r * 0.85 + SHIP_R) {
            self.over = true;
            ev.over = true;
        }
        ev
    }
}

// --- Breaker ---------------------------------------------------------------------------------------

pub const BRICK_COLS: usize = 12;
pub const BRICK_ROWS: usize = 5;
/// Top of the bat.
pub const PADDLE_Y: f32 = H - 1.0;
pub const PADDLE_W: f32 = 3.6;
const PADDLE_H: f32 = 0.32;
pub const BALL_R: f32 = 0.28;

/// The rectangle of brick `i` (row by row from the top).
pub fn brick_rect(i: usize) -> Rect {
    let (gap, margin) = (0.2, 1.0);
    let w = (W - 2.0 * margin - gap * (BRICK_COLS - 1) as f32) / BRICK_COLS as f32;
    let (row, col) = (i / BRICK_COLS, i % BRICK_COLS);
    Rect::from_min_size(pos2(margin + col as f32 * (w + gap), 1.6 + row as f32 * (0.7 + gap)), vec2(w, 0.7))
}

pub struct Breaker {
    pub paddle: f32,
    target: Option<f32>,
    pub ball: Pos2,
    pub vel: Vec2,
    /// The ball rests on the bat until launched.
    pub stuck: bool,
    pub bricks: Vec<bool>,
    pub lives: u32,
    pub score: u32,
    pub wave: u32,
    pub over: bool,
    rng: Rng,
}

impl Breaker {
    pub fn new(seed: u64) -> Self {
        let mut b = Breaker {
            paddle: W / 2.0,
            target: None,
            ball: Pos2::ZERO,
            vel: Vec2::ZERO,
            stuck: true,
            bricks: vec![true; BRICK_COLS * BRICK_ROWS],
            lives: 3,
            score: 0,
            wave: 1,
            over: false,
            rng: Rng::new(seed),
        };
        b.rest_ball();
        b
    }

    fn rest_ball(&mut self) {
        self.ball = pos2(self.paddle, PADDLE_Y - BALL_R - 0.05);
    }

    /// Ball speed: faster each wave and with every brick of the wave.
    fn speed(&self) -> f32 {
        let broken = self.bricks.iter().filter(|b| !**b).count() as f32;
        (12.0 + 1.5 * (self.wave - 1) as f32 + 0.06 * broken).min(22.0)
    }

    fn update(&mut self, dt: f32, c: &Controls) -> Events {
        let mut ev = Events::default();
        if self.over {
            return ev;
        }
        steer(&mut self.paddle, &mut self.target, c, 22.0, dt);
        self.paddle = self.paddle.clamp(PADDLE_W / 2.0, W - PADDLE_W / 2.0);
        if self.stuck {
            self.rest_ball();
            if c.action {
                self.stuck = false;
                let a = self.rng.range(-0.35, 0.35);
                self.vel = vec2(a.sin(), -a.cos()) * self.speed();
            }
            return ev;
        }
        // Short sub-steps so the ball never jumps through a brick.
        let n = ((self.vel.length() * dt) / 0.12).ceil().max(1.0) as usize;
        let h = dt / n as f32;
        for _ in 0..n {
            self.ball += self.vel * h;
            self.collide(&mut ev);
            if self.stuck || self.over {
                break;
            }
        }
        ev
    }

    fn collide(&mut self, ev: &mut Events) {
        let speed = self.speed();
        let (b, r) = (&mut self.ball, BALL_R);
        if b.x < r {
            b.x = r;
            self.vel.x = self.vel.x.abs();
        } else if b.x > W - r {
            b.x = W - r;
            self.vel.x = -self.vel.x.abs();
        }
        if b.y < r {
            b.y = r;
            self.vel.y = self.vel.y.abs();
        }
        // The bat: where it is hit decides the angle (up to 60° from vertical).
        if self.vel.y > 0.0 && b.y + r >= PADDLE_Y && b.y < PADDLE_Y + PADDLE_H && (b.x - self.paddle).abs() <= PADDLE_W / 2.0 + r {
            let off = ((b.x - self.paddle) / (PADDLE_W / 2.0)).clamp(-1.0, 1.0);
            let a = off * 60f32.to_radians();
            b.y = PADDLE_Y - r;
            self.vel = vec2(a.sin(), -a.cos()) * speed;
        }
        // One brick per sub-step; bounce on the axis it overlaps least.
        let ball = *b;
        let hit = (0..self.bricks.len()).find(|&i| {
            let rect = brick_rect(i);
            self.bricks[i] && rect.distance_to_pos(ball) < r
        });
        if let Some(i) = hit {
            self.bricks[i] = false;
            let rect = brick_rect(i);
            let ox = (ball.x + r).min(rect.right()) - (ball.x - r).max(rect.left());
            let oy = (ball.y + r).min(rect.bottom()) - (ball.y - r).max(rect.top());
            if ox < oy {
                self.vel.x = if ball.x < rect.center().x { -self.vel.x.abs() } else { self.vel.x.abs() };
            } else {
                self.vel.y = if ball.y < rect.center().y { -self.vel.y.abs() } else { self.vel.y.abs() };
            }
            self.score += 10 * (BRICK_ROWS - i / BRICK_COLS) as u32;
            self.vel = self.vel.normalized() * self.speed();
            ev.scored = true;
            if self.bricks.iter().all(|b| !b) {
                // Wall cleared: a bonus and the next, faster wave.
                self.score += 100 * self.wave;
                self.wave += 1;
                self.bricks.fill(true);
                self.stuck = true;
                self.rest_ball();
            }
        }
        if self.ball.y - r > H {
            self.lives = self.lives.saturating_sub(1);
            if self.lives == 0 {
                self.over = true;
                ev.over = true;
            } else {
                ev.hit = true;
                self.stuck = true;
                self.rest_ball();
            }
        }
    }
}

// --- The arcade ------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Game {
    #[default]
    Snake,
    Meteors,
    Breaker,
    Vocab,
}

impl Game {
    pub const ALL: [Game; 4] = [Game::Snake, Game::Meteors, Game::Breaker, Game::Vocab];

    pub fn label(self) -> &'static str {
        match self {
            Game::Snake => "Snake",
            Game::Meteors => "Meteors",
            Game::Breaker => "Breaker",
            Game::Vocab => "Vocabulary",
        }
    }

    /// Key of the best score in `Settings::arcade_best`.
    pub fn key(self) -> &'static str {
        match self {
            Game::Snake => "snake",
            Game::Meteors => "meteors",
            Game::Breaker => "breaker",
            Game::Vocab => "vocab",
        }
    }

    fn blurb(self) -> &'static str {
        match self {
            Game::Snake => "Collect ore, do not bite yourself",
            Game::Meteors => "Dodge the rocks, catch the crystals",
            Game::Breaker => "Clear the wall, keep the ball up",
            Game::Vocab => "Learn words with the game's own vocabulary",
        }
    }

    fn keys(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Game::Snake => &[("Arrows / WASD", "steer"), ("P / Esc", "pause")],
            Game::Meteors => &[("Arrows / A D", "steer"), ("Mouse", "steer"), ("P / Esc", "pause")],
            Game::Breaker => &[("Arrows / A D", "move"), ("Mouse", "move"), ("Space", "launch"), ("P / Esc", "pause")],
            Game::Vocab => &[("1 – 4", "answer"), ("Click", "answer"), ("P / Esc", "pause")],
        }
    }
}

enum Play {
    Snake(Snake),
    Meteors(Meteors),
    Breaker(Breaker),
    Vocab(vocab::Quiz),
}

impl Play {
    /// `learn`: the language of the vocabulary game.
    fn new(game: Game, seed: u64, learn: &str) -> Self {
        match game {
            Game::Vocab => Play::Vocab(vocab::Quiz::new(seed, learn)),
            Game::Snake => Play::Snake(Snake::new(seed)),
            Game::Meteors => Play::Meteors(Meteors::new(seed)),
            Game::Breaker => Play::Breaker(Breaker::new(seed)),
        }
    }

    fn update(&mut self, dt: f32, c: &Controls) -> Events {
        match self {
            Play::Snake(g) => g.update(dt, c),
            Play::Meteors(g) => g.update(dt, c),
            Play::Breaker(g) => g.update(dt, c),
            Play::Vocab(g) => g.update(dt, c),
        }
    }

    fn score(&self) -> u32 {
        match self {
            Play::Snake(g) => g.score,
            Play::Meteors(g) => g.score(),
            Play::Breaker(g) => g.score,
            Play::Vocab(g) => g.score,
        }
    }

    fn over(&self) -> bool {
        match self {
            Play::Snake(g) => g.over,
            Play::Meteors(g) => g.over,
            Play::Breaker(g) => g.over,
            Play::Vocab(g) => g.over,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Ready,
    Running,
    Paused,
    Over,
}

/// The arcade's state (kept between lobby visits; a running game comes back paused).
pub struct Arcade {
    game: Game,
    /// The language the vocabulary game teaches (`i18n::LANGUAGES` code).
    learn: String,
    play: Play,
    phase: Phase,
    new_best: bool,
    /// The last score was posted in the chat.
    shared: bool,
    /// Start at the next draw as if clicked (dev helper `CC_ARCADE=<game>:run`).
    dev_start: bool,
}

impl Default for Arcade {
    fn default() -> Self {
        Arcade::new(Game::Snake)
    }
}

impl Arcade {
    fn new(game: Game) -> Self {
        Arcade::new_learning(game, default_learn())
    }

    fn new_learning(game: Game, learn: String) -> Self {
        Arcade { game, play: Play::new(game, rand::random(), &learn), learn, phase: Phase::Ready, new_best: false, shared: false, dev_start: false }
    }

    /// Development helper: `CC_ARCADE=snake|meteors|breaker[:run]` (screenshots).
    pub fn from_env() -> Option<Arcade> {
        let v = std::env::var("CC_ARCADE").ok()?;
        let (name, run) = v.split_once(':').map_or((v.as_str(), false), |(n, r)| (n, r == "run"));
        let game = Game::ALL.into_iter().find(|g| g.key() == name).unwrap_or_default();
        Some(Arcade { dev_start: run, ..Arcade::new(game) })
    }
}

/// The language to teach first: the one the interface is in, else the first that has words.
fn default_learn() -> String {
    let learnable = crate::i18n::learnable();
    let current = crate::i18n::current().code;
    learnable.iter().find(|l| l.code == current).or(learnable.first()).map(|l| l.code.to_string()).unwrap_or_default()
}

/// What the lobby has to do after drawing the arcade.
#[derive(Default)]
pub struct ArcadeOut {
    /// A chat line to send (the player shared a score).
    pub chat: Option<String>,
    /// A best score changed: save the settings.
    pub save: bool,
}

/// The arcade: game choice and scores, the board (at most `max_h` high), the keys. `color` is
/// the player's colour (snake, ship, bat).
pub fn arcade_ui(ui: &mut egui::Ui, a: &mut Arcade, best: &mut BTreeMap<String, u32>, color: Color32, dt: f32, max_h: f32, sound: &mut Sound) -> ArcadeOut {
    let mut out = ArcadeOut::default();
    let best_now = best.get(a.game.key()).copied().unwrap_or(0);
    ui.horizontal(|ui| {
        let mut game = a.game;
        if theme::segments(ui, &mut game, &Game::ALL, Game::label, true) {
            *a = Arcade::new_learning(game, a.learn.clone());
        }
        // Which language the vocabulary game teaches, when there is a choice.
        let learnable = crate::i18n::learnable();
        if a.game == Game::Vocab && learnable.len() > 1 && a.phase != Phase::Running {
            let next = learnable.iter().position(|l| l.code == a.learn).map_or(0, |i| (i + 1) % learnable.len());
            if theme::small_button(ui, &format!("{} ▸", learnable[next].native), PAPER).tip("Learn another language").clicked() {
                *a = Arcade::new_learning(Game::Vocab, learnable[next].code.to_string());
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            readout_right(ui, "Best", best_now, PAPER);
            theme::vrule(ui, 30.0);
            readout_right(ui, "Score", a.play.score(), SIGNAL);
            match &a.play {
                Play::Breaker(b) => {
                    theme::vrule(ui, 30.0);
                    readout_right(ui, "Lives", b.lives, PAPER);
                }
                Play::Vocab(q) => {
                    theme::vrule(ui, 30.0);
                    readout_right(ui, "Lives", q.lives, PAPER);
                }
                _ => {}
            }
            if a.phase == Phase::Over && a.play.score() > 0 && !a.shared && theme::small_button(ui, "Share", SIGNAL).tip("Post your score in the lobby chat").clicked() {
                let best = if a.new_best { tr(" (new best)") } else { "" };
                out.chat = Some(format!("{}{best}", trf!("Arcade · {}: {} points", tr(a.game.label()), a.play.score())));
                a.shared = true;
            }
        });
    });
    ui.add_space(10.0);

    // The board keeps its aspect ratio and is centred in the row.
    let avail = ui.available_width();
    let h = (avail * H / W).min(max_h);
    let (row, _) = ui.allocate_exact_size(vec2(avail, h), Sense::hover());
    let rect = Rect::from_center_size(row.center(), vec2(h * W / H, h));
    let scale = rect.width() / W;
    // A fixed id: the focus must survive widgets appearing before the board.
    let id = Id::new("arcade_board");
    let resp = ui.interact(rect, id, Sense::click());

    // Keys go to the game only while the board has the focus (click it; Esc or a click
    // elsewhere lets go). Space / Enter on the focused board count as a click.
    let mut focused = ui.memory(|m| m.has_focus(id));
    if focused && ui.input(|i| i.pointer.any_pressed()) && !resp.contains_pointer() {
        ui.memory_mut(|m| m.surrender_focus(id));
        focused = false;
    }
    let clicked = resp.clicked() || std::mem::take(&mut a.dev_start);
    if clicked && !focused {
        resp.request_focus();
        focused = true;
    }
    if focused {
        ui.memory_mut(|m| m.set_focus_lock_filter(id, EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: false, escape: false }));
    }
    // The click that starts or resumes a run is not an answer.
    let starting = a.phase != Phase::Running && clicked;
    match a.phase {
        Phase::Ready | Phase::Over if clicked => {
            if a.phase == Phase::Over {
                a.play = Play::new(a.game, rand::random(), &a.learn);
            }
            a.phase = Phase::Running;
            a.new_best = false;
            a.shared = false;
        }
        Phase::Paused if clicked => a.phase = Phase::Running,
        _ => {}
    }
    if focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::P)) {
        a.phase = match a.phase {
            Phase::Running => Phase::Paused,
            Phase::Paused => Phase::Running,
            p => p,
        };
    }
    if a.phase == Phase::Running && !focused {
        a.phase = Phase::Paused;
    }

    if a.phase == Phase::Running {
        let mut c = Controls { action: clicked, ..Default::default() };
        // Outside `ui.input`: `hover_pos` locks the context again.
        let hover = resp.hover_pos();
        ui.input(|i| {
            c.left = i.key_down(Key::ArrowLeft) || i.key_down(Key::A);
            c.right = i.key_down(Key::ArrowRight) || i.key_down(Key::D);
            for e in &i.events {
                if let egui::Event::Key { key, pressed: true, repeat: false, .. } = e {
                    c.turns.extend(match key {
                        Key::ArrowUp | Key::W => Some(Dir::Up),
                        Key::ArrowDown | Key::S => Some(Dir::Down),
                        Key::ArrowLeft | Key::A => Some(Dir::Left),
                        Key::ArrowRight | Key::D => Some(Dir::Right),
                        _ => None,
                    });
                }
            }
            if i.pointer.is_moving()
                && let Some(p) = hover
            {
                c.pointer_x = Some((p.x - rect.left()) / scale);
            }
            for (n, key) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4].into_iter().enumerate() {
                if i.key_pressed(key) {
                    c.choice = Some(n);
                }
            }
        });
        c.pointer = hover.map(|p| (p - rect.min) / scale);
        if clicked && !starting {
            c.click = c.pointer;
        }
        let ev = a.play.update(dt.min(0.05), &c);
        if ev.scored {
            sound.ui(Sfx::Select);
        }
        if ev.hit {
            sound.ui(Sfx::Error);
        }
        if ev.over {
            sound.ui(Sfx::Explosion);
        }
        if a.play.over() {
            a.phase = Phase::Over;
            let score = a.play.score();
            if score > best_now {
                best.insert(a.game.key().to_string(), score);
                a.new_best = true;
                out.save = true;
            }
        }
    }
    if resp.hovered() && a.phase != Phase::Running {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    // --- Drawing ---
    let p = ui.painter_at(rect);
    let t = ui.input(|i| i.time) as f32;
    let board = Board { p: &p, rect, s: scale };
    p.rect_filled(rect, 0.0, INK_2);
    match &a.play {
        Play::Snake(g) => draw_snake(&board, g, color, t),
        Play::Meteors(g) => draw_meteors(&board, g, color, t),
        Play::Breaker(g) => draw_breaker(&board, g, color),
        Play::Vocab(g) => vocab::draw(&board, g, color),
    }
    match a.phase {
        Phase::Ready => {
            let mut lines = vec![(tr(a.game.blurb()).to_string(), PAPER)];
            if let Play::Vocab(q) = &a.play {
                let name = crate::i18n::LANGUAGES.iter().find(|l| l.code == q.lang).map_or("", |l| l.english);
                lines.push((if q.over { tr("This language has no words yet").to_string() } else { trf!("Learning: {}", tr(name)) }, SIGNAL));
            }
            lines.push((tr("Click or press Space to start").to_string(), DIM));
            banner(&p, rect, a.game.label(), &lines)
        }
        Phase::Paused => banner(&p, rect, "Paused", &[("Click or press Space to go on".into(), DIM)]),
        Phase::Over if matches!(a.play, Play::Vocab(_)) => {
            if let Play::Vocab(q) = &a.play {
                vocab::over_banner(&p, rect, q, a.new_best);
            }
        }
        Phase::Over => {
            let mut lines = vec![(trf!("{} points", a.play.score()), PAPER)];
            if a.new_best {
                lines.push(("New best".into(), SIGNAL));
            }
            lines.push(("Click or press Space to play again".into(), DIM));
            banner(&p, rect, "Game over", &lines);
        }
        Phase::Running => {
            if let Play::Breaker(g) = &a.play
                && g.stuck
            {
                let l = theme::caps_galley(&p, "Space or click: launch", 11.0);
                p.galley(pos2(rect.center().x - l.size().x / 2.0, rect.bottom() - board.len(2.6)), l, DIM);
            }
        }
    }
    p.rect_stroke(rect, 0.0, Stroke::new(1.0, if focused { SIGNAL.gamma_multiply(0.6) } else { LINE_2 }), StrokeKind::Inside);
    theme::corner_marks(&p, rect, 9.0, DIM);
    // Keep the animation going while idle (banners pulse, food glows).
    ui.ctx().request_repaint();

    ui.add_space(10.0);
    theme::keys(ui, a.game.keys());
    out
}

/// A readout cell (small label over a number) aligned to the right, for a right-to-left row
/// (`theme::readout` would claim the whole rest of the row there).
fn readout_right(ui: &mut egui::Ui, name: &str, value: u32, color: Color32) {
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(theme::caps(name, 10.5).color(FAINT));
        ui.label(mono(value.to_string(), 16.0).color(color));
    });
}

/// Maps board units to the screen.
struct Board<'a> {
    p: &'a Painter,
    rect: Rect,
    s: f32,
}

impl Board<'_> {
    fn at(&self, p: Pos2) -> Pos2 {
        self.rect.min + p.to_vec2() * self.s
    }

    fn len(&self, l: f32) -> f32 {
        l * self.s
    }

    fn rect(&self, r: Rect) -> Rect {
        Rect::from_min_max(self.at(r.min), self.at(r.max))
    }
}

/// The board darkened with a title and a few lines on a band across the middle.
fn banner(p: &Painter, rect: Rect, head: &str, lines: &[(String, Color32)]) {
    p.rect_filled(rect, 0.0, INK.gamma_multiply(0.55));
    let g = theme::text_galley(p, head, FontId::new(30.0, theme::display()), 0.4);
    let line_h = 21.0;
    let gh = g.size().y;
    let total = gh + 12.0 + lines.len() as f32 * line_h;
    let mut y = rect.center().y - total / 2.0;
    let band = Rect::from_x_y_ranges(rect.x_range(), y - 16.0..=y + total + 10.0);
    p.rect_filled(band, 0.0, INK.gamma_multiply(0.94));
    for edge in [band.top(), band.bottom()] {
        p.hline(rect.x_range(), edge, Stroke::new(1.0, LINE));
    }
    p.galley(pos2(rect.center().x - g.size().x / 2.0, y), g, PAPER);
    y += gh + 12.0;
    for (text, color) in lines {
        let l = theme::caps_galley(p, text, 12.0);
        p.galley(pos2(rect.center().x - l.size().x / 2.0, y), l, *color);
        y += line_h;
    }
}

fn diamond(p: &Painter, c: Pos2, r: f32, color: Color32) {
    let pts = vec![c + vec2(0.0, -r), c + vec2(r * 0.75, 0.0), c + vec2(0.0, r), c + vec2(-r * 0.75, 0.0)];
    p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

const ORES: [cc_core::Res; 3] = [cc_core::Res::Metal, cc_core::Res::Crystal, cc_core::Res::Gas];

fn draw_snake(b: &Board, s: &Snake, color: Color32, t: f32) {
    for y in 0..ROWS {
        for x in 0..COLS {
            b.p.rect_filled(Rect::from_center_size(b.at(pos2(x as f32 + 0.5, y as f32 + 0.5)), vec2(1.5, 1.5)), 0.0, LINE);
        }
    }
    // The ore: a pulsing diamond in its resource colour.
    let fc = res_color(ORES[usize::from(s.food_kind.min(2))]);
    let c = b.at(pos2(s.food.0 as f32 + 0.5, s.food.1 as f32 + 0.5));
    let r = b.len(0.38) * (1.0 + 0.12 * (t * 5.0).sin());
    diamond(b.p, c, r, fc);
    b.p.circle_stroke(c, r * 1.6, Stroke::new(1.0, fc.gamma_multiply(0.35)));
    // The body fades towards the tail; the head is lighter and looks where it goes.
    let n = s.body.len() as f32;
    for (i, &(x, y)) in s.body.iter().enumerate().rev() {
        let cell = b.rect(Rect::from_min_size(pos2(x as f32, y as f32), vec2(1.0, 1.0))).shrink(1.5);
        let col = if i == 0 { theme::mix(color, PAPER, 0.35) } else { theme::mix(color, INK_2, 0.55 * i as f32 / n) };
        b.p.rect_filled(cell, 0.0, col);
    }
    let (hx, hy) = s.body[0];
    let (dx, dy) = s.dir.delta();
    let fwd = vec2(dx as f32, dy as f32);
    let side = vec2(-fwd.y, fwd.x);
    let eye = b.len(0.16).max(2.0);
    for k in [-1.0, 1.0] {
        let e = b.at(pos2(hx as f32 + 0.5, hy as f32 + 0.5) + fwd * 0.18 + side * 0.2 * k);
        b.p.rect_filled(Rect::from_center_size(e, vec2(eye, eye)), 0.0, INK);
    }
}

fn draw_meteors(b: &Board, m: &Meteors, color: Color32, t: f32) {
    // Stars streaming past (on the game's clock, so they stop while paused).
    for i in 0..60u32 {
        let depth = 0.3 + hash01(i, 2);
        let pos = pos2(hash01(i, 1) * W, (hash01(i, 3) * H + m.time * 2.5 * depth).rem_euclid(H));
        let size = if depth > 1.0 { 2.0 } else { 1.0 };
        b.p.rect_filled(Rect::from_center_size(b.at(pos), vec2(size, size * (1.0 + depth))), 0.0, if depth > 0.9 { DIM } else { FAINT });
    }
    let crystal = res_color(cc_core::Res::Crystal);
    for s in &m.shards {
        let c = b.at(*s);
        diamond(b.p, c, b.len(0.34), crystal);
        b.p.circle_stroke(c, b.len(0.55) * (1.0 + 0.15 * (t * 6.0).sin()), Stroke::new(1.0, crystal.gamma_multiply(0.4)));
    }
    for r in &m.rocks {
        draw_rock(b, r);
    }
    let (x, y) = (m.ship, SHIP_Y);
    if m.over {
        b.p.circle_stroke(b.at(pos2(x, y)), b.len(1.1), Stroke::new(2.0, SIGNAL));
        b.p.circle_stroke(b.at(pos2(x, y)), b.len(1.7), Stroke::new(1.0, SIGNAL.gamma_multiply(0.5)));
    } else {
        let flame = 0.3 + 0.18 * (t * 37.0).sin().abs();
        let pts = vec![b.at(pos2(x - 0.18, y + 0.3)), b.at(pos2(x + 0.18, y + 0.3)), b.at(pos2(x, y + 0.3 + flame))];
        b.p.add(Shape::convex_polygon(pts, SIGNAL, Stroke::NONE));
    }
    let hull = vec![b.at(pos2(x, y - 0.65)), b.at(pos2(x + 0.55, y + 0.42)), b.at(pos2(x, y + 0.2)), b.at(pos2(x - 0.55, y + 0.42))];
    b.p.add(Shape::convex_polygon(hull, color, Stroke::new(1.0, PAPER)));
}

/// A lumpy rock: a fan of triangles around its centre (the outline is not convex).
fn draw_rock(b: &Board, r: &Rock) {
    const N: u32 = 9;
    let c = b.at(r.pos);
    let pts: Vec<Pos2> = (0..N)
        .map(|i| {
            let a = r.angle + i as f32 / N as f32 * TAU;
            c + vec2(a.cos(), a.sin()) * b.len(r.r * (0.78 + 0.22 * hash01(r.shape, i)))
        })
        .collect();
    let fill = Color32::from_rgb(58, 54, 50);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(c, fill);
    for p in &pts {
        mesh.colored_vertex(*p, fill);
    }
    for i in 0..N {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % N);
    }
    b.p.add(Shape::mesh(mesh));
    b.p.add(Shape::closed_line(pts, Stroke::new(1.0, DIM)));
    let crater = c + vec2(r.angle.cos(), r.angle.sin()) * b.len(r.r * 0.3);
    b.p.circle_stroke(crater, b.len(r.r * 0.22), Stroke::new(1.0, FAINT));
}

fn draw_breaker(b: &Board, g: &Breaker, color: Color32) {
    let rows = [BAD, SIGNAL, WARN, GOOD, res_color(cc_core::Res::Crystal)];
    for (i, alive) in g.bricks.iter().enumerate() {
        if !alive {
            continue;
        }
        let r = b.rect(brick_rect(i));
        let col = rows[(i / BRICK_COLS).min(rows.len() - 1)];
        b.p.rect_filled(r, 0.0, col.gamma_multiply(0.85));
        b.p.hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, theme::mix(col, PAPER, 0.5)));
    }
    let bat = b.rect(Rect::from_center_size(pos2(g.paddle, PADDLE_Y + PADDLE_H / 2.0), vec2(PADDLE_W, PADDLE_H)));
    b.p.rect_filled(bat, 0.0, color);
    b.p.hline(bat.x_range(), bat.top() + 0.5, Stroke::new(1.0, PAPER));
    b.p.circle_filled(b.at(g.ball), b.len(BALL_R), PAPER);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle() -> Controls {
        Controls::default()
    }

    #[test]
    fn snake_moves_eats_grows_and_cannot_reverse() {
        let mut s = Snake::new(1);
        let (x, y) = s.body[0];
        let len = s.body.len();
        s.food = (x + 1, y);
        s.food_kind = 1;
        let mut ev = Events::default();
        s.step(&mut ev);
        assert_eq!(s.body[0], (x + 1, y));
        assert!(ev.scored);
        assert_eq!(s.score, 2, "crystal ore is worth 2");
        assert!(!s.body.contains(&s.food), "new ore is never placed on the snake");
        s.food = (0, 0);
        s.turn(Dir::Left); // straight back: ignored
        s.step(&mut ev);
        s.step(&mut ev);
        assert_eq!(s.body[0], (x + 3, y));
        assert_eq!(s.body.len(), len + 2, "one ore makes it two cells longer");
        assert!(!s.over);
        // Time drives it: one cell per interval.
        let before = s.body[0];
        let ev = s.update(s.interval() * 1.01, &Controls { turns: vec![Dir::Down], ..idle() });
        assert!(!ev.over);
        assert_eq!(s.body[0], (before.0, before.1 + 1));
        for seed in 0..40 {
            let s = Snake::new(seed);
            assert!(!s.body.contains(&s.food));
        }
    }

    #[test]
    fn snake_dies_on_the_wall_and_on_itself_but_may_follow_its_tail() {
        let mut s = Snake::new(2);
        s.food = (0, 0);
        let mut steps = 0;
        while !s.over {
            s.step(&mut Events::default());
            steps += 1;
            assert!(steps < 100);
        }
        assert_eq!(steps, COLS - 8, "the head starts in column 8 and dies leaving the board");

        let mut ev = Events::default();
        let mut s = Snake::new(3);
        s.food = (0, 0);
        for d in [Dir::Up, Dir::Left, Dir::Down] {
            s.turn(d);
            s.step(&mut ev);
        }
        assert!(!s.over, "with four cells the head only takes the place the tail leaves");
        let mut s = Snake::new(4);
        s.food = (0, 0);
        s.body.push_back((4, ROWS / 2));
        for d in [Dir::Up, Dir::Left, Dir::Down] {
            s.turn(d);
            s.step(&mut ev);
        }
        assert!(s.over && ev.over, "with five it bites itself");
    }

    #[test]
    fn meteors_score_with_time_and_crystals_and_a_rock_ends_the_run() {
        let mut m = Meteors::new(5);
        for _ in 0..100 {
            m.update(0.01, &idle());
        }
        assert!(!m.over);
        assert!((9..=10).contains(&m.score()), "10 points a second, got {}", m.score());
        let x = m.ship;
        m.update(0.1, &Controls { left: true, ..idle() });
        assert!(m.ship < x);
        m.update(0.5, &Controls { pointer_x: Some(W), ..idle() });
        assert!(m.ship > x, "follows the pointer");
        m.shards.push(pos2(m.ship, SHIP_Y));
        let ev = m.update(0.01, &idle());
        assert!(ev.scored && m.bonus == 50);
        m.rocks.push(Rock { pos: pos2(m.ship, SHIP_Y - 0.5), vel: Vec2::ZERO, r: 0.6, angle: 0.0, spin: 0.0, shape: 0 });
        let ev = m.update(0.01, &idle());
        assert!(ev.over && m.over);
    }

    #[test]
    fn breaker_bounces_breaks_bricks_and_counts_lives() {
        let mut b = Breaker::new(6);
        b.update(0.016, &Controls { action: true, ..idle() });
        assert!(!b.stuck && b.vel.y < 0.0, "launched upwards");
        // A bat that follows the ball keeps it in play.
        let mut scored = false;
        for _ in 0..60 * 20 {
            let c = Controls { pointer_x: Some(b.ball.x), action: true, ..idle() };
            scored |= b.update(1.0 / 60.0, &c).scored;
            assert!(b.ball.x >= BALL_R - 1e-3 && b.ball.x <= W - BALL_R + 1e-3 && b.ball.y >= BALL_R - 1e-3);
        }
        assert!(scored && b.score > 0);
        assert_eq!(b.lives, 3);
        for lives in [2, 1, 0] {
            b.stuck = false;
            b.ball = pos2(1.0, H + 1.0);
            b.vel = vec2(0.0, 5.0);
            let ev = b.update(0.01, &idle());
            assert_eq!(b.lives, lives);
            assert_eq!(ev.over, lives == 0);
            assert_eq!(ev.hit, lives > 0);
        }
        assert!(b.over);

        // The last brick of a wall brings the next wave.
        let mut b = Breaker::new(7);
        b.bricks.fill(false);
        b.bricks[0] = true;
        let r = brick_rect(0);
        b.stuck = false;
        b.ball = pos2(r.center().x, r.bottom() + BALL_R + 0.05);
        b.vel = vec2(0.0, -12.0);
        let ev = b.update(0.02, &idle());
        assert!(ev.scored);
        assert_eq!((b.wave, b.score), (2, 50 + 100));
        assert!(b.stuck && b.bricks.iter().all(|x| *x));
    }

    #[test]
    fn bricks_fit_the_board_without_overlapping() {
        for i in 0..BRICK_COLS * BRICK_ROWS {
            let r = brick_rect(i);
            assert!(r.left() > 0.0 && r.right() < W && r.bottom() < PADDLE_Y - 5.0);
            if i % BRICK_COLS > 0 {
                assert!(brick_rect(i - 1).right() < r.left());
            }
        }
    }
}
