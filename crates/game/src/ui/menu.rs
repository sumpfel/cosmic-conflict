//! Main menu, match setup (skirmish and hosting), the join screen with the LAN browser, the
//! lobby and the loading screen.
//!
//! Every setting of a match can be rolled with a die, alone or all at once; the computer
//! opponents too (how many, how good, which style).
//!
//! The screens follow the website's layout: a navigation bar with the logo and where you are, a
//! page head (label, big title, lead), numbered sections under hairlines, one orange call to
//! action at the bottom right.

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use cc_core::PLAYER_COLORS;
use cc_core::settings::{Abundance, BotConfig, BotDifficulty, BotStyle, MatchSettings, StartResources, SystemSize};
use cc_protocol::{ClientMsg, LobbyCmd, LobbyState};
use egui::{Align, Align2, Color32, FontId, Layout, RichText, Sense, Stroke, UiBuilder, pos2, vec2};

use super::arcade::{Arcade, arcade_ui};
use super::preview::{PreviewCache, system_preview};
use super::settings_window::SettingsWindow;
use super::theme::Tr as _;
use crate::i18n::tr;
use crate::trf;
use super::theme::{self, BAR_H, DIM, FAINT, LINE, PANEL, PAPER, SIGNAL, WARN, caps, ease, label, mono, strong, title};
use super::{BAD, GOOD, panel_frame, player_color32, smooth, smooth_hover};
use crate::audio::{Sfx, Sound};
use crate::net::{ChatLog, HostedServer, LanBrowser, LobbyRes, MatchRes, MenuMessage, Net, NetStatus, lan_address};
use crate::game::scene::{MenuIntro, WARP_END};
use crate::settings::{HostSetup, Settings};
use crate::{Content, MenuScreen};

#[derive(Resource, Default)]
pub struct MenuUi {
    port_text: String,
    seed_text: String,
    /// The setup screen was prepared (new seed etc.) for this visit.
    prepared: bool,
    /// What the lobby's right panel shows.
    lobby_tab: LobbyTab,
    /// Minigames for the wait in the lobby.
    arcade: Arcade,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum LobbyTab {
    #[default]
    System,
    Arcade,
}

impl LobbyTab {
    const ALL: [LobbyTab; 2] = [LobbyTab::System, LobbyTab::Arcade];

    fn label(self) -> &'static str {
        match self {
            LobbyTab::System => "System",
            LobbyTab::Arcade => "Arcade",
        }
    }
}

// --- Home-screen intro -------------------------------------------------------------------------

/// Replays the intro the next time the home screen shows (runs when the menu opens).
pub fn reset_menu_intro(mut intro: ResMut<MenuIntro>) {
    intro.start = None;
    intro.ready = false;
}

/// Shown until the jump can start: black, a letter-spaced line and a light gliding along a rail.
fn loading_screen(ctx: &egui::Context, now: f32) {
    let p = ctx.layer_painter(egui::LayerId::background());
    let screen = ctx.content_rect();
    p.rect_filled(screen, 0.0, Color32::BLACK);
    let c = screen.center();
    let pulse = 0.55 + 0.45 * (now * 2.4).sin().abs();
    let g = theme::caps_galley(&p, "Charging hyperdrive", 12.0);
    p.galley(c - vec2(g.size().x / 2.0, 24.0), g, DIM.gamma_multiply(pulse));
    let (w, y) = (180.0, c.y + 6.0);
    p.hline(c.x - w / 2.0..=c.x + w / 2.0, y, Stroke::new(1.0, LINE));
    let x = c.x - w / 2.0 + w * ((now * 0.8).fract());
    let clip = p.with_clip_rect(egui::Rect::from_x_y_ranges(c.x - w / 2.0..=c.x + w / 2.0, y - 4.0..=y + 4.0));
    clip.hline(x - 40.0..=x, y, Stroke::new(1.5, SIGNAL));
    clip.rect_filled(egui::Rect::from_center_size(pos2(x, y), vec2(3.0, 3.0)), 0.0, PAPER);
}

/// Seconds after the title starts until the menu slides in (the title decodes first).
const INTRO_MENU_DELAY: f32 = 1.7;

/// Where the home screen is in its intro: seconds into the title and into the menu (negative:
/// not yet), and how far the drop-out shakes the screen.
#[derive(Clone, Copy)]
struct Intro {
    title: f32,
    menu: f32,
    shake: egui::Vec2,
}

impl Intro {
    /// Fully shown (no intro).
    const DONE: Intro = Intro { title: 20.0, menu: 20.0, shake: egui::Vec2::ZERO };
}

/// Cheap hash of `i` and a salt to [0, 1) (stable star positions without storing them).
fn hash01(i: u32, salt: u32) -> f32 {
    let mut h = i.wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h % 10_000) as f32 / 10_000.0
}

/// The jump: `t` seconds into the intro. Until `WARP_END` the screen is black and stars stretch
/// into streaks that rush past ever faster, with a glow swelling in the middle; then a white
/// flash, through which the scene (camera braking towards the planet) appears.
fn hyperspace(ctx: &egui::Context, t: f32) {
    let p = ctx.layer_painter(egui::LayerId::background());
    let screen = ctx.content_rect();
    let after = t - WARP_END;
    if after >= 0.0 {
        let white = 1.0 - ease(after / 0.8);
        if white > 0.0 {
            p.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(225, 240, 255, (255.0 * white) as u8));
        }
        return;
    }
    p.rect_filled(screen, 0.0, Color32::BLACK);
    let c = screen.center();
    let f = screen.width().max(screen.height()) * 0.5;
    // Distance travelled (accelerating) and the current speed, in star-depth units; the curve
    // stretches with the length of the jump.
    let u = t / WARP_END;
    let travel = 0.45 * t + 8.0 * u.powi(4);
    let speed = 0.45 + 32.0 * u.powi(3) / WARP_END;
    const DEPTH: f32 = 4.0;
    for i in 0..280u32 {
        let a = hash01(i, 1) * std::f32::consts::TAU;
        let side = 0.08 + hash01(i, 2) * 1.3;
        let z = (hash01(i, 3) * DEPTH - travel).rem_euclid(DEPTH) + 0.04;
        let tail = z + (speed * 0.09).min(2.5);
        let dir = egui::vec2(a.cos(), a.sin());
        let head = c + dir * side / z * f * 0.35;
        let back = c + dir * side / tail * f * 0.35;
        let near = (1.0 - z / DEPTH).max(0.0);
        let alpha = near * ease(t * 2.0);
        let tint = if i % 7 == 0 { Color32::from_rgb(255, 200, 150) } else { Color32::from_rgb(170, 215, 255) };
        p.line_segment([back, head], Stroke::new(0.5 + 2.5 * near * near, tint.gamma_multiply(alpha)));
    }
    // The tunnel's end swells into light just before the drop-out: a soft radial gradient.
    let glow = ease((t - (WARP_END - 0.9)) / 0.9);
    if glow > 0.0 {
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(c, Color32::from_rgba_unmultiplied(235, 245, 255, (255.0 * glow) as u8));
        let rings = [(0.25, 0.75, [170, 215, 255]), (0.6, 0.3, [90, 160, 255]), (1.0, 0.0, [40, 90, 200])];
        let steps = 48u32;
        for (ri, &(r, a, rgb)) in rings.iter().enumerate() {
            for k in 0..steps {
                let ang = k as f32 / steps as f32 * std::f32::consts::TAU;
                let at = c + egui::vec2(ang.cos(), ang.sin()) * f * glow * 0.9 * r;
                mesh.colored_vertex(at, Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], (255.0 * a * glow) as u8));
                let (cur, next) = (1 + ri as u32 * steps + k, 1 + ri as u32 * steps + (k + 1) % steps);
                if ri == 0 {
                    mesh.add_triangle(0, cur, next);
                } else {
                    mesh.add_triangle(cur - steps, cur, next);
                    mesh.add_triangle(cur - steps, next, next - steps);
                }
            }
        }
        p.add(mesh);
    }
}

