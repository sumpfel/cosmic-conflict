//! Main menu, match setup (skirmish and hosting), the join screen with the LAN browser, the
//! lobby and the loading screen.
//!
//! Every setting of a match can be rolled with a 🎲 button, alone or all at once; the computer
//! opponents too (how many, how good, which style).

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use cc_core::PLAYER_COLORS;
use cc_core::settings::{Abundance, BotConfig, BotDifficulty, BotStyle, MatchSettings, StartResources, SystemSize};
use cc_protocol::{ClientMsg, LobbyCmd, LobbyState};
use egui::{Align, Align2, Color32, Layout, RichText, Stroke};

use super::{smooth, smooth_select};
use super::preview::{PreviewCache, system_preview};
use super::settings_window::SettingsWindow;
use super::{ACCENT, BAD, DIM, GOOD, PANEL, TEXT, panel_frame, player_color32};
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
}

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
    let mut job = egui::text::LayoutJob::default();
    let fmt = egui::TextFormat { font_id: egui::FontId::proportional(13.0), color: DIM.gamma_multiply(pulse), extra_letter_spacing: 4.0, ..Default::default() };
    job.append("CHARGING HYPERDRIVE", 0.0, fmt);
    let galley = p.layout_job(job);
    p.galley(c - egui::vec2(galley.size().x / 2.0, 22.0), galley, Color32::WHITE);
    let (w, y) = (180.0, c.y + 6.0);
    p.hline(c.x - w / 2.0..=c.x + w / 2.0, y, Stroke::new(1.0, Color32::from_white_alpha(24)));
    let x = c.x - w / 2.0 + w * ((now * 0.8).fract());
    let clip = p.with_clip_rect(egui::Rect::from_x_y_ranges(c.x - w / 2.0..=c.x + w / 2.0, y - 4.0..=y + 4.0));
    clip.hline(x - 40.0..=x, y, Stroke::new(1.5, ACCENT));
    clip.circle_filled(egui::pos2(x, y), 2.0, Color32::WHITE);
}

/// Seconds after the title starts until the menu slides in (the title decodes first).
const INTRO_MENU_DELAY: f32 = 1.7;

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

/// Ease-out cubic over `[0, 1]`.
fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

const WARN: Color32 = Color32::from_rgb(255, 190, 90);

/// Title block, `t` seconds into the title: both words decode letter by letter out of
/// scrambled glyphs with a red / cyan glitch split, a shockwave rings out when the last letter
/// locks, then a hairline draws itself in underneath and the tagline fades in.
fn title(ui: &mut egui::Ui, t: f32) {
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
    let mut n = 0usize;
    let mut word = |ui: &mut egui::Ui, text: &str, color: Color32| -> egui::Rect {
        // The same letters three times: red and cyan ghosts (same visibility), then the real one.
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
                (GLYPHS[k % GLYPHS.len()] as char, ACCENT.gamma_multiply(0.55))
            } else {
                (ch, Color32::TRANSPARENT)
            };
            for (job, tint) in jobs.iter_mut().zip(tints) {
                let c = match tint {
                    Some(_) if c == Color32::TRANSPARENT => c,
                    Some(tint) => tint.gamma_multiply(0.7 * glitch),
                    None => c,
                };
                let fmt = egui::TextFormat { font_id: egui::FontId::proportional(64.0), color: c, ..Default::default() };
                job.append(&glyph.to_string(), 0.0, fmt);
            }
            n += 1;
        }
        let [red, cyan, main] = jobs.map(|j| ui.painter().layout_job(j));
        let (rect, _) = ui.allocate_exact_size(main.size(), egui::Sense::hover());
        if glitch > 0.01 {
            let dx = glitch * 8.0;
            ui.painter().galley(rect.min + egui::vec2(dx + jitter, 0.0), red, Color32::WHITE);
            ui.painter().galley(rect.min - egui::vec2(dx - jitter, 0.0), cyan, Color32::WHITE);
        }
        ui.painter().galley(rect.min, main, Color32::WHITE);
        rect
    };
    let small = word(ui, "COSMIC", ACCENT);
    let big = word(ui, "CONFLICT", Color32::WHITE);
    // Shockwave from the title when it locks in.
    let wave = (t - locked) / 1.1;
    if (0.0..1.0).contains(&wave) {
        let centre = small.union(big).center();
        let r = ease(wave) * ui.ctx().content_rect().width() * 0.8;
        let fade = 1.0 - wave;
        let p = ui.ctx().layer_painter(egui::LayerId::background());
        p.circle_stroke(centre, r, Stroke::new(30.0 * fade, ACCENT.gamma_multiply(0.12 * fade)));
        p.circle_stroke(centre, r, Stroke::new(10.0 * fade, ACCENT.gamma_multiply(0.3 * fade)));
        p.circle_stroke(centre, r, Stroke::new(2.5 * fade, Color32::WHITE.gamma_multiply(0.9 * fade)));
    }
    let (x, y) = (big.left(), big.bottom() + 4.0);
    let w = big.width() * ease((t - 1.1) * 1.6);
    if w > 0.5 {
        ui.painter().hline(x..=x + w, y, Stroke::new(1.5, ACCENT));
        ui.painter().circle_filled(egui::pos2(x + w, y), 2.5, ACCENT);
    }
    ui.add_space(10.0);
    let tagline = DIM.gamma_multiply(ease((t - 1.6) * 2.0));
    ui.label(RichText::new("Every commander starts on a world of their own. Take the system.").size(16.0).color(tagline));
    ui.add_space(24.0);
}