/// The two title lines, `t` seconds into the title: the letters decode one by one out of
/// scrambled glyphs with a red / cyan glitch split, a shockwave rings out when the last letter
/// locks, then a signal line draws itself in under "Conflict".
fn decode_title(ui: &mut egui::Ui, t: f32, size: f32) {
    const GLYPHS: &[u8] = b"ABCDEFGHKMNRSTVXZ0123456789#/<>*";
    const LETTERS: f32 = 14.0;
    let locked = 0.35 + (LETTERS - 1.0) * 0.07;
    // Glitch strength: flickers while decoding, dies out after the last letter locks.
    let glitch = if t < 0.05 {
        0.0
    } else if t < locked {
        0.5 + 0.5 * (t * 41.0).sin().abs()
    } else {
        1.0 - ease((t - locked) * 2.2)
    };
    let jitter = (t * 53.0).sin() * 3.0 * glitch;
    let font = FontId::new(size, theme::display());
    let mut n = 0usize;
    let mut word = |ui: &mut egui::Ui, text: &str, color: Color32| -> egui::Rect {
        // The same letters three times: red and cyan ghosts, then the real one.
        let tints = [Some(Color32::from_rgb(255, 50, 100)), Some(Color32::from_rgb(40, 235, 255)), None];
        let mut jobs: [egui::text::LayoutJob; 3] = Default::default();
        for ch in text.chars() {
            // Each letter scrambles for a moment, then locks in, left to right across both words.
            let lock = 0.35 + n as f32 * 0.07;
            let (glyph, c) = if t >= lock {
                let flash = (1.0 - (t - lock) * 4.0).clamp(0.0, 1.0);
                (ch, color.lerp_to_gamma(Color32::WHITE, flash))
            } else if t >= lock - 0.3 {
                let k = (t * 24.0) as usize * 31 + n * 17;
                (GLYPHS[k % GLYPHS.len()] as char, SIGNAL.gamma_multiply(0.55))
            } else {
                (ch, Color32::TRANSPARENT)
            };
            for (job, tint) in jobs.iter_mut().zip(tints) {
                let c = match tint {
                    Some(_) if c == Color32::TRANSPARENT => c,
                    Some(tint) => tint.gamma_multiply(0.7 * glitch),
                    None => c,
                };
                let fmt = egui::TextFormat { font_id: font.clone(), color: c, line_height: Some(size * 0.92), ..Default::default() };
                job.append(&glyph.to_string(), 0.0, fmt);
            }
            n += 1;
        }
        let [red, cyan, main] = jobs.map(|j| ui.painter().layout_job(j));
        let (rect, _) = ui.allocate_exact_size(main.size(), Sense::hover());
        if glitch > 0.01 {
            let dx = glitch * 8.0;
            ui.painter().galley(rect.min + vec2(dx + jitter, 0.0), red, Color32::WHITE);
            ui.painter().galley(rect.min - vec2(dx - jitter, 0.0), cyan, Color32::WHITE);
        }
        ui.painter().galley(rect.min, main, Color32::WHITE);
        rect
    };
    let top = word(ui, "COSMIC", PAPER);
    let bottom = word(ui, "CONFLICT", SIGNAL);
    // Shockwave from the title when it locks in.
    let wave = (t - locked) / 1.1;
    if (0.0..1.0).contains(&wave) {
        let centre = top.union(bottom).center();
        let r = ease(wave) * ui.ctx().content_rect().width() * 0.8;
        let fade = 1.0 - wave;
        let p = ui.ctx().layer_painter(egui::LayerId::background());
        p.circle_stroke(centre, r, Stroke::new(30.0 * fade, SIGNAL.gamma_multiply(0.12 * fade)));
        p.circle_stroke(centre, r, Stroke::new(10.0 * fade, SIGNAL.gamma_multiply(0.3 * fade)));
        p.circle_stroke(centre, r, Stroke::new(2.5 * fade, PAPER.gamma_multiply(0.9 * fade)));
    }
    let (x, y) = (bottom.left() + 4.0, bottom.bottom() + 6.0);
    let w = (bottom.width() - 8.0) * ease((t - 1.1) * 1.6);
    if w > 0.5 {
        ui.painter().hline(x..=x + w, y, Stroke::new(2.0, SIGNAL));
        ui.painter().rect_filled(egui::Rect::from_center_size(pos2(x + w, y), vec2(5.0, 5.0)), 0.0, SIGNAL);
    }
}

/// The bar at the top of every menu screen (website navigation): the logo, where you are and the
/// version.
fn nav_bar(ctx: &egui::Context, crumbs: &[&str], opacity: f32) {
    let screen = ctx.content_rect();
    egui::Area::new("menu_nav".into()).fixed_pos(screen.min).show(ctx, |ui| {
        ui.set_opacity(opacity);
        let rect = egui::Rect::from_min_size(screen.min, vec2(screen.width(), BAR_H));
        ui.painter().rect_filled(rect, 0.0, PANEL);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, LINE));
        ui.scope_builder(UiBuilder::new().max_rect(rect.shrink2(vec2(28.0, 0.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            theme::brand(ui);
            if !crumbs.is_empty() {
                ui.add_space(14.0);
                theme::vrule(ui, 22.0);
                ui.add_space(10.0);
                for (i, c) in crumbs.iter().enumerate() {
                    if i > 0 {
                        ui.label(caps("/", 12.0).color(FAINT));
                    }
                    let last = i + 1 == crumbs.len();
                    ui.label(caps(c, 12.0).color(if last { SIGNAL } else { DIM }));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(caps(trf!("v{} · protocol {}", env!("CARGO_PKG_VERSION"), cc_protocol::PROTOCOL_VERSION), 11.0).color(FAINT));
            });
        });
    });
}

/// The head of a page (website `.phead`): a small label, the big title and a lead.
fn page_head(ui: &mut egui::Ui, kicker: &str, heading: &str, lead: &str) {
    ui.label(label(kicker));
    ui.add_space(6.0);
    ui.label(title(heading, 46.0));
    ui.add_space(8.0);
    ui.label(theme::rich(lead).size(17.0).color(DIM));
}

/// A framed panel of a fixed width whose contents are stacked vertically (frames inside a
/// horizontal row would otherwise lay their contents out in a row too).
fn panel<R>(ui: &mut egui::Ui, width: f32, min_height: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    panel_frame()
        .inner_margin(egui::Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.set_min_height(min_height);
            ui.vertical(|ui| {
                ui.set_width(width);
                add(ui)
            })
            .inner
        })
        .inner
}

/// Two panels side by side on wide screens, stacked on narrow ones. `f(ui, column, width)` draws
/// one of them (a single closure, so both can borrow the same state).
fn two_columns(ui: &mut egui::Ui, wide: bool, total: f32, mut f: impl FnMut(&mut egui::Ui, usize, f32)) {
    if wide {
        let col = (total - 12.0) / 2.0 - 38.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            f(ui, 0, col);
            f(ui, 1, col);
        });
    } else {
        f(ui, 0, total - 38.0);
        ui.add_space(10.0);
        f(ui, 1, total - 38.0);
    }
}

/// Page layout for the wide screens: width, and whether two columns fit.
fn page(ctx: &egui::Context, max: f32) -> (f32, bool) {
    let screen = ctx.content_rect().width();
    let width = (screen - 56.0).min(max);
    (width, width >= 980.0)
}

/// A page centred under the navigation bar that scrolls when the window is too low.
fn page_area(ctx: &egui::Context, id: &'static str, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    let top = BAR_H + 30.0;
    let height = ctx.content_rect().height() - top - 20.0;
    egui::Area::new(egui::Id::new(id)).anchor(Align2::CENTER_TOP, vec2(0.0, top)).show(ctx, |ui| {
        // An area's room is its size of the last frame: claim the full height so the scroll
        // area below can use it.
        ui.set_min_height(height);
        // Fixed width (not the remembered one, which may come from another zoom level).
        ui.set_width(width);
        egui::ScrollArea::vertical().max_height(height).show(ui, |ui| {
            ui.set_width(width);
            add(ui);
        });
    });
}