/// A wide menu button with a title and a line of explanation. `appear` (0 → 1) slides it in
/// from the left during the intro.
fn menu_card(ui: &mut egui::Ui, icon: &str, text: &str, sub: &str, appear: f32) -> egui::Response {
    let size = egui::vec2(380.0, 62.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let a = ease(appear);
    let rect = rect.translate(egui::vec2((1.0 - a) * -40.0, 0.0));
    // Hover fades in and out (0 → 1 over 0.2 s) instead of switching at once.
    let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.2);
    let fill = Color32::from_rgba_premultiplied(10, 16, 28, 235).lerp_to_gamma(Color32::from_rgb(24, 46, 72), h);
    let stroke = Stroke::new(1.0 + 0.5 * h, Color32::from_rgba_premultiplied(90, 200, 255, 60).lerp_to_gamma(ACCENT, h));
    let mut p = ui.painter().clone();
    p.multiply_opacity(a);
    p.rect(rect, 6.0, fill, stroke, egui::StrokeKind::Inside);
    // An accent bar grows on the left edge and the content leans a little to the right.
    let bar = egui::Rect::from_center_size(egui::pos2(rect.left() + 2.5, rect.center().y), egui::vec2(3.0, (rect.height() - 16.0) * h));
    p.rect_filled(bar, 1.5, ACCENT.gamma_multiply(h));
    let lean = egui::vec2(5.0 * h, 0.0);
    p.text(rect.left_center() + egui::vec2(26.0, 0.0) + lean, Align2::CENTER_CENTER, icon, egui::FontId::proportional(24.0), TEXT.lerp_to_gamma(ACCENT, h));
    p.text(rect.left_top() + egui::vec2(52.0, 9.0) + lean, Align2::LEFT_TOP, text, egui::FontId::proportional(21.0), Color32::WHITE);
    p.text(rect.left_top() + egui::vec2(52.0, 36.0) + lean, Align2::LEFT_TOP, sub, egui::FontId::proportional(14.0), DIM.lerp_to_gamma(TEXT, h));
    // A band of light sweeps across the card as it arrives.
    let sweep = appear - 0.25;
    if (0.0..1.0).contains(&sweep) {
        let x = rect.left() + rect.width() * ease(sweep);
        let clip = p.with_clip_rect(rect);
        let glow = 1.0 - sweep;
        clip.rect_filled(egui::Rect::from_center_size(egui::pos2(x, rect.center().y), egui::vec2(40.0, rect.height())), 0.0, ACCENT.gamma_multiply(0.12 * glow));
        clip.rect_filled(egui::Rect::from_center_size(egui::pos2(x, rect.center().y), egui::vec2(2.0, rect.height())), 0.0, Color32::WHITE.gamma_multiply(0.8 * glow));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A framed panel of a fixed width whose contents are stacked vertically (frames inside a
/// horizontal row would otherwise lay their contents out in a row too).
fn panel<R>(ui: &mut egui::Ui, width: f32, min_height: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    panel_frame()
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
        let col = (total - 12.0) / 2.0 - 20.0;
        ui.horizontal_top(|ui| {
            f(ui, 0, col);
            f(ui, 1, col);
        });
    } else {
        f(ui, 0, total - 20.0);
        ui.add_space(8.0);
        f(ui, 1, total - 20.0);
    }
}

/// Page layout for the wide screens: width, and whether two columns fit.
fn page(ctx: &egui::Context, max: f32) -> (f32, bool) {
    let screen = ctx.content_rect().width();
    let width = (screen - 48.0).min(max);
    (width, width >= 980.0)
}

/// A page centred at the top of the screen that scrolls when the window is too low.
fn page_area(ctx: &egui::Context, id: &'static str, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    let height = ctx.content_rect().height() - 44.0;
    egui::Area::new(egui::Id::new(id)).anchor(Align2::CENTER_TOP, egui::vec2(0.0, 24.0)).show(ctx, |ui| {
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

fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(15.0).strong().color(ACCENT));
    ui.add_space(2.0);
}

fn dice(ui: &mut egui::Ui, tip: &str) -> bool {
    smooth(ui, true, egui::Button::new(RichText::new("🎲").size(18.0)).min_size(egui::vec2(30.0, 24.0))).on_hover_text(tip).clicked()
}

/// Segmented choice (one button per value).
fn choice<T: Copy + PartialEq>(ui: &mut egui::Ui, value: &mut T, all: &[T], label: fn(T) -> &'static str, enabled: bool) -> bool {
    let mut changed = false;
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for v in all {
                let sel = *v == *value;
                let text = RichText::new(label(*v)).color(if sel { Color32::WHITE } else { TEXT });
                if smooth_select(ui, sel, true, egui::Button::new(text).min_size(egui::vec2(62.0, 26.0))).clicked() && !sel {
                    *value = *v;
                    changed = true;
                }
            }
        });
    });
    changed
}

fn difficulty_color(d: BotDifficulty) -> Color32 {
    match d {
        BotDifficulty::Easy => GOOD,
        BotDifficulty::Normal => ACCENT,
        BotDifficulty::Hard => WARN,
        BotDifficulty::Brutal => BAD,
        BotDifficulty::Insane => Color32::from_rgb(220, 90, 255),
    }
}

fn combo<T: Copy + PartialEq>(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &mut T, all: &[T], label: fn(T) -> &'static str, tip: fn(T) -> &'static str, width: f32) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id).selected_text(label(*value)).width(width).show_ui(ui, |ui| {
        for v in all {
            if smooth_select(ui, *v == *value, false, egui::Button::new(label(*v))).on_hover_text(tip(*v)).clicked() && *v != *value {
                *value = *v;
                changed = true;
            }
        }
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
    let left = ctx.content_rect().width() * 0.06;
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
    hyperspace(&ctx, ti);
    let tt = ti - WARP_END - 0.15;
    let tm = tt - INTRO_MENU_DELAY;
    // The drop-out shakes the menu for a moment.
    let quake = (1.0 - ease((ti - WARP_END) / 0.7)) * 12.0 * f32::from(ti >= WARP_END);
    let shake = egui::vec2((ti * 91.0).sin(), (ti * 77.0).cos()) * quake;
    match *screen {
        MenuScreen::Main => {
            egui::Area::new("main_menu".into()).anchor(Align2::LEFT_TOP, egui::vec2(left, 70.0) + shake).show(&ctx, |ui| {
                title(ui, tt);
                ui.set_opacity(ease(tm * 3.0));
                panel(ui, 316.0, 0.0, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Commander");
                        if ui.add(egui::TextEdit::singleline(&mut settings.name).desired_width(200.0).char_limit(24)).lost_focus() {
                            settings.save();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Colour");
                        ui.add_space(14.0);
                        if colour_picker(ui, settings.color, &[]).is_some_and(|c| {
                            settings.color = c;
                            true
                        }) {
                            settings.save();
                        }
                    });
                });
                ui.add_space(14.0);
                if menu_card(ui, "▶", "Skirmish", "You against computer opponents", (tm - 0.15) * 2.5).clicked() {
                    *screen = MenuScreen::Skirmish;
                }
                ui.add_space(4.0);
                if menu_card(ui, "🖧", "Host multiplayer", "Open a lobby for friends — with or without bots", (tm - 0.23) * 2.5).clicked() {
                    state.port_text = settings.port.to_string();
                    *screen = MenuScreen::Host;
                }
                ui.add_space(4.0);
                if menu_card(ui, "🔍", "Join multiplayer", "Find games on your network or enter an address", (tm - 0.31) * 2.5).clicked() {
                    lan.refresh();
                    *screen = MenuScreen::Join;
                }
                ui.add_space(4.0);
                if menu_card(ui, "⚙", "Settings", "Graphics, sound, camera", (tm - 0.39) * 2.5).clicked() {
                    settings_window.open = !settings_window.open;
                }
                ui.add_space(4.0);
                if menu_card(ui, "🗙", "Quit", "Back to reality", (tm - 0.47) * 2.5).clicked() {
                    exit.write(AppExit::Success);
                }
                ui.add_space(24.0);
                ui.label(RichText::new("Controls: middle-drag / WASD rotate · wheel zoom · left select · right order").small().color(DIM));
                ui.label(RichText::new("Tab next planet · H home · Space system view · F focus selection · R research").small().color(DIM));
            });
        }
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
            setup_screen(&ctx, skirmish, &mut settings, &mut state, &mut preview, &mut net, &mut hosted, &content, &mut msg, &mut screen);
        }
        MenuScreen::Join => join_screen(&ctx, &mut settings, &mut net, &mut lan, &mut screen, &content),
        MenuScreen::Lobby => {
            lobby_screen(&ctx, &mut net, &mut hosted, &lobby, &mut chat, &mut settings, &mut state, &mut screen, &mut preview)
        }
    }
    if let Some(text) = msg.0.clone() {
        egui::Area::new("menu_error".into())
            .anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -40.0))
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                panel_frame().stroke(egui::Stroke::new(1.2, BAD)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(text).color(BAD));
                        if smooth(ui, true, egui::Button::new("OK")).clicked() {
                            msg.0 = None;
                        }
                    });
                });
            });
    }
    Ok(())
}