/// The row at the bottom of a page: a way back on the left, the main action on the right.
fn page_foot(ui: &mut egui::Ui, back: &str, left: impl FnOnce(&mut egui::Ui) -> bool, right: impl FnOnce(&mut egui::Ui)) -> bool {
    ui.add_space(18.0);
    let mut went_back = false;
    ui.horizontal(|ui| {
        if theme::button(ui, &format!("←  {}", tr(back)), 120.0, 46.0).clicked() {
            went_back = true;
        }
        ui.add_space(8.0);
        went_back |= left(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), right);
    });
    ui.add_space(12.0);
    went_back
}

/// Segmented choice (one cell per value).
fn choice<T: Copy + PartialEq>(ui: &mut egui::Ui, value: &mut T, all: &[T], name: fn(T) -> &'static str, enabled: bool) -> bool {
    theme::segments(ui, value, all, name, enabled)
}

fn difficulty_color(d: BotDifficulty) -> Color32 {
    match d {
        BotDifficulty::Easy => GOOD,
        BotDifficulty::Normal => PAPER,
        BotDifficulty::Hard => WARN,
        BotDifficulty::Brutal => BAD,
        BotDifficulty::Insane => Color32::from_rgb(206, 120, 255),
    }
}

fn combo<T: Copy + PartialEq>(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &mut T, all: &[T], name: fn(T) -> &'static str, tip: fn(T) -> &'static str, width: f32) -> bool {
    let mut changed = false;
    smooth_hover(ui, |ui| {
        egui::ComboBox::from_id_salt(id)
            .selected_text(tr(name(*value)))
            .width(width)
            .show_ui(ui, |ui| {
                for v in all {
                    if ui.selectable_label(*v == *value, tr(name(*v))).tip(tip(*v)).clicked() && *v != *value {
                        *value = *v;
                        changed = true;
                    }
                }
            })
            .response
    });
    changed
}

// --- Randomness ------------------------------------------------------------------------------

fn pick<T: Copy>(all: &[T]) -> T {
    all[rand::random_range(0..all.len())]
}

fn random_seed() -> u64 {
    rand::random::<u64>() % 1_000_000_000
}

fn random_difficulty() -> BotDifficulty {
    // Insane is rare, the middle levels common.
    let weights = [(BotDifficulty::Easy, 2), (BotDifficulty::Normal, 3), (BotDifficulty::Hard, 3), (BotDifficulty::Brutal, 2), (BotDifficulty::Insane, 1)];
    let total: u32 = weights.iter().map(|w| w.1).sum();
    let mut x = rand::random_range(0..total);
    for (d, w) in weights {
        if x < w {
            return d;
        }
        x -= w;
    }
    BotDifficulty::Normal
}

fn random_bot() -> BotConfig {
    BotConfig { difficulty: random_difficulty(), style: pick(&BotStyle::CONCRETE) }
}

fn random_bots(max: usize) -> Vec<BotConfig> {
    let n = rand::random_range(1..=max.clamp(1, 7));
    (0..n).map(|_| random_bot()).collect()
}

fn randomize_system(s: &mut HostSetup) {
    s.size = pick(&SystemSize::ALL);
    s.abundance = pick(&Abundance::ALL);
    s.start = pick(&StartResources::ALL);
    s.seed = random_seed();
}

// --- The menu ----------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub fn menu_ui(
    mut contexts: EguiContexts,
    mut screen: ResMut<MenuScreen>,
    mut settings: ResMut<Settings>,
    mut net: ResMut<Net>,
    mut hosted: ResMut<HostedServer>,
    (lobby, mut chat, mut lan, mut preview): (Res<LobbyRes>, ResMut<ChatLog>, ResMut<LanBrowser>, ResMut<PreviewCache>),
    (time, mut intro): (Res<Time>, ResMut<MenuIntro>),
    mut msg: ResMut<MenuMessage>,
    content: Res<Content>,
    mut state: ResMut<MenuUi>,
    mut sound: ResMut<Sound>,
    mut exit: MessageWriter<AppExit>,
    mut settings_window: ResMut<SettingsWindow>,
    mut first: Local<bool>,
) -> Result {
    let ctx = contexts.ctx_mut()?.clone();
    // Development helper: `CC_MENU=skirmish|host|join` opens that screen (screenshots).
    if !*first {
        *first = true;
        match std::env::var("CC_MENU").as_deref() {
            Ok("skirmish") => *screen = MenuScreen::Skirmish,
            Ok("host") => *screen = MenuScreen::Host,
            Ok("join") => *screen = MenuScreen::Join,
            _ => {}
        }
        // `CC_ARCADE=snake|meteors|breaker[:run]`: the lobby shows the arcade (with `CC_AUTOSTART=lobby`).
        if let Some(arcade) = Arcade::from_env() {
            state.arcade = arcade;
            state.lobby_tab = LobbyTab::Arcade;
        }
        // `CC_SKIRMISH=1`: start the saved skirmish setup at once (smoke tests).
        if std::env::var_os("CC_SKIRMISH").is_some() {
            *screen = MenuScreen::Skirmish;
            if settings.host.bots.is_empty() {
                settings.host.bots.push(BotConfig::default());
            }
            launch(true, &mut settings, &state, &mut net, &mut hosted, &content, &mut msg);
        }
    }
    if ctx.input(|i| i.pointer.any_click()) && ctx.is_pointer_over_egui() {
        sound.ui(Sfx::Click);
    }
    if !matches!(*screen, MenuScreen::Skirmish | MenuScreen::Host) {
        state.prepared = false;
    }
    // The intro: a jump through hyperspace, a white flash as the camera drops out of warp and
    // brakes towards the planet (`scene::menu_camera_intro`), the title decodes, then the menu
    // slides in. Any key or click skips it.
    let now = time.elapsed_secs();
    // Only the home screen plays the jump (e.g. back from a match into another screen: skip).
    if *screen != MenuScreen::Main && intro.start.is_none() {
        intro.start = Some(now - 20.0);
    }
    if intro.start.is_none() && !intro.ready {
        loading_screen(&ctx, now);
        return Ok(());
    }
    let start = *intro.start.get_or_insert(now);
    let mut ti = now - start;
    if ti < WARP_END + 3.5 && ctx.input(|i| i.pointer.any_pressed() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))) {
        intro.start = Some(now - 20.0);
        ti = 20.0;
    }
    let title_t = ti - WARP_END - 0.15;
    // The drop-out shakes the menu for a moment.
    let quake = (1.0 - ease((ti - WARP_END) / 0.7)) * 12.0 * f32::from(ti >= WARP_END);
    let shown = if ti >= 20.0 {
        Intro::DONE
    } else {
        Intro { title: title_t, menu: title_t - INTRO_MENU_DELAY, shake: vec2((ti * 91.0).sin(), (ti * 77.0).cos()) * quake }
    };
    match *screen {
        MenuScreen::Main => main_screen(&ctx, &mut screen, &mut settings, &mut state, &mut lan, &mut settings_window, &mut exit, shown),
        MenuScreen::Skirmish | MenuScreen::Host => {
            let skirmish = *screen == MenuScreen::Skirmish;
            if !state.prepared {
                state.prepared = true;
                if !settings.host.fixed_seed {
                    settings.host.seed = random_seed();
                }
                state.seed_text = settings.host.seed.to_string();
                if state.port_text.is_empty() {
                    state.port_text = settings.port.to_string();
                }
                if skirmish && settings.host.bots.is_empty() {
                    settings.host.bots.push(BotConfig::default());
                }
            }
            theme::shade(&ctx, 0.6);
            nav_bar(&ctx, &["Menu", if skirmish { "Skirmish" } else { "Host" }], 1.0);
            setup_screen(&ctx, skirmish, &mut settings, &mut state, &mut preview, &mut net, &mut hosted, &content, &mut msg, &mut screen);
        }
        MenuScreen::Join => {
            theme::shade(&ctx, 0.6);
            nav_bar(&ctx, &["Menu", "Join"], 1.0);
            join_screen(&ctx, &mut settings, &mut net, &mut lan, &mut screen, &content);
        }
        MenuScreen::Lobby => {
            theme::shade(&ctx, 0.6);
            nav_bar(&ctx, &["Menu", if hosted.skirmish { "Skirmish" } else { "Lobby" }], 1.0);
            let dt = time.delta_secs();
            lobby_screen(&ctx, &mut net, &mut hosted, &lobby, &mut chat, &mut settings, &mut state, &mut screen, &mut preview, dt, &mut sound)
        }
    }
    // Over the backdrop (and the left shade), under the menu.
    hyperspace(&ctx, ti);
    if let Some(text) = msg.0.clone() {
        egui::Area::new("menu_error".into())
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -40.0))
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                let r = panel_frame().stroke(Stroke::new(1.0, BAD)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(caps("Error", 12.0).color(BAD));
                        ui.add_space(6.0);
                        ui.label(theme::rich(text).color(PAPER));
                        ui.add_space(10.0);
                        if theme::button(ui, "OK", 60.0, 30.0).clicked() {
                            msg.0 = None;
                        }
                    });
                });
                ui.painter().rect_filled(egui::Rect::from_min_size(r.response.rect.min, vec2(3.0, r.response.rect.height())), 0.0, BAD);
            });
    }
    Ok(())
}