/// Colour dots; returns the clicked one. `taken` colours are dimmed and cannot be picked.
fn colour_picker(ui: &mut egui::Ui, current: u8, taken: &[u8]) -> Option<u8> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for i in 0..PLAYER_COLORS.len() as u8 {
            let is_taken = taken.contains(&i);
            let mine = i == current;
            let (r, resp) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
            // Selection and hover ease in and out.
            let sel = ui.ctx().animate_bool_with_time(resp.id.with("selected"), mine, 0.2);
            let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() && !is_taken && !mine, 0.15);
            let radius = 7.5 + 2.5 * sel + 1.0 * hov;
            ui.painter().circle_filled(r.center(), radius, player_color32(i).gamma_multiply(if is_taken { 0.25 } else { 1.0 }));
            if sel > 0.01 {
                ui.painter().circle_stroke(r.center(), radius + 1.0, Stroke::new(2.0 * sel, Color32::WHITE.gamma_multiply(sel)));
            }
            if hov > 0.01 {
                ui.painter().circle_stroke(r.center(), radius + 1.5, Stroke::new(1.0, Color32::from_white_alpha((140.0 * hov) as u8)));
            }
            if resp.clicked() && !is_taken && !mine {
                picked = Some(i);
            }
        }
    });
    picked
}

/// A left-aligned name in a fixed-width cell (rows line up).
fn name_cell(ui: &mut egui::Ui, text: RichText) {
    ui.allocate_ui_with_layout(egui::vec2(170.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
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

/// One computer opponent: colour, name, difficulty, style, dice, remove.
fn bot_row(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug + Copy, name: &str, color: u8, cfg: &mut BotConfig, editable: bool) -> BotEdit {
    let mut edit = BotEdit::None;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 6.0, player_color32(color));
        name_cell(ui, RichText::new(name).color(TEXT));
        if editable {
            if combo(ui, (id, "d"), &mut cfg.difficulty, &BotDifficulty::ALL, BotDifficulty::label, BotDifficulty::describe, 100.0) {
                edit = BotEdit::Changed;
            }
            if combo(ui, (id, "s"), &mut cfg.style, &BotStyle::ALL, BotStyle::label, BotStyle::describe, 112.0) {
                edit = BotEdit::Changed;
            }
            if dice(ui, "Random difficulty and style") {
                *cfg = random_bot();
                edit = BotEdit::Changed;
            }
            if smooth(ui, true, egui::Button::new(RichText::new("🗙").color(BAD)).min_size(egui::vec2(26.0, 24.0))).on_hover_text("Remove").clicked() {
                edit = BotEdit::Remove;
            }
        } else {
            ui.label(RichText::new(cfg.difficulty.label()).color(difficulty_color(cfg.difficulty))).on_hover_text(cfg.difficulty.describe());
            ui.label(RichText::new(cfg.style.label()).color(DIM)).on_hover_text(cfg.style.describe());
        }
    });
    edit
}