/// The home screen: the title over the spinning globe, the menu as numbered rows and a readout
/// bar with the commander's name, colour and the controls. `intro` times their entrance.
#[allow(clippy::too_many_arguments)]
fn main_screen(
    ctx: &egui::Context,
    screen: &mut MenuScreen,
    settings: &mut Settings,
    state: &mut MenuUi,
    lan: &mut LanBrowser,
    settings_window: &mut SettingsWindow,
    exit: &mut MessageWriter<AppExit>,
    intro: Intro,
) {
    theme::shade_left(ctx);
    let chrome = ease(intro.menu * 3.0);
    nav_bar(ctx, &[], chrome);
    let rect = ctx.content_rect();
    let compact = rect.height() < 880.0;
    let readout_h = 84.0;
    let left = rect.left() + (rect.width() * 0.06).max(28.0);
    let at = pos2(left, BAR_H + if compact { 26.0 } else { 52.0 }) + intro.shake;
    egui::Area::new("main_menu".into()).fixed_pos(at).show(ctx, |ui| {
        // Room for the title; the menu rows are narrower.
        ui.set_width(680.0);
        let width = 480.0;
        ui.label(label("Real-time strategy in space").color(DIM.gamma_multiply(ease(intro.title * 3.0))));
        ui.add_space(12.0);
        let size = if compact { 62.0 } else { 82.0 };
        ui.spacing_mut().item_spacing.y = 0.0;
        decode_title(ui, intro.title, size);
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add_space(if compact { 12.0 } else { 18.0 });
        let tagline = PAPER.gamma_multiply(ease((intro.title - 1.6) * 2.0));
        ui.label(theme::rich("Every commander starts on a world of their own.\nTake the system.").size(18.0).color(tagline));
        ui.add_space(if compact { 18.0 } else { 34.0 });
        ui.spacing_mut().item_spacing.y = 0.0;
        let (line, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
        let drawn = width * ease(intro.menu * 2.0);
        ui.painter().hline(line.left()..=line.left() + drawn, line.center().y, Stroke::new(1.0, LINE));
        let rows = [
            ("01", "Skirmish", "You against computer opponents"),
            ("02", "Host multiplayer", "Open a lobby for friends — with or without bots"),
            ("03", "Join multiplayer", "Find games on your network or enter an address"),
            ("04", "Settings", "Graphics, sound, camera, interface size"),
            ("05", "Quit", "Back to reality"),
        ];
        for (i, (num, name, sub)) in rows.into_iter().enumerate() {
            if theme::row_link_in(ui, num, name, sub, width, compact, (intro.menu - 0.15 - i as f32 * 0.08) * 2.5).clicked() {
                match i {
                    0 => *screen = MenuScreen::Skirmish,
                    1 => {
                        state.port_text = settings.port.to_string();
                        *screen = MenuScreen::Host;
                    }
                    2 => {
                        lan.refresh();
                        *screen = MenuScreen::Join;
                    }
                    3 => settings_window.open = !settings_window.open,
                    _ => {
                        exit.write(AppExit::Success);
                    }
                }
            }
        }
    });
    // Readout bar: who you are and how to play.
    egui::Area::new("main_readout".into()).fixed_pos(pos2(rect.left(), rect.bottom() - readout_h)).show(ctx, |ui| {
        ui.set_opacity(chrome);
        let bar = egui::Rect::from_min_size(pos2(rect.left(), rect.bottom() - readout_h), vec2(rect.width(), readout_h));
        ui.painter().rect_filled(bar, 0.0, PANEL);
        ui.painter().hline(bar.x_range(), bar.top() + 0.5, Stroke::new(1.0, LINE));
        ui.scope_builder(UiBuilder::new().max_rect(bar.shrink2(vec2(left - rect.left(), 12.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            theme::readout(ui, "Commander", |ui| {
                let edit = egui::TextEdit::singleline(&mut settings.name).desired_width(190.0).char_limit(24);
                if theme::field(ui, edit).lost_focus() {
                    settings.save();
                }
            });
            theme::vrule(ui, 50.0);
            theme::readout(ui, "Colour", |ui| {
                ui.add_space(4.0);
                if let Some(c) = theme::swatches(ui, settings.color, &[], player_color32, PLAYER_COLORS.len() as u8) {
                    settings.color = c;
                    settings.save();
                }
            });
            theme::vrule(ui, 50.0);
            theme::readout(ui, "Language", |ui| {
                ui.add_space(4.0);
                let mut code = settings.language.clone();
                super::settings_window::language_picker(ui, &mut code);
                if code != settings.language {
                    settings.language = code;
                    settings.save();
                }
            });
            theme::vrule(ui, 50.0);
            theme::readout(ui, "Controls", |ui| {
                ui.add_space(4.0);
                theme::keys(
                    ui,
                    &[("LMB", "select"), ("RMB", "order"), ("MMB", "turn"), ("WASD", "move"), ("Wheel", "zoom"), ("Space", "system"), ("C", "free camera"), ("R", "research"), ("Enter", "chat")],
                );
            });
        });
    });
}

/// Colour swatches; returns the clicked one. `taken` colours cannot be picked.
fn colour_picker(ui: &mut egui::Ui, current: u8, taken: &[u8]) -> Option<u8> {
    theme::swatches(ui, current, taken, player_color32, PLAYER_COLORS.len() as u8)
}

/// A left-aligned name in a fixed-width cell (rows line up).
fn name_cell(ui: &mut egui::Ui, text: RichText) {
    ui.allocate_ui_with_layout(vec2(170.0, 30.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(170.0);
        ui.add(egui::Label::new(text).truncate());
    });
}

/// What a bot row asks for.
enum BotEdit {
    None,
    Changed,
    Remove,
}

/// One computer opponent: colour, name, difficulty, style, die, remove.
fn bot_row(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug + Copy, name: &str, color: u8, cfg: &mut BotConfig, editable: bool) -> BotEdit {
    let mut edit = BotEdit::None;
    ui.horizontal(|ui| {
        theme::swatch(ui, player_color32(color));
        name_cell(ui, theme::rich(name).color(PAPER));
        if editable {
            if combo(ui, (id, "d"), &mut cfg.difficulty, &BotDifficulty::ALL, BotDifficulty::label, BotDifficulty::describe, 100.0) {
                edit = BotEdit::Changed;
            }
            if combo(ui, (id, "s"), &mut cfg.style, &BotStyle::ALL, BotStyle::label, BotStyle::describe, 112.0) {
                edit = BotEdit::Changed;
            }
            if theme::dice(ui, "Random difficulty and style") {
                *cfg = random_bot();
                edit = BotEdit::Changed;
            }
            if theme::cross(ui, "Remove") {
                edit = BotEdit::Remove;
            }
        } else {
            theme::tag(ui, cfg.difficulty.label(), difficulty_color(cfg.difficulty)).tip(cfg.difficulty.describe());
            ui.label(theme::rich(cfg.style.label()).color(DIM)).tip(cfg.style.describe());
        }
    });
    edit
}

/// Add / roll / clear buttons and "set all" under a bot list. Returns true when `bots` changed.
fn bot_tools(ui: &mut egui::Ui, bots: &mut Vec<BotConfig>, room: usize) -> bool {
    let mut changed = false;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if smooth(ui, room > 0, egui::Button::new(tr("+  Add opponent")).min_size(vec2(0.0, 30.0)))
            .tip_disabled("Every seat is taken (8 players at most).")
            .clicked()
        {
            let cfg = bots.last().copied().unwrap_or_default();
            bots.push(cfg);
            changed = true;
        }
        let tip = "A random number of opponents with random difficulty and style";
        if theme::dice(ui, tip) | theme::button(ui, "Random opponents", 0.0, 30.0).tip(tip).clicked() {
            *bots = random_bots((bots.len() + room).min(5));
            changed = true;
        }
        if !bots.is_empty() && theme::button(ui, "Clear", 0.0, 30.0).clicked() {
            bots.clear();
            changed = true;
        }
    });
    if bots.len() > 1 {
        ui.horizontal(|ui| {
            ui.label(label("Set all"));
            let mut d = bots[0].difficulty;
            if combo(ui, "all_d", &mut d, &BotDifficulty::ALL, BotDifficulty::label, BotDifficulty::describe, 100.0) {
                bots.iter_mut().for_each(|b| b.difficulty = d);
                changed = true;
            }
            let mut s = bots[0].style;
            if combo(ui, "all_s", &mut s, &BotStyle::ALL, BotStyle::label, BotStyle::describe, 112.0) {
                bots.iter_mut().for_each(|b| b.style = s);
                changed = true;
            }
        });
    }
    changed
}

/// The colour the server will give each new bot (the host keeps its own).
fn predicted_bot_colors(host: u8, n: usize) -> Vec<u8> {
    let mut used = vec![host];
    let mut out = Vec::new();
    for i in 0..n {
        let pref = ((i + 1) % PLAYER_COLORS.len()) as u8;
        let c = if used.contains(&pref) { (0..PLAYER_COLORS.len() as u8).find(|c| !used.contains(c)).unwrap_or(0) } else { pref };
        used.push(c);
        out.push(c);
    }
    out
}

/// The label column of a settings grid.
fn grid_label(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.allocate_ui_with_layout(vec2(104.0, 30.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(104.0);
        ui.label(label(text))
    })
    .inner
}

/// The star-system settings (both the setup screen and the lobby). Returns true on a change.
fn system_settings(ui: &mut egui::Ui, s: &mut HostSetup, seed_text: &mut String, enabled: bool, seats: Option<(&mut u8, u8)>) -> bool {
    let mut changed = false;
    egui::Grid::new("system_settings").num_columns(3).spacing([12.0, 10.0]).show(ui, |ui| {
        grid_label(ui, "Size");
        changed |= choice(ui, &mut s.size, &SystemSize::ALL, SystemSize::label, enabled);
        if enabled && theme::dice(ui, "Random size") {
            s.size = pick(&SystemSize::ALL);
            changed = true;
        }
        ui.end_row();
        if let Some((seats, min)) = seats {
            grid_label(ui, "Seats").tip("Players in the match, humans and bots (bots give their seat to joining friends)");
            ui.add_enabled_ui(enabled, |ui| {
                changed |= ui.add(egui::Slider::new(seats, min.max(1)..=MatchSettings::MAX_PLAYERS)).changed();
            });
            if enabled && theme::dice(ui, "Random number of seats") {
                *seats = rand::random_range(min.max(2)..=MatchSettings::MAX_PLAYERS);
                changed = true;
            }
            ui.end_row();
        }
        grid_label(ui, "Resources").tip("How much every deposit holds");
        changed |= choice(ui, &mut s.abundance, &Abundance::ALL, Abundance::label, enabled);
        if enabled && theme::dice(ui, "Random resources") {
            s.abundance = pick(&Abundance::ALL);
            changed = true;
        }
        ui.end_row();
        grid_label(ui, "Start stock");
        changed |= choice(ui, &mut s.start, &StartResources::ALL, StartResources::label, enabled);
        if enabled && theme::dice(ui, "Random start stock") {
            s.start = pick(&StartResources::ALL);
            changed = true;
        }
        ui.end_row();
        grid_label(ui, "Seed").tip("The same seed and size always give the same star system");
        ui.horizontal(|ui| {
            let id = egui::Id::new("seed_text");
            if seed_text.parse::<u64>().ok() != Some(s.seed) && !ui.memory(|m| m.has_focus(id)) {
                *seed_text = s.seed.to_string();
            }
            let r = ui.add_enabled_ui(enabled, |ui| theme::field(ui, egui::TextEdit::singleline(seed_text).id(id).font(FontId::monospace(14.0)).desired_width(120.0))).inner;
            if r.lost_focus()
                && let Ok(v) = seed_text.trim().parse::<u64>()
                && v != s.seed
            {
                s.seed = v;
                changed = true;
            }
        });
        if enabled && theme::dice(ui, "New star system") {
            s.seed = random_seed();
            changed = true;
        }
        ui.end_row();
    });
    changed
}

#[allow(clippy::too_many_arguments)]
fn setup_screen(
    ctx: &egui::Context,
    skirmish: bool,
    settings: &mut Settings,
    state: &mut MenuUi,
    preview: &mut PreviewCache,
    net: &mut Net,
    hosted: &mut HostedServer,
    content: &Content,
    msg: &mut MenuMessage,
    screen: &mut MenuScreen,
) {
    let (width, wide) = page(ctx, 1300.0);
    let mut save = false;
    page_area(ctx, "setup", width, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                if skirmish {
                    page_head(ui, "Match setup", "Skirmish", "Pick a star system and your opponents. The match starts right away.");
                } else {
                    page_head(ui, "Match setup", "Host a game", "Set up the match; friends join your lobby before you start.");
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Max), |ui| {
                let tip = "Random star system, seats and opponents";
                if theme::button(ui, "Surprise me", 0.0, 30.0).tip(tip).clicked() | theme::dice(ui, tip) {
                    randomize_system(&mut settings.host);
                    settings.host.bots = random_bots(if skirmish { 5 } else { 4 });
                    if !skirmish {
                        let min = settings.host.bots.len() as u8 + 1;
                        settings.host.seats = rand::random_range(min.max(2)..=MatchSettings::MAX_PLAYERS.min(min + 3).max(min.max(2)));
                    }
                    save = true;
                }
            });
        });
        ui.add_space(22.0);
        let host_color = settings.color;
        two_columns(ui, wide, width, |ui, column, col| {
            if column == 0 {
                // --- Star system ---
                panel(ui, col, 0.0, |ui| {
                    theme::section(ui, "01", "Star system");
                    let size_hint = match settings.host.size {
                        SystemSize::Small => "One neutral planet per player — fast, early fights.",
                        SystemSize::Medium => "Two neutral planets per player.",
                        SystemSize::Large => "Three neutral planets per player — room to expand.",
                        SystemSize::Huge => "Four neutral planets per player — long games, big empires.",
                    };
                    ui.horizontal_top(|ui| {
                        let players = if skirmish { 1 + settings.host.bots.len() } else { settings.host.seats.max(1 + settings.host.bots.len() as u8) as usize };
                        let mut colors = vec![host_color];
                        colors.extend(predicted_bot_colors(host_color, settings.host.bots.len()));
                        let ms = settings.host.match_settings(players as u8);
                        system_preview(ui, preview, &ms, players, &colors, 210.0);
                        ui.add_space(14.0);
                        ui.vertical(|ui| {
                            ui.add_space(16.0);
                            ui.label(strong(settings.host.size.label(), 20.0));
                            ui.label(theme::rich(size_hint).color(PAPER));
                            ui.add_space(8.0);
                            ui.label(theme::rich("Rings mark the home worlds in their player's colour. Hover a planet for details.").small().color(DIM));
                        });
                    });
                    ui.add_space(12.0);
                    let min_seats = settings.host.bots.len() as u8 + 1;
                    let host = &mut settings.host;
                    let mut seats = host.seats.max(min_seats);
                    let seats_ref = if skirmish { None } else { Some((&mut seats, min_seats)) };
                    if system_settings(ui, host, &mut state.seed_text, true, seats_ref) {
                        save = true;
                    }
                    if !skirmish {
                        host.seats = seats;
                    }
                    ui.add_space(4.0);
                    ui.checkbox(&mut host.fixed_seed, tr("Keep this seed next time")).changed().then(|| save = true);
                });
            } else {
                // --- Opponents ---
                panel(ui, col, if !wide { 0.0 } else if skirmish { 470.0 } else { 516.0 }, |ui| {
                    theme::section(ui, "02", "Opponents");
                    ui.horizontal(|ui| {
                        theme::swatch(ui, player_color32(host_color));
                        name_cell(ui, theme::name(&settings.name, 16.0));
                        theme::tag(ui, "you", SIGNAL);
                    });
                    let colors = predicted_bot_colors(host_color, settings.host.bots.len());
                    let mut remove = None;
                    egui::ScrollArea::vertical().max_height(236.0).show(ui, |ui| {
                        for (i, cfg) in settings.host.bots.iter_mut().enumerate() {
                            match bot_row(ui, ("setup_bot", i), &trf!("Computer {}", i + 1), colors[i], cfg, true) {
                                BotEdit::Changed => save = true,
                                BotEdit::Remove => remove = Some(i),
                                BotEdit::None => {}
                            }
                        }
                        if settings.host.bots.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                theme::rich(if skirmish { "No opponents yet: a sandbox on your own. Add some!" } else { "No computer opponents: only humans will play." })
                                    .color(DIM),
                            );
                        }
                    });
                    if let Some(i) = remove {
                        settings.host.bots.remove(i);
                        save = true;
                    }
                    let room = (MatchSettings::MAX_PLAYERS as usize).saturating_sub(1 + settings.host.bots.len());
                    if bot_tools(ui, &mut settings.host.bots, room) {
                        save = true;
                    }
                    if let Some(cfg) = settings.host.bots.last() {
                        ui.add_space(10.0);
                        theme::hairline(ui);
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(caps(cfg.difficulty.label(), 11.5).color(difficulty_color(cfg.difficulty)));
                            ui.label(theme::rich(cfg.difficulty.describe()).small().color(DIM));
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(caps(cfg.style.label(), 11.5).color(PAPER));
                            ui.label(theme::rich(cfg.style.describe()).small().color(DIM));
                        });
                    }
                });
            }
        });
        // --- Network (hosting only) ---
        if !skirmish {
            ui.add_space(12.0);
            panel(ui, width - 38.0, 0.0, |ui| {
                theme::section(ui, "03", "Network");
                ui.horizontal(|ui| {
                    ui.label(label("Game name"));
                    let hint = trf!("{}'s game", settings.name);
                    if theme::field(ui, egui::TextEdit::singleline(&mut settings.host.server_name).hint_text(hint).desired_width(240.0).char_limit(32)).lost_focus() {
                        save = true;
                    }
                    ui.add_space(16.0);
                    ui.label(label("Port"));
                    theme::field(ui, egui::TextEdit::singleline(&mut state.port_text).font(FontId::monospace(14.0)).desired_width(70.0));
                    ui.add_space(16.0);
                    if ui.checkbox(&mut settings.host.lan, tr("Visible on the local network")).tip("Players on your network see the game in their list").changed() {
                        save = true;
                    }
                });
                let port = state.port_text.trim().parse::<u16>().unwrap_or(settings.port);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(label("Friends join with"));
                    match lan_address() {
                        Some(ip) => {
                            ui.label(mono(format!("{ip}:{port}"), 14.0).color(PAPER));
                            ui.label(theme::rich(trf!("(internet: your public IP, with port {} forwarded)", port)).small().color(DIM));
                        }
                        None => {
                            ui.label(theme::rich(trf!("your IP address and port {}", port)).color(PAPER));
                        }
                    }
                });
            });
        }
        let starting = match &net.status {
            NetStatus::Connecting(a) => Some(a.clone()),
            _ => None,
        };
        let back = page_foot(
            ui,
            "Back",
            |ui| {
                if let Some(a) = &starting {
                    ui.add(egui::Spinner::new().color(SIGNAL));
                    ui.label(theme::rich(trf!("Starting {} …", a)).color(DIM));
                }
                false
            },
            |ui| {
                let text = if skirmish { "Start skirmish" } else { "Open lobby" };
                if theme::primary(ui, text, 240.0, true).clicked() {
                    launch(skirmish, settings, state, net, hosted, content, msg);
                }
                if skirmish {
                    ui.add_space(10.0);
                    let text = match settings.host.bots.len() {
                        0 => "Sandbox: no opponents".to_string(),
                        1 => "1 opponent".to_string(),
                        n => trf!("{} opponents, every one against everyone", n),
                    };
                    ui.label(caps(text, 11.5).color(DIM));
                }
            },
        );
        if back {
            *screen = MenuScreen::Main;
        }
    });
    if save {
        settings.save();
    }
}