/// Add / roll / clear buttons and "set all" under a bot list. Returns true when `bots` changed.
fn bot_tools(ui: &mut egui::Ui, bots: &mut Vec<BotConfig>, room: usize) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        if smooth(ui, room > 0, egui::Button::new("+ Add opponent")).on_disabled_hover_text("Every seat is taken (8 players at most).").clicked() {
            let cfg = bots.last().copied().unwrap_or_default();
            bots.push(cfg);
            changed = true;
        }
        if smooth(ui, true, egui::Button::new("🎲 Random opponents"))
            .on_hover_text("A random number of opponents with random difficulty and style")
            .clicked()
        {
            *bots = random_bots((bots.len() + room).min(5));
            changed = true;
        }
        if !bots.is_empty() && smooth(ui, true, egui::Button::new("Clear")).clicked() {
            bots.clear();
            changed = true;
        }
    });
    if bots.len() > 1 {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Set all:").small().color(DIM));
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

/// The star-system settings (both the setup screen and the lobby). Returns true on a change.
fn system_settings(ui: &mut egui::Ui, s: &mut HostSetup, seed_text: &mut String, enabled: bool, seats: Option<(&mut u8, u8)>) -> bool {
    let mut changed = false;
    egui::Grid::new("system_settings").num_columns(3).spacing([10.0, 9.0]).show(ui, |ui| {
        ui.label("Size");
        changed |= choice(ui, &mut s.size, &SystemSize::ALL, SystemSize::label, enabled);
        if enabled && dice(ui, "Random size") {
            s.size = pick(&SystemSize::ALL);
            changed = true;
        }
        ui.end_row();
        if let Some((seats, min)) = seats {
            ui.label("Seats").on_hover_text("Players in the match, humans and bots (bots give their seat to joining friends)");
            ui.add_enabled_ui(enabled, |ui| {
                changed |= ui.add(egui::Slider::new(seats, min.max(1)..=MatchSettings::MAX_PLAYERS)).changed();
            });
            if enabled && dice(ui, "Random number of seats") {
                *seats = rand::random_range(min.max(2)..=MatchSettings::MAX_PLAYERS);
                changed = true;
            }
            ui.end_row();
        }
        ui.label("Resources").on_hover_text("How much every deposit holds");
        changed |= choice(ui, &mut s.abundance, &Abundance::ALL, Abundance::label, enabled);
        if enabled && dice(ui, "Random resources") {
            s.abundance = pick(&Abundance::ALL);
            changed = true;
        }
        ui.end_row();
        ui.label("Start stock");
        changed |= choice(ui, &mut s.start, &StartResources::ALL, StartResources::label, enabled);
        if enabled && dice(ui, "Random start stock") {
            s.start = pick(&StartResources::ALL);
            changed = true;
        }
        ui.end_row();
        ui.label("Seed").on_hover_text("The same seed and size always give the same star system");
        ui.horizontal(|ui| {
            let id = egui::Id::new("seed_text");
            if seed_text.parse::<u64>().ok() != Some(s.seed) && !ui.memory(|m| m.has_focus(id)) {
                *seed_text = s.seed.to_string();
            }
            let r = ui.add_enabled(enabled, egui::TextEdit::singleline(seed_text).id(id).desired_width(110.0));
            if r.lost_focus()
                && let Ok(v) = seed_text.trim().parse::<u64>()
                && v != s.seed
            {
                s.seed = v;
                changed = true;
            }
        });
        if enabled && dice(ui, "New star system") {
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
                let (t, sub) = if skirmish {
                    ("SKIRMISH", "Pick a star system and your opponents. The match starts right away.")
                } else {
                    ("HOST A GAME", "Set up the match; friends join your lobby before you start.")
                };
                ui.label(RichText::new(t).size(36.0).strong().color(ACCENT));
                ui.label(RichText::new(sub).color(DIM));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if smooth(ui, true, egui::Button::new(RichText::new("🎲  Surprise me").size(16.0)).min_size(egui::vec2(160.0, 34.0)))
                    .on_hover_text("Random star system, seats and opponents")
                    .clicked()
                {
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
        ui.add_space(10.0);
        let host_color = settings.color;
        two_columns(ui, wide, width, |ui, column, col| {
            if column == 0 {
            // --- Star system ---
            panel(ui, col, 0.0, |ui| {
                section_title(ui, "STAR SYSTEM");
                let size_hint = match settings.host.size {
                    SystemSize::Small => "Small: one neutral planet per player — fast, early fights.",
                    SystemSize::Medium => "Medium: two neutral planets per player.",
                    SystemSize::Large => "Large: three neutral planets per player — room to expand.",
                    SystemSize::Huge => "Huge: four neutral planets per player — long games, big empires.",
                };
                ui.horizontal_top(|ui| {
                    let players = if skirmish { 1 + settings.host.bots.len() } else { settings.host.seats.max(1 + settings.host.bots.len() as u8) as usize };
                    let mut colors = vec![host_color];
                    colors.extend(predicted_bot_colors(host_color, settings.host.bots.len()));
                    let ms = settings.host.match_settings(players as u8);
                    system_preview(ui, preview, &ms, players, &colors, 210.0);
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.add_space(20.0);
                        ui.label(RichText::new(size_hint).color(TEXT));
                        ui.add_space(6.0);
                        ui.label(RichText::new("Rings mark the home worlds in their player's colour. Hover a planet for details.").small().color(DIM));
                    });
                });
                ui.add_space(8.0);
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
                ui.checkbox(&mut host.fixed_seed, "Keep this seed next time").changed().then(|| save = true);
            });
            } else {
            // --- Opponents ---
            panel(ui, col, if !wide { 0.0 } else if skirmish { 448.0 } else { 494.0 }, |ui| {
                section_title(ui, "OPPONENTS");
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 6.0, player_color32(host_color));
                    ui.label(RichText::new(&settings.name).strong());
                    ui.label(RichText::new("you").small().color(ACCENT));
                });
                let colors = predicted_bot_colors(host_color, settings.host.bots.len());
                let mut remove = None;
                egui::ScrollArea::vertical().max_height(230.0).show(ui, |ui| {
                    for (i, cfg) in settings.host.bots.iter_mut().enumerate() {
                        match bot_row(ui, ("setup_bot", i), &format!("Computer {}", i + 1), colors[i], cfg, true) {
                            BotEdit::Changed => save = true,
                            BotEdit::Remove => remove = Some(i),
                            BotEdit::None => {}
                        }
                    }
                    if settings.host.bots.is_empty() {
                        ui.label(RichText::new(if skirmish {
                            "No opponents yet: a sandbox on your own. Add some!"
                        } else {
                            "No computer opponents: only humans will play."
                        }).italics().color(DIM));
                    }
                });
                if let Some(i) = remove {
                    settings.host.bots.remove(i);
                    save = true;
                }
                ui.add_space(4.0);
                let room = (MatchSettings::MAX_PLAYERS as usize).saturating_sub(1 + settings.host.bots.len());
                if bot_tools(ui, &mut settings.host.bots, room) {
                    save = true;
                }
                ui.add_space(6.0);
                if let Some(cfg) = settings.host.bots.last() {
                    ui.label(RichText::new(format!("{}: {}", cfg.difficulty.label(), cfg.difficulty.describe())).small().color(DIM));
                    ui.label(RichText::new(format!("{}: {}", cfg.style.label(), cfg.style.describe())).small().color(DIM));
                }
            });
            }
        });
        // --- Network (hosting only) ---
        if !skirmish {
            ui.add_space(8.0);
            panel(ui, width - 20.0, 0.0, |ui| {
                section_title(ui, "NETWORK");
                ui.horizontal(|ui| {
                    ui.label("Game name");
                    let hint = format!("{}'s game", settings.name);
                    if ui.add(egui::TextEdit::singleline(&mut settings.host.server_name).hint_text(hint).desired_width(220.0).char_limit(32)).lost_focus() {
                        save = true;
                    }
                    ui.add_space(12.0);
                    ui.label("Port");
                    ui.add(egui::TextEdit::singleline(&mut state.port_text).desired_width(70.0));
                    ui.add_space(12.0);
                    if ui.checkbox(&mut settings.host.lan, "Visible on the local network").on_hover_text("Players on your network see the game in their list").changed() {
                        save = true;
                    }
                });
                let port = state.port_text.trim().parse::<u16>().unwrap_or(settings.port);
                match lan_address() {
                    Some(ip) => {
                        ui.label(RichText::new(format!("Friends join with {ip}:{port} (internet: your public IP, with port {port} forwarded)")).small().color(DIM));
                    }
                    None => {
                        ui.label(RichText::new(format!("Friends join with your IP address and port {port}.")).small().color(DIM));
                    }
                }
            });
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if smooth(ui, true, egui::Button::new(RichText::new("Back").size(16.0)).min_size(egui::vec2(110.0, 36.0))).clicked() {
                *screen = MenuScreen::Main;
            }
            if let NetStatus::Connecting(a) = &net.status {
                ui.add(egui::Spinner::new());
                ui.label(format!("Starting {a} …"));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if skirmish { "Start skirmish  ▶" } else { "Open lobby  ▶" };
                let go = smooth(ui, true, egui::Button::new(RichText::new(label).size(18.0).strong().color(Color32::WHITE)).fill(Color32::from_rgb(28, 110, 70)).min_size(egui::vec2(210.0, 40.0)));
                if go.clicked() {
                    launch(skirmish, settings, state, net, hosted, content, msg);
                }
                if skirmish {
                    let n = settings.host.bots.len();
                    let text = match n {
                        0 => "Sandbox: no opponents".to_string(),
                        1 => "1 opponent".to_string(),
                        n => format!("{n} opponents, every one against everyone"),
                    };
                    ui.label(RichText::new(text).color(DIM));
                }
            });
        });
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
        ui.label(RichText::new("JOIN A GAME").size(36.0).strong().color(ACCENT));
        ui.label(RichText::new("Games on your network appear on their own; for the internet, enter the host's address.").color(DIM));
        ui.add_space(10.0);
        panel(ui, width - 20.0, 300.0, |ui| {
            ui.horizontal(|ui| {
                section_title(ui, "ON YOUR NETWORK");
                ui.add(egui::Spinner::new().size(12.0));
                ui.label(RichText::new("searching").small().color(DIM));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if smooth(ui, true, egui::Button::new("🔄 Refresh").small()).clicked() {
                        lan.refresh();
                    }
                });
            });
            if let Some(e) = &lan.error {
                ui.label(RichText::new(e).color(WARN));
            }
            ui.separator();
            if lan.games.is_empty() {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No games found yet.").size(17.0).color(TEXT));
                    ui.label(RichText::new("The host needs \"Visible on the local network\" switched on, and both computers on the same network.").small().color(DIM));
                });
            } else {
                egui::Grid::new("lan_games").num_columns(7).striped(true).spacing([18.0, 8.0]).min_col_width(40.0).show(ui, |ui| {
                    for h in ["Game", "Host", "Players", "System", "Status", "Ping", ""] {
                        ui.label(RichText::new(h).small().color(DIM));
                    }
                    ui.end_row();
                    for g in &lan.games {
                        let i = &g.info;
                        let compatible = i.protocol == cc_protocol::PROTOCOL_VERSION && i.content_hash == content.0.hash;
                        let full = i.humans as usize >= i.max_players as usize;
                        ui.label(RichText::new(&i.name).strong()).on_hover_text(g.addr.to_string());
                        ui.label(if i.host.is_empty() { "—".to_string() } else { i.host.clone() });
                        let bots = if i.bots > 0 { format!(" + {} bot{}", i.bots, if i.bots == 1 { "" } else { "s" }) } else { String::new() };
                        ui.label(format!("{}{} of {}", i.humans, bots, i.max_players))
                            .on_hover_text("Humans + computer opponents of all seats (a bot gives its seat to you)");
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
                        ui.label(RichText::new(status).color(color));
                        ui.label(format!("{:.0} ms", g.ping_ms));
                        if smooth(ui, compatible && !i.in_match && !full, egui::Button::new("Join")).clicked() {
                            join = Some(g.addr.to_string());
                        }
                        ui.end_row();
                    }
                });
            }
        });
        ui.add_space(8.0);
        panel(ui, width - 20.0, 0.0, |ui| {
            section_title(ui, "DIRECT CONNECT");
            ui.horizontal(|ui| {
                ui.label("Address");
                let r = ui.add(egui::TextEdit::singleline(&mut settings.address).hint_text(format!("192.168.1.20:{}", cc_protocol::DEFAULT_PORT)).desired_width(260.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if smooth(ui, true, egui::Button::new("Join").min_size(egui::vec2(80.0, 24.0))).clicked() || enter {
                    let mut a = settings.address.trim().to_string();
                    if !a.is_empty() {
                        if !a.contains(':') {
                            a = format!("{a}:{}", cc_protocol::DEFAULT_PORT);
                        }
                        join = Some(a);
                    }
                }
                ui.label(RichText::new(format!("port {} if left out", cc_protocol::DEFAULT_PORT)).small().color(DIM));
            });
            if !settings.recent.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Recent:").small().color(DIM));
                    let mut forget = None;
                    for a in &settings.recent {
                        if smooth(ui, true, egui::Button::new(a).small()).on_hover_text("Join again").clicked() {
                            join = Some(a.clone());
                        }
                        if smooth(ui, true, egui::Button::new(RichText::new("🗙").color(DIM)).small()).on_hover_text("Forget").clicked() {
                            forget = Some(a.clone());
                        }
                        ui.add_space(6.0);
                    }
                    if let Some(f) = forget {
                        settings.recent.retain(|a| *a != f);
                        settings.save();
                    }
                });
            }
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if smooth(ui, true, egui::Button::new(RichText::new("Back").size(16.0)).min_size(egui::vec2(110.0, 36.0))).clicked() {
                net.disconnect();
                *screen = MenuScreen::Main;
            }
            if let NetStatus::Connecting(a) = &net.status {
                ui.add(egui::Spinner::new());
                ui.label(format!("Connecting to {a} …"));
                if smooth(ui, true, egui::Button::new("Cancel")).clicked() {
                    net.disconnect();
                }
            }
        });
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
) {
    let Some(ls) = lobby.state.as_ref() else {
        egui::Area::new("lobby_wait".into()).anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new());
                ui.label("Waiting for the lobby …");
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
                ui.label(RichText::new("LOBBY").size(36.0).strong().color(ACCENT));
                ui.label(RichText::new(&net.server_name).color(DIM));
            });
            if is_host && !hosted.skirmish
                && let Some(port) = hosted.port()
            {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let addr = lan_address().map(|ip| format!("{ip}:{port}")).unwrap_or_else(|| format!("port {port}"));
                    if smooth(ui, true, egui::Button::new("Copy").small()).clicked() {
                        ui.ctx().copy_text(addr.clone());
                    }
                    ui.label(RichText::new(format!("Friends join with {addr}")).color(TEXT));
                });
            }
        });
        ui.add_space(10.0);
        two_columns(ui, wide, width, |ui, column, col| {
            if column == 0 {
            // --- Players, bots and chat ---
            panel(ui, col, if wide { 470.0 } else { 0.0 }, |ui| {
                let humans = ls.players.iter().filter(|p| p.bot.is_none()).count();
                let bots: Vec<&cc_protocol::LobbyPlayer> = ls.players.iter().filter(|p| p.bot.is_some()).collect();
                section_title(ui, &format!("PLAYERS  {}/{}", ls.players.len(), ls.settings.max_players));
                for p in ls.players.iter().filter(|p| p.bot.is_none()) {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), 6.0, player_color32(p.color));
                        let mut name = RichText::new(&p.name);
                        if Some(p.id) == me {
                            name = name.strong();
                        }
                        name_cell(ui, name);
                        if p.id == ls.host {
                            ui.label(RichText::new("host").small().color(ACCENT));
                        } else if p.ready {
                            ui.label(RichText::new("✔ ready").small().color(GOOD));
                        } else {
                            ui.label(RichText::new("not ready").small().color(DIM));
                        }
                        if is_host && Some(p.id) != me && smooth(ui, true, egui::Button::new("kick").small()).clicked() {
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
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Your colour");
                    let mine = ls.players.iter().find(|p| Some(p.id) == me).map(|p| p.color).unwrap_or(settings.color);
                    let taken: Vec<u8> = ls.players.iter().filter(|p| Some(p.id) != me).map(|p| p.color).collect();
                    if let Some(c) = colour_picker(ui, mine, &taken) {
                        settings.color = c;
                        settings.save();
                        net.send(ClientMsg::Lobby(LobbyCmd::SetColor(c)));
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical().max_height(130.0).stick_to_bottom(true).show(ui, |ui| {
                    ui.set_min_width(col - 40.0);
                    for line in &chat.lines {
                        let text = &line.text;
                        match line.from.and_then(|f| ls.players.iter().find(|p| p.id == f)) {
                            Some(p) => {
                                ui.label(RichText::new(format!("{}: {text}", p.name)).color(player_color32(p.color)));
                            }
                            None => {
                                ui.label(RichText::new(text).italics().color(DIM));
                            }
                        }
                    }
                });
                let resp = ui.add(egui::TextEdit::singleline(&mut chat.input).hint_text("Chat …").desired_width(col - 40.0));
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !chat.input.trim().is_empty() {
                    net.send(ClientMsg::Lobby(LobbyCmd::Chat(std::mem::take(&mut chat.input))));
                    resp.request_focus();
                }
            });
            } else {
            // --- Star system ---
            panel(ui, col, if wide { 470.0 } else { 0.0 }, |ui| {
                section_title(ui, "STAR SYSTEM");
                let players = ls.players.len().max(1);
                let colors: Vec<u8> = ls.players.iter().map(|p| p.color).collect();
                ui.horizontal_top(|ui| {
                    system_preview(ui, preview, &ls.settings, players, &colors, 210.0);
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.add_space(20.0);
                        summary(ui, ls);
                        if is_host {
                            ui.add_space(8.0);
                            if smooth(ui, true, egui::Button::new("🎲  Randomize the system")).clicked() {
                                let mut setup = settings.host.clone();
                                randomize_system(&mut setup);
                                let s = MatchSettings { seed: setup.seed, max_players: ls.settings.max_players, size: setup.size, abundance: setup.abundance, start: setup.start };
                                net.send(ClientMsg::Lobby(LobbyCmd::Settings(s)));
                            }
                        }
                    });
                });
                ui.add_space(8.0);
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
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if smooth(ui, true, egui::Button::new(RichText::new("Leave").size(16.0)).min_size(egui::vec2(110.0, 36.0))).clicked() {
                net.disconnect();
                hosted.stop();
                *screen = MenuScreen::Main;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if is_host {
                    let waiting: Vec<&str> = ls.players.iter().filter(|p| p.bot.is_none() && p.id != ls.host && !p.ready).map(|p| p.name.as_str()).collect();
                    let start = smooth(ui, true, egui::Button::new(RichText::new("Start match  ▶").size(18.0).strong().color(Color32::WHITE)).fill(Color32::from_rgb(28, 110, 70)).min_size(egui::vec2(210.0, 40.0)));
                    if start.clicked() {
                        net.send(ClientMsg::Lobby(LobbyCmd::Start));
                    }
                    if !waiting.is_empty() {
                        ui.label(RichText::new(format!("Not ready: {}", waiting.join(", "))).color(WARN));
                    }
                } else {
                    let ready = ls.players.iter().find(|p| Some(p.id) == me).is_some_and(|p| p.ready);
                    let (text, fill) = if ready { ("Not ready", PANEL) } else { ("Ready  ✔", Color32::from_rgb(28, 110, 70)) };
                    if smooth(ui, true, egui::Button::new(RichText::new(text).size(18.0).strong()).fill(fill).min_size(egui::vec2(190.0, 40.0))).clicked() {
                        net.send(ClientMsg::Lobby(LobbyCmd::SetReady(!ready)));
                    }
                    ui.label(RichText::new("The host starts the match.").color(DIM));
                }
            });
        });
    });
}

/// One line about the match about to start.
fn summary(ui: &mut egui::Ui, ls: &LobbyState) {
    let bots = ls.players.iter().filter(|p| p.bot.is_some()).count();
    let humans = ls.players.len() - bots;
    let open = (ls.settings.max_players as usize).saturating_sub(ls.players.len());
    let mut text = format!("{humans} human{}", if humans == 1 { "" } else { "s" });
    if bots > 0 {
        text += &format!(", {bots} computer opponent{}", if bots == 1 { "" } else { "s" });
    }
    if open > 0 {
        text += &format!(", {open} open seat{}", if open == 1 { "" } else { "s" });
    }
    ui.label(RichText::new(text).color(DIM));
    if ls.players.len() < 2 {
        ui.label(RichText::new("Alone in the system: a sandbox without victory.").small().color(DIM));
    }
}

pub fn loading_ui(mut contexts: EguiContexts, time: Res<Time>, mres: Res<MatchRes>) -> Result {
    let ctx = contexts.ctx_mut()?;
    egui::Area::new("loading".into()).anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
        ui.vertical_centered(|ui| {
            let dots = ".".repeat(1 + (time.elapsed_secs() * 2.0) as usize % 3);
            ui.label(RichText::new(format!("Charting the star system{dots}")).size(26.0).color(ACCENT));
            if let Some(start) = &mres.start {
                ui.add_space(14.0);
                for p in &start.players {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), 6.0, player_color32(p.color));
                        ui.label(RichText::new(&p.name).color(TEXT));
                        if let Some(b) = p.bot {
                            ui.label(RichText::new(format!("{} · {}", b.difficulty.label(), b.style.label())).small().color(difficulty_color(b.difficulty)));
                        }
                    });
                }
            }
        });
    });
    Ok(())
}