/// Starts the embedded server with the setup and connects to it.
fn launch(skirmish: bool, settings: &mut Settings, state: &MenuUi, net: &mut Net, hosted: &mut HostedServer, content: &Content, msg: &mut MenuMessage) {
    let bots = settings.host.bots.clone();
    let (bind, seats, name) = if skirmish {
        ("127.0.0.1:0".to_string(), (bots.len() + 1) as u8, "Skirmish".to_string())
    } else {
        let Ok(port) = state.port_text.trim().parse::<u16>() else {
            msg.0 = Some("The port must be a number between 1 and 65535.".into());
            return;
        };
        settings.port = port;
        let name = if settings.host.server_name.trim().is_empty() { format!("{}'s game", settings.name) } else { settings.host.server_name.trim().to_string() };
        (format!("0.0.0.0:{port}"), settings.host.seats.max(bots.len() as u8 + 1), name)
    };
    let config = cc_server::ServerConfig {
        bind,
        name,
        settings: Some(settings.host.match_settings(seats)),
        bots: Vec::new(),
        lan: !skirmish && settings.host.lan,
    };
    match hosted.start(config, content.0.clone()) {
        Ok(addr) => {
            settings.save();
            hosted.skirmish = skirmish;
            hosted.auto_start = skirmish;
            hosted.pending_bots = Some(bots);
            net.connect(addr.to_string());
        }
        Err(e) => msg.0 = Some(e),
    }
}

fn join_screen(ctx: &egui::Context, settings: &mut Settings, net: &mut Net, lan: &mut LanBrowser, screen: &mut MenuScreen, content: &Content) {
    let (width, _) = page(ctx, 1100.0);
    let mut join: Option<String> = None;
    page_area(ctx, "join", width, |ui| {
        page_head(ui, "Multiplayer", "Join a game", "Games on your network appear on their own; for the internet, enter the host's address.");
        ui.add_space(22.0);
        panel(ui, width - 38.0, 300.0, |ui| {
            theme::section_with(ui, "01", "On your network", |ui| {
                if theme::small_button(ui, "Refresh", PAPER).clicked() {
                    lan.refresh();
                }
                ui.label(caps("searching", 11.0).color(FAINT));
                ui.add(egui::Spinner::new().size(12.0).color(SIGNAL));
            });
            if let Some(e) = &lan.error {
                ui.label(theme::rich(e).color(WARN));
            }
            if lan.games.is_empty() {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.label(strong("No games found yet.", 18.0));
                    ui.add_space(4.0);
                    ui.label(theme::rich("The host needs \"Visible on the local network\" switched on, and both computers on the same network.").small().color(DIM));
                });
            } else {
                egui::Grid::new("lan_games").num_columns(7).spacing([22.0, 10.0]).min_col_width(40.0).show(ui, |ui| {
                    for h in ["Game", "Host", "Players", "System", "Status", "Ping", ""] {
                        ui.label(caps(h, 11.0).color(FAINT));
                    }
                    ui.end_row();
                    for g in &lan.games {
                        let i = &g.info;
                        let compatible = i.protocol == cc_protocol::PROTOCOL_VERSION && i.content_hash == content.0.hash;
                        let full = i.humans as usize >= i.max_players as usize;
                        ui.label(theme::name(&i.name, 16.0)).tip(g.addr.to_string());
                        ui.label(if i.host.is_empty() { "—".to_string() } else { i.host.clone() });
                        let bots = if i.bots > 0 { format!(" + {} {}", i.bots, tr(if i.bots == 1 { "bot" } else { "bots" })) } else { String::new() };
                        ui.label(mono(format!("{}{} / {}", i.humans, bots, i.max_players), 14.0))
                            .tip("Humans + computer opponents of all seats (a bot gives its seat to you)");
                        ui.label(i.size.label());
                        let (status, color) = if !compatible {
                            ("other version", BAD)
                        } else if i.in_match {
                            ("in a match", WARN)
                        } else if full {
                            ("full", WARN)
                        } else {
                            ("open", GOOD)
                        };
                        theme::tag(ui, status, color);
                        ui.label(mono(format!("{:.0} ms", g.ping_ms), 14.0).color(DIM));
                        if smooth(ui, compatible && !i.in_match && !full, egui::Button::new(tr("Join  →")).min_size(vec2(84.0, 30.0))).clicked() {
                            join = Some(g.addr.to_string());
                        }
                        ui.end_row();
                    }
                });
            }
        });
        ui.add_space(12.0);
        panel(ui, width - 38.0, 0.0, |ui| {
            theme::section(ui, "02", "Direct connect");
            ui.horizontal(|ui| {
                ui.label(label("Address"));
                let r = theme::field(
                    ui,
                    egui::TextEdit::singleline(&mut settings.address).hint_text(format!("192.168.1.20:{}", cc_protocol::DEFAULT_PORT)).font(FontId::monospace(14.0)).desired_width(260.0),
                );
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if theme::button(ui, "Join  →", 90.0, 30.0).clicked() || enter {
                    let mut a = settings.address.trim().to_string();
                    if !a.is_empty() {
                        if !a.contains(':') {
                            a = format!("{a}:{}", cc_protocol::DEFAULT_PORT);
                        }
                        join = Some(a);
                    }
                }
                ui.label(theme::rich(trf!("port {} if left out", cc_protocol::DEFAULT_PORT)).small().color(DIM));
            });
            if !settings.recent.is_empty() {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(label("Recent"));
                    ui.add_space(4.0);
                    let mut forget = None;
                    for a in &settings.recent {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if smooth(ui, true, egui::Button::new(mono(a, 13.5)).min_size(vec2(0.0, 30.0))).tip("Join again").clicked() {
                            join = Some(a.clone());
                        }
                        if theme::cross(ui, "Forget") {
                            forget = Some(a.clone());
                        }
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.add_space(10.0);
                    }
                    if let Some(f) = forget {
                        settings.recent.retain(|a| *a != f);
                        settings.save();
                    }
                });
            }
        });
        let back = page_foot(
            ui,
            "Back",
            |ui| {
                let mut cancel = false;
                if let NetStatus::Connecting(a) = &net.status {
                    ui.add(egui::Spinner::new().color(SIGNAL));
                    ui.label(theme::rich(trf!("Connecting to {} …", a)).color(DIM));
                    cancel = theme::button(ui, "Cancel", 0.0, 30.0).clicked();
                }
                if cancel {
                    net.disconnect();
                }
                false
            },
            |_| {},
        );
        if back {
            net.disconnect();
            *screen = MenuScreen::Main;
        }
    });
    if let Some(a) = join {
        settings.address = a.clone();
        settings.remember(&a);
        settings.save();
        net.connect(a);
    }
}

#[allow(clippy::too_many_arguments)]
fn lobby_screen(
    ctx: &egui::Context,
    net: &mut Net,
    hosted: &mut HostedServer,
    lobby: &LobbyRes,
    chat: &mut ChatLog,
    settings: &mut Settings,
    state: &mut MenuUi,
    screen: &mut MenuScreen,
    preview: &mut PreviewCache,
    dt: f32,
    sound: &mut Sound,
) {
    let Some(ls) = lobby.state.as_ref() else {
        egui::Area::new("lobby_wait".into()).anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().color(SIGNAL));
                ui.label(caps("Waiting for the lobby …", 13.0).color(DIM));
            });
        });
        return;
    };
    let me = net.me;
    let is_host = me == Some(ls.host);
    let (width, wide) = page(ctx, 1300.0);
    page_area(ctx, "lobby", width, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                page_head(ui, "Lobby", &net.server_name, "Everyone picks a colour; the host sets up the system and starts the match.");
            });
            if is_host
                && !hosted.skirmish
                && let Some(port) = hosted.port()
            {
                ui.with_layout(Layout::right_to_left(Align::Max), |ui| {
                    let addr = lan_address().map(|ip| format!("{ip}:{port}")).unwrap_or_else(|| trf!("port {}", port));
                    if theme::button(ui, "Copy", 0.0, 30.0).clicked() {
                        ui.ctx().copy_text(addr.clone());
                    }
                    theme::readout(ui, "Friends join with", |ui| {
                        ui.label(mono(addr.clone(), 17.0).color(PAPER));
                    });
                });
            }
        });
        ui.add_space(22.0);
        two_columns(ui, wide, width, |ui, column, col| {
            if column == 0 {
                // --- Players, bots and chat ---
                panel(ui, col, if wide { 492.0 } else { 0.0 }, |ui| {
                    let humans = ls.players.iter().filter(|p| p.bot.is_none()).count();
                    let bots: Vec<&cc_protocol::LobbyPlayer> = ls.players.iter().filter(|p| p.bot.is_some()).collect();
                    theme::section_with(ui, "01", "Players", |ui| {
                        ui.label(mono(format!("{} / {}", ls.players.len(), ls.settings.max_players), 13.0).color(DIM));
                    });
                    for p in ls.players.iter().filter(|p| p.bot.is_none()) {
                        ui.horizontal(|ui| {
                            theme::swatch(ui, player_color32(p.color));
                            let shown = if p.bot.is_some() { tr(&p.name).to_string() } else { p.name.clone() };
                            let name = if Some(p.id) == me { theme::name(shown, 16.0) } else { RichText::new(shown).color(PAPER) };
                            name_cell(ui, name);
                            if p.id == ls.host {
                                theme::tag(ui, "host", SIGNAL);
                            } else if p.ready {
                                theme::tag(ui, "ready", GOOD);
                            } else {
                                theme::tag(ui, "not ready", FAINT);
                            }
                            if is_host && Some(p.id) != me && theme::small_button(ui, "kick", BAD).clicked() {
                                net.send(ClientMsg::Lobby(LobbyCmd::Kick(p.id)));
                            }
                        });
                    }
                    // Bots: the host edits them in place.
                    let mut list: Vec<BotConfig> = bots.iter().filter_map(|b| b.bot).collect();
                    let mut changed = false;
                    let mut remove = None;
                    for (i, b) in bots.iter().enumerate() {
                        match bot_row(ui, ("lobby_bot", b.id), &b.name, b.color, &mut list[i], is_host) {
                            BotEdit::Changed => changed = true,
                            BotEdit::Remove => remove = Some(b.id),
                            BotEdit::None => {}
                        }
                    }
                    if is_host {
                        let room = (MatchSettings::MAX_PLAYERS as usize).saturating_sub(humans + list.len());
                        changed |= bot_tools(ui, &mut list, room);
                    }
                    if let Some(id) = remove {
                        net.send(ClientMsg::Lobby(LobbyCmd::Kick(id)));
                    } else if changed {
                        settings.host.bots = list.clone();
                        settings.save();
                        net.send(ClientMsg::Lobby(LobbyCmd::Bots(list)));
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(label("Your colour"));
                        ui.add_space(6.0);
                        let mine = ls.players.iter().find(|p| Some(p.id) == me).map(|p| p.color).unwrap_or(settings.color);
                        let taken: Vec<u8> = ls.players.iter().filter(|p| Some(p.id) != me).map(|p| p.color).collect();
                        if let Some(c) = colour_picker(ui, mine, &taken) {
                            settings.color = c;
                            settings.save();
                            net.send(ClientMsg::Lobby(LobbyCmd::SetColor(c)));
                        }
                    });
                    ui.add_space(14.0);
                    theme::section(ui, "02", "Chat");
                    egui::ScrollArea::vertical().max_height(130.0).stick_to_bottom(true).show(ui, |ui| {
                        ui.set_min_width(col - 40.0);
                        for line in &chat.lines {
                            let text = &line.text;
                            match line.from.and_then(|f| ls.players.iter().find(|p| p.id == f)) {
                                Some(p) => {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        ui.label(theme::rich(format!("{}:", p.name)).family(theme::semibold()).color(player_color32(p.color)));
                                        ui.label(theme::rich(text).color(PAPER));
                                    });
                                }
                                None => {
                                    ui.label(theme::rich(crate::i18n::tr_text(text)).color(DIM));
                                }
                            }
                        }
                    });
                    let resp = theme::field(ui, egui::TextEdit::singleline(&mut chat.input).hint_text(tr("Say something …")).desired_width(col - 40.0));
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !chat.input.trim().is_empty() {
                        net.send(ClientMsg::Lobby(LobbyCmd::Chat(std::mem::take(&mut chat.input))));
                        resp.request_focus();
                    }
                });
            } else {
                // --- Star system, or the arcade to pass the time ---
                panel(ui, col, if wide { 492.0 } else { 0.0 }, |ui| {
                    let mut tab = state.lobby_tab;
                    let name = if tab == LobbyTab::Arcade { "Arcade" } else { "Star system" };
                    theme::section_with(ui, "03", name, |ui| {
                        theme::segments(ui, &mut tab, &LobbyTab::ALL, LobbyTab::label, true);
                    });
                    state.lobby_tab = tab;
                    if tab == LobbyTab::Arcade {
                        let mine = ls.players.iter().find(|p| Some(p.id) == me).map(|p| p.color).unwrap_or(settings.color);
                        let out = arcade_ui(ui, &mut state.arcade, &mut settings.arcade_best, player_color32(mine), dt, if wide { 340.0 } else { 420.0 }, sound);
                        if out.save {
                            settings.save();
                        }
                        if let Some(line) = out.chat {
                            net.send(ClientMsg::Lobby(LobbyCmd::Chat(line)));
                        }
                        return;
                    }
                    let players = ls.players.len().max(1);
                    let colors: Vec<u8> = ls.players.iter().map(|p| p.color).collect();
                    ui.horizontal_top(|ui| {
                        system_preview(ui, preview, &ls.settings, players, &colors, 210.0);
                        ui.add_space(14.0);
                        ui.vertical(|ui| {
                            ui.add_space(16.0);
                            ui.label(strong(ls.settings.size.label(), 20.0));
                            summary(ui, ls);
                            if is_host {
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    let tip = "Random size, resources, start stock and seed";
                                    if theme::dice(ui, tip) | theme::button(ui, "Randomize the system", 0.0, 30.0).tip(tip).clicked() {
                                        let mut setup = settings.host.clone();
                                        randomize_system(&mut setup);
                                        let s = MatchSettings { seed: setup.seed, max_players: ls.settings.max_players, size: setup.size, abundance: setup.abundance, start: setup.start };
                                        net.send(ClientMsg::Lobby(LobbyCmd::Settings(s)));
                                    }
                                });
                            }
                        });
                    });
                    ui.add_space(12.0);
                    let mut setup = HostSetup { size: ls.settings.size, abundance: ls.settings.abundance, start: ls.settings.start, seed: ls.settings.seed, ..settings.host.clone() };
                    let mut seats = ls.settings.max_players;
                    let min = ls.players.iter().filter(|p| p.bot.is_none()).count() as u8;
                    let seats_ref = (!hosted.skirmish).then_some((&mut seats, min.max(1)));
                    if system_settings(ui, &mut setup, &mut state.seed_text, is_host, seats_ref) && is_host {
                        let s = MatchSettings { seed: setup.seed, max_players: seats, size: setup.size, abundance: setup.abundance, start: setup.start };
                        net.send(ClientMsg::Lobby(LobbyCmd::Settings(s)));
                        settings.host.size = setup.size;
                        settings.host.abundance = setup.abundance;
                        settings.host.start = setup.start;
                        settings.host.seed = setup.seed;
                        settings.save();
                    }
                });
            }
        });
        let leave = page_foot(
            ui,
            "Leave",
            |_| false,
            |ui| {
                if is_host {
                    let waiting: Vec<&str> = ls.players.iter().filter(|p| p.bot.is_none() && p.id != ls.host && !p.ready).map(|p| p.name.as_str()).collect();
                    if theme::primary(ui, "Start match", 240.0, true).clicked() {
                        net.send(ClientMsg::Lobby(LobbyCmd::Start));
                    }
                    if !waiting.is_empty() {
                        ui.add_space(10.0);
                        ui.label(theme::rich(trf!("Not ready: {}", waiting.join(", "))).color(WARN));
                    }
                } else {
                    let ready = ls.players.iter().find(|p| Some(p.id) == me).is_some_and(|p| p.ready);
                    let clicked = if ready { theme::button(ui, "Not ready", 200.0, 46.0).clicked() } else { theme::primary(ui, "Ready", 200.0, true).clicked() };
                    if clicked {
                        net.send(ClientMsg::Lobby(LobbyCmd::SetReady(!ready)));
                    }
                    ui.add_space(10.0);
                    ui.label(theme::rich("The host starts the match.").color(DIM));
                }
            },
        );
        if leave {
            net.disconnect();
            hosted.stop();
            *screen = MenuScreen::Main;
        }
    });
}

/// One line about the match about to start.
fn summary(ui: &mut egui::Ui, ls: &LobbyState) {
    let bots = ls.players.iter().filter(|p| p.bot.is_some()).count();
    let humans = ls.players.len() - bots;
    let open = (ls.settings.max_players as usize).saturating_sub(ls.players.len());
    let mut text = if humans == 1 { trf!("{} human", humans) } else { trf!("{} humans", humans) };
    if bots > 0 {
        text += &if bots == 1 { trf!(", {} computer opponent", bots) } else { trf!(", {} computer opponents", bots) };
    }
    if open > 0 {
        text += &if open == 1 { trf!(", {} open seat", open) } else { trf!(", {} open seats", open) };
    }
    ui.label(theme::rich(text).color(PAPER));
    if ls.players.len() < 2 {
        ui.label(theme::rich("Alone in the system: a sandbox without victory.").small().color(DIM));
    }
}

pub fn loading_ui(mut contexts: EguiContexts, time: Res<Time>, mres: Res<MatchRes>) -> Result {
    let ctx = contexts.ctx_mut()?;
    theme::shade(ctx, 0.85);
    egui::Area::new("loading".into()).anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
        ui.set_width(460.0);
        ui.vertical_centered(|ui| {
            ui.label(label("Loading"));
            ui.add_space(8.0);
            ui.label(title("Charting the", 34.0));
            ui.label(title("star system", 34.0).color(SIGNAL));
            ui.add_space(18.0);
            // An endless progress line: a signal segment sweeping over a hairline.
            let (r, _) = ui.allocate_exact_size(vec2(360.0, 3.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(r, 0.0, LINE);
            let t = (time.elapsed_secs() * 0.7).fract();
            let seg = 90.0;
            let x0 = r.left() - seg + (r.width() + seg) * t;
            let bar = egui::Rect::from_min_max(pos2(x0.max(r.left()), r.top()), pos2((x0 + seg).min(r.right()), r.bottom()));
            p.rect_filled(bar, 0.0, SIGNAL);
            ui.ctx().request_repaint();
        });
        if let Some(start) = &mres.start {
            ui.add_space(26.0);
            theme::hairline(ui);
            for p in &start.players {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    theme::swatch(ui, player_color32(p.color));
                    ui.label(RichText::new(if p.bot.is_some() { tr(&p.name) } else { &p.name }).family(theme::semibold()).color(PAPER));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| match p.bot {
                        Some(b) => {
                            ui.label(caps(b.style.label(), 11.0).color(DIM));
                            ui.label(caps(b.difficulty.label(), 11.0).color(difficulty_color(b.difficulty)));
                        }
                        None => {
                            ui.label(caps("human", 11.0).color(FAINT));
                        }
                    });
                });
                ui.add_space(4.0);
                theme::hairline(ui);
            }
        }
    });
    Ok(())
}
