//! In-game HUD: resources, camera buttons, selection panel with build / train / research
//! commands and unit stats, the research tree window, notices, box selection, planet labels and
//! the end-of-match screen.
//!
//! Who holds which planet is strategic information: the HUD never lists it. Planet labels show
//! only your own presence; you find the others by going there and looking.
//!
//! The look follows the website (see `theme`): a readout bar at the top, panels with crop marks,
//! monospace capitals for labels and numbers, orange for what you can do or are doing.

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use cc_core::content::{ArmorClass, Aura, BuildGroup, ContentDb, Cost, Sensors, Weapon};
use cc_core::research::{self, TechField, TechKind};
use cc_core::Amounts;
use cc_protocol::{ClientMsg, EntityId, GameCommand, LobbyCmd, MAX_RESEARCH_QUEUE, NO_PLANET};
use egui::{Align, Align2, Color32, FontId, Layout, Rect, RichText, Sense, Stroke, UiBuilder, pos2, vec2};

use super::settings_window::SettingsWindow;
use super::theme::{self, BAR_H, DIM, FAINT, INK, INK_2, INK_3, LINE, LINE_2, PANEL, PAPER, SIGNAL, TILE_W, TileInfo, WARN, caps, label, mono, strong, title};
use super::{BAD, GOOD, player_color32, res_color};
use crate::audio::{Sfx, Sound};
use crate::game::camera::OrbitCam;
use crate::game::first_person::{FirstPerson, FlightMode, Mode as FpMode};
use crate::game::input::{Drag, Placement, PlanetHover, SENSOR_COLORS, Selection, label_anchor, my_builders, sensor_ranges};
use crate::game::world::ClientWorld;
use crate::net::{ChatLine, ChatLog, HostedServer, MatchRes, Net, Notices};
use crate::{AppState, Content, MenuScreen};

#[derive(Resource, Default)]
pub struct HudState {
    menu_open: bool,
    research_open: bool,
    seen_notices: usize,
    chat_open: bool,
    /// Give the chat input keyboard focus on the next frame.
    chat_focus: bool,
    seen_chat: u64,
    started: bool,
    dev_selected: bool,
}

/// Seconds a chat line stays visible while the chat is closed.
const CHAT_FADE: f64 = 10.0;
const CHAT_WIDTH: f32 = 320.0;
const CHAT_RECENT: usize = 6;
/// Width of the selection panel's content.
const SEL_W: f32 = 624.0;
/// Width of the bars in the selection panel.
const BAR_W: f32 = 300.0;

fn chat_line(ui: &mut egui::Ui, world: &ClientWorld, line: &ChatLine, alpha: f32, backdrop: bool) {
    use egui::text::{LayoutJob, TextFormat};
    let background = if backdrop { INK.gamma_multiply(0.82 * alpha) } else { Color32::TRANSPARENT };
    let fmt = |font: FontId, color: Color32| TextFormat { font_id: font, color: color.gamma_multiply(alpha), background, expand_bg: 3.0, ..Default::default() };
    let mut job = LayoutJob::default();
    match line.from {
        Some(f) => {
            job.append(&format!("{} ", world.name_of(f)), 0.0, fmt(FontId::new(14.5, theme::semibold()), player_color32(world.color_of(f))));
            job.append(&line.text, 0.0, fmt(FontId::proportional(14.5), PAPER));
        }
        None => job.append(&line.text, 0.0, fmt(FontId::proportional(14.0), DIM)),
    }
    job.wrap.max_width = CHAT_WIDTH;
    ui.label(job);
}

/// Bottom-left chat. Closed: the last few lines fade out and clicks pass through.
/// Enter opens it with the full history and an input; Enter sends, Esc / click outside closes
/// (an unsent draft is kept).
fn chat_ui(ctx: &egui::Context, world: &ClientWorld, chat: &mut ChatLog, hud: &mut HudState, net: &Net, sound: &mut Sound, now: f64) {
    if chat.received != hud.seen_chat {
        if chat.lines.last().is_some_and(|l| l.from.is_some_and(|f| f != world.me)) {
            sound.ui(Sfx::Click);
        }
        hud.seen_chat = chat.received;
    }
    // `egui_wants_keyboard_input` is still last frame's state: no other text field has focus.
    if !hud.chat_open && !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
        hud.chat_open = true;
        hud.chat_focus = true;
    }
    let open = hud.chat_open;
    egui::Area::new("chat".into()).anchor(Align2::LEFT_BOTTOM, vec2(12.0, -12.0)).interactable(open).show(ctx, |ui| {
        if !open {
            ui.set_width(CHAT_WIDTH);
            ui.spacing_mut().item_spacing.y = 5.0;
            let start = chat.lines.len().saturating_sub(CHAT_RECENT);
            for line in chat.lines[start..].iter().filter(|l| now - l.at < CHAT_FADE) {
                let alpha = (CHAT_FADE - (now - line.at)).clamp(0.0, 1.0) as f32;
                chat_line(ui, world, line, alpha, true);
            }
            return;
        }
        theme::hud_panel(ui, |ui| {
            ui.set_width(CHAT_WIDTH);
            theme::section(ui, "", "Chat");
            egui::ScrollArea::vertical().max_height(220.0).stick_to_bottom(true).show(ui, |ui| {
                for line in &chat.lines {
                    chat_line(ui, world, line, 1.0, false);
                }
            });
            ui.add_space(4.0);
            let resp = theme::field(ui, egui::TextEdit::singleline(&mut chat.input).hint_text("Message to everyone …").desired_width(f32::INFINITY));
            if hud.chat_focus {
                resp.request_focus();
                hud.chat_focus = false;
            } else if resp.lost_focus() {
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !chat.input.trim().is_empty() {
                    net.send(ClientMsg::Lobby(LobbyCmd::Chat(std::mem::take(&mut chat.input))));
                }
                hud.chat_open = false;
            }
            ui.add_space(2.0);
            theme::keys(ui, &[("Enter", "send"), ("Esc", "close")]);
        });
    });
}

/// Where a tech stands for me.
#[derive(Clone, Debug, PartialEq)]
enum TechState {
    Done,
    /// Running in a lab (progress 0..1).
    Running(f32),
    Queued,
    /// Can be queued in this lab.
    Available(EntityId),
    /// Why not (missing prerequisite, no lab, full queues).
    Locked(String),
}

/// The state of `tech` and, if it can be started, the best lab for it (`prefer`: a selected lab).
fn tech_state(world: &ClientWorld, content: &ContentDb, tech: TechKind, prefer: Option<EntityId>) -> TechState {
    let mut done = vec![false; content.techs.len()];
    for t in world.my_techs() {
        if let Some(d) = done.get_mut(*t as usize) {
            *d = true;
        }
    }
    if done[tech as usize] {
        return TechState::Done;
    }
    let labs: Vec<&crate::game::world::BuildingView> = world
        .buildings
        .values()
        .filter(|b| b.snap.owner == world.me && b.snap.progress >= 1.0 && content.building(b.snap.kind).research)
        .collect();
    for b in &labs {
        if b.snap.research.first() == Some(&tech) {
            return TechState::Running(b.snap.research_progress);
        }
        if b.snap.research.contains(&tech) {
            return TechState::Queued;
        }
    }
    if labs.is_empty() {
        return TechState::Locked("Build a Research Lab first.".into());
    }
    // A lab whose queue (with the finished research) satisfies the prerequisites.
    let mut best: Option<(&crate::game::world::BuildingView, usize)> = None;
    let mut why = String::new();
    for b in &labs {
        if b.snap.research.len() >= MAX_RESEARCH_QUEUE {
            why = "All research queues are full.".into();
            continue;
        }
        match research::blocked(content, tech, &done, &b.snap.research) {
            None => {
                let score = b.snap.research.len() * 2 + usize::from(Some(b.snap.id) != prefer);
                if best.is_none_or(|(_, s)| score < s) {
                    best = Some((b, score));
                }
            }
            Some(w) => why = w,
        }
    }
    match best {
        Some((b, _)) => TechState::Available(b.snap.id),
        None => TechState::Locked(why),
    }
}

fn tech_tooltip(content: &ContentDb, tech: TechKind) -> String {
    let t = content.tech(tech);
    let mut s = format!("{} (tier {}, {:.0} s)\n{}", t.name, t.tier, t.time, t.description);
    for e in &t.effects {
        s.push_str(&format!("\n• {}", e.describe()));
    }
    let (units, buildings) = content.unlocked_by(tech);
    let names: Vec<&str> = units.iter().map(|u| content.unit(*u).name.as_str()).chain(buildings.iter().map(|b| content.building(*b).name.as_str())).collect();
    if !names.is_empty() {
        s.push_str(&format!("\nUnlocks: {}", names.join(", ")));
    }
    let req: Vec<&str> = content.tech_requires[tech as usize].iter().map(|r| content.tech(*r).name.as_str()).collect();
    if !req.is_empty() {
        s.push_str(&format!("\nRequires: {}", req.join(", ")));
    }
    s
}

fn armor_text(class: ArmorClass, armor: f32) -> String {
    format!("{} {:.0}", class.label(), armor)
}

fn weapon_text(w: &Weapon) -> String {
    let hits = match (w.ground, w.space) {
        (true, true) => "ground and ships",
        (true, false) => "ground",
        _ => "ships",
    };
    let mut s = format!("{} · {:.0} damage every {:.1} s · range {:.0} m", w.kind.label(), w.damage, w.cooldown, w.range);
    if w.splash > 0.0 {
        s.push_str(&format!(" · splash {:.1} m", w.splash));
    }
    s.push_str(&format!(" · hits {hits}"));
    s
}

fn aura_text(a: &Aura) -> String {
    let mut parts = Vec::new();
    if a.shield > 0.0 {
        parts.push(format!("+{:.0} shields (+{:.0}/s)", a.shield, a.shield_regen));
    }
    if a.repair > 0.0 {
        parts.push(format!("repairs {:.0} hp/s", a.repair));
    }
    format!("{} for own units and buildings within {:.0} m", parts.join(", "), a.radius)
}

/// A row of the stats table (website `.spec`): a small label and a value.
fn spec_row(ui: &mut egui::Ui, name: &str, value: RichText) {
    ui.allocate_ui_with_layout(vec2(82.0, 18.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(82.0);
        ui.label(caps(name, 10.5).color(FAINT));
    });
    ui.add(egui::Label::new(value.size(13.5)).wrap());
    ui.end_row();
}

/// The stats table of a unit or building.
fn spec_table(ui: &mut egui::Ui, id: &str, rows: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(4.0);
    egui::Grid::new(id).num_columns(2).spacing([8.0, 3.0]).max_col_width(SEL_W - 100.0).show(ui, rows);
}

fn sensor_value(ui: &mut egui::Ui, s: &Sensors) {
    ui.allocate_ui_with_layout(vec2(82.0, 18.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(82.0);
        ui.label(caps("Sensors", 10.5).color(FAINT));
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for ((name, c), range) in SENSOR_COLORS.iter().zip(sensor_ranges(s)) {
            if range > 0.0 {
                let col = Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8);
                ui.label(mono(format!("{} {range:.0} m", name.to_lowercase()), 12.5).color(col));
            }
        }
    });
    ui.end_row();
}

/// Why I cannot use something that needs these techs (first missing one).
fn missing_tech(world: &ClientWorld, content: &ContentDb, techs: &[TechKind]) -> Option<String> {
    techs.iter().find(|t| !world.has_tech(**t)).map(|t| format!("Requires research: {}.", content.tech(*t).name))
}

/// "2 × Stick" / "Stick" for an amount in milli-units.
fn item_label(content: &ContentDb, kind: cc_core::ItemKind, milli: u64) -> String {
    let units = milli as f32 / cc_core::item::MILLI;
    let name = &content.item(kind).name;
    if (units - 1.0).abs() < 1e-3 { name.clone() } else { format!("{units:.0} × {name}") }
}

fn item_color((r, g, b): (u8, u8, u8)) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// The cost as short labels ("M100"), red where the stock is short.
fn cost_parts(content: &ContentDb, cost: &Cost, stock: &Amounts) -> Vec<(String, Color32)> {
    content
        .resources()
        .filter(|(k, ..)| cost.amounts.get(*k) > 0)
        .map(|(k, item, color)| {
            let text = format!("{}{}", item.name.chars().next().unwrap_or('?'), cost.amounts.units(k) as u32);
            (text, if stock.get(k) >= cost.amounts.get(k) { item_color(color) } else { BAD })
        })
        .collect()
}

fn affordable(cost: &Cost, stock: &Amounts) -> bool {
    stock.missing(&cost.amounts).is_none()
}

/// The head of the selection panel: what it is and where, then the name; a tag on the right.
fn selection_head(ui: &mut egui::Ui, kicker: String, name: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(caps(kicker, 11.0).color(FAINT));
            ui.label(strong(name, 22.0));
        });
        ui.with_layout(Layout::right_to_left(Align::Min), right);
    });
    ui.add_space(4.0);
}

/// A group label inside the selection panel.
fn group_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(caps(text, 11.0).color(DIM));
    ui.add_space(1.0);
}

/// The colour of a notice line, by what it says (the same rules choose its sound).
fn notice_color(text: &str) -> Color32 {
    if text.ends_with("complete.") || text.contains("founded") {
        GOOD
    } else if text.ends_with("ready.") {
        SIGNAL
    } else if text.ends_with("destroyed.") {
        BAD
    } else {
        WARN
    }
}

// ------------------------------------------------------------------------------ research tree

const NODE_W: f32 = 178.0;
const NODE_H: f32 = 42.0;
/// Horizontal distance between tiers (the gap holds the connectors).
const TIER_W: f32 = 240.0;
const ROW_H: f32 = 52.0;
const LANE_GAP: f32 = 14.0;
const LANE_LABEL_W: f32 = 112.0;
const HEADER_H: f32 = 28.0;
/// Fill of a tech being researched (dark signal).
const RUNNING_FILL: Color32 = Color32::from_rgb(46, 30, 14);
const DONE_FILL: Color32 = Color32::from_rgb(24, 34, 26);

/// Node positions of the research tree: tiers from left to right, one lane per field; inside a
/// lane each tech sits near the row of its prerequisites so the paths stay short and straight.
struct TreeLayout {
    /// Top-left corner of every tech's node (relative to the tree's origin).
    pos: Vec<egui::Pos2>,
    /// (field, top, bottom) of every lane.
    lanes: Vec<(TechField, f32, f32)>,
    tiers: u8,
    size: egui::Vec2,
}

fn tree_layout(content: &ContentDb) -> TreeLayout {
    let n = content.techs.len();
    let tiers = content.techs.iter().map(|t| t.tier).max().unwrap_or(1);
    let mut row = vec![0.0f32; n];
    let mut pos = vec![egui::Pos2::ZERO; n];
    let mut lanes = Vec::new();
    let mut y = HEADER_H;
    for field in TechField::ALL {
        let mut rows = 0usize;
        let mut placed: Vec<TechKind> = Vec::new();
        for tier in 1..=tiers {
            // Desired row: the average row of the prerequisites in this lane.
            let mut col: Vec<(f32, TechKind)> = (0..n as TechKind)
                .filter(|t| content.tech(*t).field == field && content.tech(*t).tier == tier)
                .map(|t| {
                    let same: Vec<f32> = content.tech_requires[t as usize].iter().filter(|p| placed.contains(p)).map(|p| row[*p as usize]).collect();
                    let want = if same.is_empty() { -1.0 } else { same.iter().sum::<f32>() / same.len() as f32 };
                    (want, t)
                })
                .collect();
            col.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut next = 0.0f32;
            for (want, t) in col {
                let r = want.round().max(next);
                row[t as usize] = r;
                next = r + 1.0;
                placed.push(t);
            }
            rows = rows.max(next as usize);
        }
        if rows == 0 {
            continue;
        }
        for t in &placed {
            let tier = content.tech(*t).tier;
            pos[*t as usize] = egui::pos2(LANE_LABEL_W + (tier - 1) as f32 * TIER_W, y + row[*t as usize] * ROW_H + (ROW_H - NODE_H) / 2.0);
        }
        let bottom = y + rows as f32 * ROW_H;
        lanes.push((field, y, bottom));
        y = bottom + LANE_GAP;
    }
    let size = egui::vec2(LANE_LABEL_W + (tiers - 1) as f32 * TIER_W + NODE_W + 12.0, y);
    TreeLayout { pos, lanes, tiers, size }
}

/// Paints text segments one after another; returns the end x.
fn paint_segments(p: &egui::Painter, mut at: egui::Pos2, parts: &[(String, Color32)], size: f32) -> f32 {
    for (text, color) in parts {
        let g = theme::text_galley(p, text, FontId::monospace(size), 0.0);
        let w = g.size().x;
        p.galley(at, g, *color);
        at.x += w + 7.0;
    }
    at.x
}

/// Draws the tree; returns a click on a tech: (lab, tech, affordable).
fn research_tree(
    ui: &mut egui::Ui,
    tree: &TreeLayout,
    world: &ClientWorld,
    content: &ContentDb,
    stock: &Amounts,
    selected_lab: Option<EntityId>,
) -> Option<(EntityId, TechKind, bool)> {
    let (rect, _) = ui.allocate_exact_size(tree.size, egui::Sense::hover());
    let o = rect.min.to_vec2();
    let n = content.techs.len();
    let states: Vec<TechState> = (0..n as TechKind).map(|t| tech_state(world, content, t, selected_lab)).collect();
    let node = |t: usize| egui::Rect::from_min_size(tree.pos[t] + o, egui::vec2(NODE_W, NODE_H));
    let hovered = ui.input(|i| i.pointer.hover_pos()).and_then(|p| (0..n).find(|t| node(*t).contains(p)));
    // The hovered tech and everything it needs.
    let mut path = vec![false; n];
    if let Some(h) = hovered {
        let mut stack = vec![h];
        while let Some(t) = stack.pop() {
            if !path[t] {
                path[t] = true;
                stack.extend(content.tech_requires[t].iter().map(|r| *r as usize));
            }
        }
    }
    let p = ui.painter().clone();

    // Lanes (hairlines between them) and tier headers.
    for (i, (field, top, bottom)) in tree.lanes.iter().enumerate() {
        let band = egui::Rect::from_min_max(egui::pos2(rect.left(), top + o.y - LANE_GAP / 2.0), egui::pos2(rect.right(), bottom + o.y + LANE_GAP / 2.0));
        if i % 2 == 0 {
            p.rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(235, 231, 223, 5));
        }
        p.hline(band.x_range(), band.top(), Stroke::new(1.0, LINE));
        let y = (top + bottom) / 2.0 + o.y;
        let num = theme::caps_galley(&p, &format!("{:02}", i + 1), 11.0);
        let num_w = num.size().x;
        p.galley(egui::pos2(rect.left() + 8.0, y - num.size().y / 2.0), num, SIGNAL);
        let name = theme::caps_galley(&p, field.label(), 11.5);
        p.galley(egui::pos2(rect.left() + 14.0 + num_w, y - name.size().y / 2.0), name, DIM);
    }
    for tier in 1..=tree.tiers {
        let x = rect.left() + LANE_LABEL_W + (tier - 1) as f32 * TIER_W;
        let roman = ["I", "II", "III", "IV", "V", "VI"].get(tier as usize - 1).copied().unwrap_or("?");
        let g = theme::caps_galley(&p, &format!("Tier {roman}"), 11.0);
        p.galley(egui::pos2(x, rect.top() + 4.0), g, FAINT);
    }

    // Paths: prerequisite (right edge) → tech (left edge).
    let mut highlighted = Vec::new();
    for t in 0..n {
        for r in &content.tech_requires[t] {
            let r = *r as usize;
            let a = node(r).right_center();
            let b = node(t).left_center();
            let dx = ((b.x - a.x) * 0.5).max(30.0);
            let pts = [a, a + egui::vec2(dx, 0.0), b - egui::vec2(dx, 0.0), b];
            if path[t] && path[r] {
                highlighted.push(pts);
                continue;
            }
            let color = match (&states[r], &states[t]) {
                (TechState::Done, TechState::Done) => GOOD.gamma_multiply(0.45),
                (TechState::Done, _) => DIM.gamma_multiply(0.8),
                _ => LINE_2,
            };
            p.add(egui::epaint::CubicBezierShape::from_points_stroke(pts, false, Color32::TRANSPARENT, egui::Stroke::new(1.4, color)));
            p.rect_filled(egui::Rect::from_center_size(b, egui::vec2(4.0, 4.0)), 0.0, color);
        }
    }
    for pts in highlighted {
        p.add(egui::epaint::CubicBezierShape::from_points_stroke(pts, false, Color32::TRANSPARENT, egui::Stroke::new(2.5, SIGNAL)));
        p.rect_filled(egui::Rect::from_center_size(pts[3], egui::vec2(6.0, 6.0)), 0.0, SIGNAL);
    }

    // Nodes.
    let mut clicked = None;
    for t in 0..n {
        let r = node(t);
        let def = content.tech(t as TechKind);
        let hot = hovered == Some(t);
        let (fill, stroke, text) = match &states[t] {
            TechState::Done => (DONE_FILL, GOOD.gamma_multiply(0.7), PAPER),
            TechState::Running(_) => (RUNNING_FILL, SIGNAL, PAPER),
            TechState::Queued => (INK_3, SIGNAL.gamma_multiply(0.55), PAPER),
            TechState::Available(_) => (INK_3, if hot { PAPER } else { LINE_2 }, PAPER),
            TechState::Locked(_) => (INK, LINE, DIM),
        };
        let (width, stroke) = if path[t] { (2.0, SIGNAL) } else { (1.0, stroke) };
        p.rect_filled(r, 0.0, fill);
        p.rect_stroke(r, 0.0, egui::Stroke::new(width, stroke), egui::StrokeKind::Inside);
        let galley = theme::clipped_galley(&p, &def.name, FontId::new(13.5, theme::semibold()), NODE_W - 34.0);
        let name_h = galley.size().y;
        p.galley(r.left_top() + egui::vec2(8.0, 5.0), galley, text);
        let line = egui::pos2(r.left() + 8.0, r.top() + 8.0 + name_h);
        match &states[t] {
            TechState::Done => {
                p.galley(line, theme::caps_galley(&p, "researched", 10.5), GOOD);
            }
            TechState::Running(f) => {
                let bar = egui::Rect::from_min_size(egui::pos2(r.left(), r.bottom() - 3.0), egui::vec2(NODE_W * f.clamp(0.0, 1.0), 3.0));
                p.rect_filled(bar, 0.0, SIGNAL);
                let left = def.time * (1.0 - f);
                p.galley(line, theme::caps_galley(&p, &format!("{:.0} % · {:.0} s", f * 100.0, left), 10.5), SIGNAL);
            }
            TechState::Queued => {
                p.galley(line, theme::caps_galley(&p, "queued", 10.5), SIGNAL.gamma_multiply(0.8));
            }
            TechState::Available(_) | TechState::Locked(_) => {
                let locked = matches!(states[t], TechState::Locked(_));
                let mut parts = cost_parts(content, &def.cost, stock);
                parts.push((format!("{:.0}s", def.time), DIM));
                if locked {
                    parts.iter_mut().for_each(|p| p.1 = p.1.gamma_multiply(0.55));
                }
                paint_segments(&p, line, &parts, 11.0);
            }
        }
        // Unlocks: how many units / buildings, at the top right.
        let (u, b) = content.unlocked_by(t as TechKind);
        if !u.is_empty() || !b.is_empty() {
            let g = theme::caps_galley(&p, &format!("+{}", u.len() + b.len()), 10.5);
            p.galley(r.right_top() + egui::vec2(-7.0 - g.size().x, 6.0), g, if path[t] { SIGNAL } else { DIM });
        }
        let resp = ui.interact(r, ui.id().with(("tech", t)), egui::Sense::click());
        let mut tip = tech_tooltip(content, t as TechKind);
        if let TechState::Locked(why) = &states[t] {
            tip.push_str(&format!("\n\n{why}"));
        }
        let resp = resp.on_hover_text(tip);
        if let TechState::Available(lab) = states[t]
            && resp.clicked()
        {
            clicked = Some((lab, t as TechKind, affordable(&def.cost, stock)));
        }
        if matches!(states[t], TechState::Available(_)) {
            resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
    }
    clicked
}

// ------------------------------------------------------------------------------ the HUD

/// One cell of the top bar's readout: a small label with a colour square over a number.
fn stock_cell(ui: &mut egui::Ui, name: &str, swatch: Option<Color32>, value: &str, value_color: Color32, rate: Option<&str>) {
    let label_g = theme::caps_galley(ui.painter(), name, 10.5);
    let value_g = theme::text_galley(ui.painter(), value, FontId::monospace(18.0), 0.0);
    let rate_g = rate.map(|r| theme::text_galley(ui.painter(), r, FontId::monospace(11.5), 0.0));
    let content = value_g.size().x + rate_g.as_ref().map(|g| g.size().x + 7.0).unwrap_or(0.0);
    let w = (label_g.size().x + 12.0).max(content).max(78.0) + 30.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, BAR_H), Sense::hover());
    let p = ui.painter();
    let x = rect.left() + 15.0;
    let mut lx = x;
    if let Some(c) = swatch {
        p.rect_filled(Rect::from_min_size(pos2(x, rect.top() + 12.5), vec2(6.0, 6.0)), 0.0, c);
        lx += 11.0;
    }
    p.galley(pos2(lx, rect.top() + 15.5 - label_g.size().y / 2.0), label_g, FAINT);
    let value_top = rect.top() + 23.0;
    let value_w = value_g.size().x;
    let value_h = value_g.size().y;
    p.galley(pos2(x, value_top), value_g, value_color);
    if let Some(g) = rate_g {
        let y = value_top + value_h - g.size().y - 2.0;
        p.galley(pos2(x + value_w + 7.0, y), g, DIM);
    }
    p.vline(rect.right() - 0.5, rect.top() + 11.0..=rect.bottom() - 11.0, Stroke::new(1.0, LINE));
}

#[allow(clippy::too_many_arguments)]
pub fn hud_ui(
    mut contexts: EguiContexts,
    world: Option<Res<ClientWorld>>,
    content: Res<Content>,
    (mut net, mut hosted, mut chat): (ResMut<Net>, ResMut<HostedServer>, ResMut<ChatLog>),
    mres: Res<MatchRes>,
    mut notices: ResMut<Notices>,
    mut selection: ResMut<Selection>,
    mut placement: ResMut<Placement>,
    drag: Res<Drag>,
    mut orbit: Option<ResMut<OrbitCam>>,
    (mut hud, mut settings_window, mut fp): (ResMut<HudState>, ResMut<SettingsWindow>, ResMut<FirstPerson>),
    mut sound: ResMut<Sound>,
    time: Res<Time>,
    mut next: ResMut<NextState<AppState>>,
    mut screen: ResMut<MenuScreen>,
) -> Result {
    let ctx = contexts.ctx_mut()?.clone();
    let Some(world) = world else { return Ok(()) };
    let content: &ContentDb = &content.0;
    // Every planet has its own stock: the top bar and the build menu show the planet in view.
    let view_planet = orbit.as_ref().and_then(|o| o.focus).or(world.home_planet()).unwrap_or(0);
    let stock = &world.stock_at(view_planet);

    // Sounds for new notices.
    if notices.0.len() != hud.seen_notices {
        if let Some((last, _)) = notices.0.last() {
            if last.ends_with("complete.") || last.contains("founded") {
                sound.ui(Sfx::BuildingDone);
            } else if last.ends_with("ready.") {
                sound.ui(Sfx::UnitReady);
            } else if last.ends_with("destroyed.") {
                sound.ui(Sfx::Explosion);
            } else {
                sound.ui(Sfx::Error);
            }
        }
        hud.seen_notices = notices.0.len();
    }
    for n in notices.0.iter_mut() {
        n.1 -= time.delta_secs();
    }
    let before = notices.0.len();
    notices.0.retain(|n| n.1 > 0.0);
    if notices.0.len() != before {
        hud.seen_notices = notices.0.len();
    }

    if !hud.started {
        hud.started = true;
        // `CC_SHOWCASE=research` (dev helper) opens the research tree for screenshots.
        hud.research_open = std::env::var("CC_SHOWCASE").as_deref() == Ok("research");
    }
    // `CC_SELECT=<unit or building id>` (dev helper) selects my first one, e.g. for screenshots.
    if !hud.dev_selected
        && let Ok(id) = std::env::var("CC_SELECT")
    {
        let unit = content.unit_kind(&id);
        let building = content.building_kind(&id);
        let found = world
            .units
            .values()
            .find(|u| u.snap.owner == world.me && Some(u.snap.kind) == unit)
            .map(|u| u.snap.id)
            .or_else(|| world.buildings.values().find(|b| b.snap.owner == world.me && Some(b.snap.kind) == building).map(|b| b.snap.id));
        if let Some(e) = found {
            selection.0 = vec![e];
            hud.dev_selected = true;
        }
    }
    if !fp.in_body() && !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::R)) {
        hud.research_open = !hud.research_open;
    }

    // --- Top bar: a readout of the economy, links on the right ------------------------------
    let screen_rect = ctx.content_rect();
    egui::Area::new("top".into()).fixed_pos(screen_rect.min).show(&ctx, |ui| {
        let bar = Rect::from_min_size(screen_rect.min, vec2(screen_rect.width(), BAR_H));
        ui.painter().rect_filled(bar, 0.0, PANEL);
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, LINE));
        ui.scope_builder(UiBuilder::new().max_rect(bar.shrink2(vec2(10.0, 0.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (r, _) = ui.allocate_exact_size(vec2(44.0, BAR_H), Sense::hover());
            theme::brand_mark(ui.painter(), r.center(), 8.0);
            ui.painter().vline(r.right() - 0.5, r.top() + 11.0..=r.bottom() - 11.0, Stroke::new(1.0, LINE));
            if let Some(s) = world.my_stats() {
                if let Some(p) = world.system.planet(view_planet) {
                    stock_cell(ui, "Planet", None, &p.name, PAPER, None);
                }
                let income = world.income_at(view_planet);
                for (k, item, color) in content.resources() {
                    let rate = format!("+{:.1}/s", income.units(k));
                    stock_cell(ui, &item.name, Some(item_color(color)), &format!("{:.0}", stock.units(k)), PAPER, Some(&rate));
                }
                let (used, cap) = world.storage_at(content, view_planet);
                let full = cap > 0 && used as f32 > cap as f32 * 0.9;
                stock_cell(ui, "Storage", None, &format!("{:.1} / {:.1} t", used as f32 / 1e6, cap as f32 / 1e6), if full { BAD } else { PAPER }, None);
                let pc = if s.pop >= s.pop_cap { BAD } else { PAPER };
                stock_cell(ui, "Population", None, &format!("{} / {}", s.pop, s.pop_cap), pc, None);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if theme::nav_item(ui, "Menu", None, hud.menu_open, BAR_H).clicked() {
                    hud.menu_open = !hud.menu_open;
                }
                let done = world.my_techs().len();
                if theme::nav_item(ui, &format!("Research {done}/{}", content.techs.len()), Some("R"), hud.research_open, BAR_H).clicked() {
                    hud.research_open = !hud.research_open;
                }
                match fp.mode {
                    FpMode::Command => {
                        let tip = "Walk on the planet as your Commander: you spawn at your base. WASD walk, Shift sprint, Space jump, walk into walls to climb. Esc returns.";
                        if theme::nav_item(ui, "Commander", None, false, BAR_H).on_hover_text(tip).clicked() {
                            let planet = orbit.as_ref().and_then(|o| o.focus).or(world.home_planet()).unwrap_or(0);
                            fp.request_enter(&net, planet);
                            hud.research_open = false;
                            sound.ui(Sfx::Click);
                        }
                    }
                    FpMode::Entering { .. } => {
                        ui.add_space(12.0);
                        ui.label(caps("Stepping out …", 11.5).color(DIM));
                        ui.add_space(12.0);
                    }
                    FpMode::Flying | FpMode::Boarding { .. } | FpMode::Disembarking { .. } => {
                        ui.add_space(12.0);
                        ui.label(caps("Ship · Esc back to command", 11.5).color(SIGNAL));
                        ui.add_space(12.0);
                    }
                    FpMode::Walking => {
                        ui.add_space(12.0);
                        ui.label(caps("First person · Esc back to command", 11.5).color(SIGNAL));
                        ui.add_space(12.0);
                    }
                }
                ui.add_space(10.0);
                ui.label(caps(format!("{:.0} ms", net.ping_ms), 11.0).color(FAINT)).on_hover_text("Round trip to the server");
                ui.add_space(10.0);
            });
        });
    });

    // --- Camera: where you look, free flight, the whole system, home -------------------------
    if let Some(o) = orbit.as_mut()
        && fp.mode == FpMode::Command
    {
        egui::Area::new("camera_strip".into()).anchor(Align2::RIGHT_TOP, vec2(-12.0, BAR_H + 10.0)).show(&ctx, |ui| {
            panel_strip(ui, |ui| {
                let free = o.is_free();
                let planet = o.focus.and_then(|f| world.system.planet(f));
                theme::readout(ui, if free { "Free camera" } else { "Location" }, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        match planet {
                            Some(p) => {
                                ui.label(strong(&p.name, 16.0));
                                // Planet type with its pros and cons (`preview::planet_info`).
                                ui.label(caps(p.biome.label(), 10.5).color(DIM)).on_hover_text(super::preview::planet_info(p));
                            }
                            None => {
                                ui.label(strong(if free { "Deep space" } else { "System view" }, 16.0));
                            }
                        }
                    });
                });
                ui.add_space(14.0);
                let items = [("Free cam", "C", free), ("System", "Space", !free && o.focus.is_none()), ("Home", "H", false)];
                match theme::mode_cells(ui, &items) {
                    Some(0) => {
                        o.request_free_toggle();
                        sound.ui(Sfx::Click);
                    }
                    Some(1) => {
                        o.system_view();
                        sound.ui(Sfx::Click);
                    }
                    Some(_) => {
                        if let Some(h) = world.home_planet() {
                            o.focus_planet(&world.system, h);
                            sound.ui(Sfx::Click);
                        }
                    }
                    None => {}
                }
            });
        });
    }

    // --- Selection panel -------------------------------------------------------------------
    let sel: Vec<_> = selection.0.clone();
    egui::Area::new("selection".into()).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -12.0)).show(&ctx, |ui| {
        theme::hud_panel(ui, |ui| {
            ui.set_width(SEL_W);
            if let Some(kind) = placement.kind {
                let def = content.building(kind);
                selection_head(ui, "Placing".to_string(), &def.name, |_| {});
                theme::keys(ui, &[("LMB", "build here"), ("Shift", "keep placing"), ("RMB", "cancel"), ("Esc", "cancel")]);
                if let Some(p) = &placement.problem {
                    ui.add_space(2.0);
                    ui.label(RichText::new(p).color(BAD));
                }
                return;
            }
            if sel.is_empty() {
                ui.label(label("Nothing selected"));
                ui.add_space(4.0);
                theme::keys(ui, &[("LMB", "select"), ("Drag", "box select"), ("2× LMB", "all of a kind"), ("RMB", "move · attack · help build")]);
                theme::keys(
                    ui,
                    &[
                        ("WASD", "move"),
                        ("Q E", "turn"),
                        ("MMB", "turn & tilt"),
                        ("Wheel", "zoom"),
                        ("Ctrl+Wheel", "tilt"),
                        ("T", "view angle"),
                        ("Tab", "next planet"),
                        ("F", "focus selection"),
                        ("Enter", "chat"),
                    ],
                );
                ui.label(RichText::new("Click a planet to fly there.").small().color(DIM));
                return;
            }
            // A single building.
            if let [id] = sel.as_slice()
                && let Some(b) = world.buildings.get(id)
            {
                let def = content.building(b.snap.kind);
                let mine = b.snap.owner == world.me;
                let planet = &world.system.planets[b.snap.planet as usize].name;
                selection_head(ui, format!("{} · on {planet}", def.group.label()), &def.name, |ui| {
                    if !mine {
                        theme::tag(ui, world.name_of(b.snap.owner), player_color32(world.color_of(b.snap.owner)));
                    }
                });
                let st = world.stats_of(b.snap.owner).map(|s| s.building(b.snap.kind).clone());
                let max_hp = st.as_ref().map(|s| s.hp).unwrap_or(def.hp);
                if b.snap.progress < 1.0 {
                    theme::stat_bar(ui, "Build", b.snap.progress, WARN, format!("{:.0} %", b.snap.progress * 100.0), BAR_W);
                } else {
                    theme::stat_bar(ui, "Hull", b.snap.hp / max_hp, GOOD, format!("{:.0} / {:.0}", b.snap.hp, max_hp), BAR_W);
                }
                if let Some(st) = &st
                    && (st.shield > 0.0 || b.snap.shield > 0.5)
                {
                    let cap = st.shield.max(b.snap.shield);
                    let text = if st.shield > 0.0 { format!("{:.0} / {:.0}", b.snap.shield, cap) } else { format!("{:.0} (generator)", b.snap.shield) };
                    theme::stat_bar(ui, "Shield", b.snap.shield / cap, Color32::from_rgb(96, 150, 236), text, BAR_W);
                }
                ui.add_space(2.0);
                ui.label(RichText::new(&def.description).small().color(DIM));
                if let Some(st) = &st {
                    spec_table(ui, "building_spec", |ui| {
                        spec_row(ui, "Armour", RichText::new(armor_text(def.armor_class, st.armor)).color(PAPER));
                        if st.shield > 0.0 {
                            spec_row(ui, "Shield", RichText::new(format!("{:.0}, +{:.0}/s", st.shield, st.shield_regen)).color(PAPER));
                        }
                        if let Some(w) = &st.weapon {
                            spec_row(ui, "Weapon", RichText::new(weapon_text(w)).color(PAPER));
                        }
                        if let Some(a) = &st.aura {
                            spec_row(ui, "Field", RichText::new(aura_text(a)).color(Color32::from_rgb(130, 196, 240)));
                        }
                        sensor_value(ui, &st.sensors);
                        if let Some(d) = world.system.deposits.iter().find(|d| def.extracts && d.planet == b.snap.planet && Vec3::from_array(b.snap.dir).dot(d.dir) > 0.99995) {
                            spec_row(ui, "Deposit", mono(format!("{} {:.0} left", d.kind.label(), world.deposits[d.id as usize]), 13.0).color(res_color(d.kind)));
                        }
                    });
                }
                if mine && b.snap.progress >= 1.0 {
                    // Training and research are paid from the stock of this building's planet.
                    let stock = &world.stock_at(b.snap.planet);
                    let trains = &content.building_trains[b.snap.kind as usize];
                    if !trains.is_empty() {
                        group_label(ui, "Train");
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for k in trains.iter().filter(|k| !content.unit(**k).obsolete) {
                                let u = content.unit(*k);
                                let locked = missing_tech(&world, content, &content.unit_tech[*k as usize]);
                                let can = affordable(&u.cost, stock) && b.snap.queue.len() < 5 && locked.is_none();
                                let tip = match &locked {
                                    Some(why) => format!("{}\n{why}", u.description),
                                    None => u.description.clone(),
                                };
                                let parts = cost_parts(content, &u.cost, stock);
                                let info = if locked.is_some() { TileInfo::Locked } else { TileInfo::Cost(&parts) };
                                let tile = theme::tile(ui, &u.name, info, can, TILE_W);
                                if tile.on_hover_text(&tip).clicked() {
                                    net.command(GameCommand::Train { building: b.snap.id, kind: *k });
                                }
                            }
                        });
                    }
                    if !b.snap.queue.is_empty() {
                        group_label(ui, "Queue");
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for (i, k) in b.snap.queue.iter().enumerate() {
                                let name = &content.unit(*k).name;
                                if i == 0 {
                                    theme::progress_cell(ui, name, b.snap.train_progress, SIGNAL, 170.0);
                                } else {
                                    theme::queue_cell(ui, name, 110.0);
                                }
                            }
                            if theme::small_button(ui, "cancel last", DIM).clicked() {
                                net.command(GameCommand::CancelTrain { building: b.snap.id });
                            }
                        });
                    }
                    if def.research {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(caps("Research", 11.0).color(DIM));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if theme::small_button(ui, "Open research tree  R", PAPER).clicked() {
                                    hud.research_open = true;
                                }
                            });
                        });
                        if !b.snap.research.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                for (i, t) in b.snap.research.iter().enumerate() {
                                    let name = &content.tech(*t).name;
                                    if i == 0 {
                                        theme::progress_cell(ui, name, b.snap.research_progress, SIGNAL, 190.0);
                                    } else {
                                        theme::queue_cell(ui, name, 130.0);
                                    }
                                }
                                if theme::small_button(ui, "cancel last", DIM).clicked() {
                                    net.command(GameCommand::CancelResearch { building: b.snap.id });
                                }
                            });
                        }
                        // What this lab can start now, cheapest tiers first.
                        let mut avail: Vec<TechKind> = (0..content.techs.len() as TechKind)
                            .filter(|t| tech_state(&world, content, *t, Some(b.snap.id)) == TechState::Available(b.snap.id))
                            .collect();
                        avail.sort_by_key(|t| (content.tech(*t).tier, content.tech(*t).field));
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical().max_height(118.0).show(ui, |ui| {
                            ui.set_max_width(SEL_W);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                for t in avail {
                                    let def = content.tech(t);
                                    let mut parts = cost_parts(content, &def.cost, stock);
                                    parts.push((format!("{:.0}s", def.time), DIM));
                                    let tile = theme::tile(ui, &def.name, TileInfo::Cost(&parts), affordable(&def.cost, stock), TILE_W);
                                    if tile.on_hover_text(tech_tooltip(content, t)).clicked() {
                                        net.command(GameCommand::Research { building: b.snap.id, tech: t });
                                    }
                                }
                            });
                        });
                    }
                }
                if mine {
                    ui.add_space(4.0);
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        if theme::small_button(ui, "Demolish", BAD).clicked() {
                            net.command(GameCommand::Demolish { building: b.snap.id });
                            selection.0.clear();
                        }
                    });
                }
                return;
            }
            // Units.
            let units: Vec<_> = sel.iter().filter_map(|id| world.units.get(id)).collect();
            if units.is_empty() {
                return;
            }
            let mut groups: BTreeMap<u16, (usize, f32, f32)> = BTreeMap::new();
            for u in &units {
                let max = world.stats_of(u.snap.owner).map(|s| s.unit(u.snap.kind).hp).unwrap_or(content.unit(u.snap.kind).hp);
                let g = groups.entry(u.snap.kind).or_default();
                g.0 += 1;
                g.1 += u.snap.hp;
                g.2 += max;
            }
            let first = units[0];
            let mine = first.snap.owner == world.me;
            if units.len() == 1 {
                let def = content.unit(first.snap.kind);
                let place = if first.snap.planet == NO_PLANET {
                    "in space".to_string()
                } else {
                    format!("on {}", world.system.planets[first.snap.planet as usize].name)
                };
                let kind = if def.domain == cc_core::content::Domain::Space { "Ship" } else { "Unit" };
                selection_head(ui, format!("{kind} · {place}"), &def.name, |ui| {
                    theme::tag(ui, &format!("{:?}", first.snap.activity), DIM);
                    if !mine {
                        ui.add_space(6.0);
                        theme::tag(ui, world.name_of(first.snap.owner), player_color32(world.color_of(first.snap.owner)));
                    }
                });
                let st = world.stats_of(first.snap.owner).map(|s| s.unit(first.snap.kind).clone());
                let max_hp = st.as_ref().map(|s| s.hp).unwrap_or(def.hp);
                theme::stat_bar(ui, "Hull", first.snap.hp / max_hp, GOOD, format!("{:.0} / {:.0}", first.snap.hp, max_hp), BAR_W);
                if let Some(st) = &st
                    && (st.shield > 0.0 || first.snap.shield > 0.5)
                {
                    let cap = st.shield.max(first.snap.shield);
                    let text = if st.shield > 0.0 { format!("{:.0} / {:.0}", first.snap.shield, cap) } else { format!("{:.0} (generator)", first.snap.shield) };
                    theme::stat_bar(ui, "Shield", first.snap.shield / cap, Color32::from_rgb(96, 150, 236), text, BAR_W);
                }
                ui.add_space(2.0);
                ui.label(RichText::new(&def.description).small().color(DIM));
                if let Some(st) = &st {
                    spec_table(ui, "unit_spec", |ui| {
                        spec_row(ui, "Armour", RichText::new(armor_text(def.armor_class, st.armor)).color(PAPER));
                        if st.shield > 0.0 {
                            spec_row(ui, "Shield", RichText::new(format!("{:.0}, +{:.0}/s", st.shield, st.shield_regen)).color(PAPER));
                        }
                        spec_row(ui, "Speed", mono(format!("{:.1} m/s", st.speed), 13.0).color(PAPER));
                        if let Some(w) = &st.weapon {
                            spec_row(ui, "Weapon", RichText::new(weapon_text(w)).color(PAPER));
                        }
                        if let Some(a) = &st.aura {
                            spec_row(ui, "Field", RichText::new(aura_text(a)).color(Color32::from_rgb(130, 196, 240)));
                        }
                        if def.stealth {
                            spec_row(
                                ui,
                                "Cloak",
                                RichText::new("Enemy weapons need a detector in range (firing reveals it briefly). Holds fire unless ordered to attack.").color(Color32::from_rgb(178, 150, 255)),
                            );
                        }
                        sensor_value(ui, &st.sensors);
                    });
                }
            } else {
                ui.label(caps(format!("{} units", units.len()), 11.0).color(FAINT));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for (k, (n, hp, max)) in &groups {
                        let (r, _) = ui.allocate_exact_size(vec2(148.0, 44.0), Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(r, 0.0, INK_2);
                        p.rect_stroke(r, 0.0, Stroke::new(1.0, LINE_2), egui::StrokeKind::Inside);
                        let count = theme::text_galley(p, &format!("{n}×"), FontId::monospace(15.0), 0.0);
                        let cw = count.size().x;
                        p.galley(pos2(r.left() + 8.0, r.top() + 6.0), count, SIGNAL);
                        let name = theme::clipped_galley(p, &content.unit(*k).name, FontId::new(13.5, theme::semibold()), r.width() - cw - 22.0);
                        p.galley(pos2(r.left() + 14.0 + cw, r.top() + 7.0), name, PAPER);
                        let frac = (hp / max).clamp(0.0, 1.0);
                        let track = Rect::from_min_size(pos2(r.left() + 8.0, r.bottom() - 11.0), vec2(r.width() - 16.0, 4.0));
                        p.rect_filled(track, 0.0, LINE);
                        p.rect_filled(Rect::from_min_size(track.min, vec2(track.width() * frac, 4.0)), 0.0, GOOD);
                    }
                });
            }
            if !mine {
                return;
            }
            // Build menu of the selected builders.
            let builders = my_builders(&world, content, &selection, None);
            if !builders.is_empty() {
                // Built on the planet the builders stand on, paid from its stock.
                let builder_planet = world.units[&builders[0]].snap.planet;
                let stock = &if builder_planet == NO_PLANET { stock.clone() } else { world.stock_at(builder_planet) };
                let mut kinds: Vec<u16> = Vec::new();
                for id in &builders {
                    for k in &content.unit_builds[world.units[id].snap.kind as usize] {
                        if !kinds.contains(k) {
                            kinds.push(*k);
                        }
                    }
                }
                ui.add_space(6.0);
                theme::hairline(ui);
                egui::ScrollArea::vertical().max_height(268.0).show(ui, |ui| {
                    ui.set_max_width(SEL_W);
                    for group in BuildGroup::ALL {
                        let in_group: Vec<u16> = kinds.iter().copied().filter(|k| content.building(*k).group == group && !content.building(*k).obsolete).collect();
                        if in_group.is_empty() {
                            continue;
                        }
                        group_label(ui, group.label());
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for k in in_group {
                                let b = content.building(k);
                                let missing = content.building_requires[k as usize]
                                    .iter()
                                    .find(|r| !world.buildings.values().any(|x| x.snap.owner == world.me && x.snap.kind == **r && x.snap.progress >= 1.0))
                                    .map(|r| format!("Requires a finished {}.", content.building(*r).name))
                                    .or_else(|| missing_tech(&world, content, &content.building_tech[k as usize]));
                                let can = affordable(&b.cost, stock) && missing.is_none();
                                let tip = match &missing {
                                    Some(why) => format!("{}\n{why}", b.description),
                                    None => b.description.clone(),
                                };
                                let parts = cost_parts(content, &b.cost, stock);
                                let info = if missing.is_some() { TileInfo::Locked } else { TileInfo::Cost(&parts) };
                                if theme::tile(ui, &b.name, info, can, TILE_W).on_hover_text(&tip).clicked() {
                                    placement.kind = Some(k);
                                }
                            }
                        });
                    }
                });
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::small_button(ui, "Stop", PAPER).clicked() {
                    net.command(GameCommand::Stop { units: sel.clone() });
                }
                if first.snap.planet != NO_PLANET
                    && let Some(o) = orbit.as_mut()
                    && theme::small_button(ui, "Focus  F", PAPER).clicked()
                {
                    o.focus_planet(&world.system, first.snap.planet);
                    o.look_at_dir(first.up);
                }
            });
        });
    });

    // --- Chat ------------------------------------------------------------------------------
    chat_ui(&ctx, &world, &mut chat, &mut hud, &net, &mut sound, time.elapsed_secs_f64());

    // --- Research tree ---------------------------------------------------------------------
    if hud.research_open {
        let selected_lab = sel.first().copied().filter(|id| world.buildings.get(id).is_some_and(|b| content.building(b.snap.kind).research));
        let tree = tree_layout(content);
        let mut open = true;
        let mut clicked: Option<(EntityId, TechKind, bool)> = None;
        let screen_w = screen_rect.width();
        egui::Window::new(caps("Research", 12.5).color(DIM))
            .id(egui::Id::new("research_window"))
            .frame(egui::Frame::window(&ctx.global_style()).fill(INK))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .min_width((screen_w - 60.0).min(tree.size.x + 30.0))
            .default_height((screen_rect.height() - 300.0).clamp(300.0, tree.size.y + 80.0))
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -20.0))
            .show(&ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Click a tech to research it (in the selected lab if it can). Hover shows its path and details.").small().color(DIM));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        for (c, t) in [(FAINT, "locked"), (PAPER, "available"), (SIGNAL, "in progress"), (GOOD, "researched")] {
                            theme::tag(ui, t, c);
                        }
                    });
                });
                ui.add_space(4.0);
                egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    let lab_stock = selected_lab.and_then(|id| world.buildings.get(&id)).map(|b| world.stock_at(b.snap.planet)).unwrap_or_else(|| stock.clone());
                    clicked = research_tree(ui, &tree, &world, content, &lab_stock, selected_lab);
                });
            });
        if let Some((lab, tech, can_pay)) = clicked {
            if can_pay {
                net.command(GameCommand::Research { building: lab, tech });
                sound.ui(Sfx::Click);
            } else {
                sound.ui(Sfx::Error);
            }
        }
        if !open {
            hud.research_open = false;
        }
    }

    // --- First person: crosshair, controls, health ------------------------------------------
    if fp.walking() {
        let c = screen_rect.center();
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, "crosshair".into()));
        let s = Stroke::new(1.5, Color32::from_white_alpha(220));
        for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
            p.line_segment([c + d * 4.0, c + d * 10.0], s);
        }
        egui::Area::new("fp_hint".into()).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -24.0)).show(&ctx, |ui| {
            theme::hud_panel(ui, |ui| {
                ui.set_width(520.0);
                if let Some(u) = fp.avatar().and_then(|id| world.units.get(&id)) {
                    let max = world.stats_of(world.me).map(|s| s.unit(u.snap.kind).hp).unwrap_or(content.unit(u.snap.kind).hp);
                    let f = (u.snap.hp / max).clamp(0.0, 1.0);
                    theme::stat_bar(ui, "Commander", f, if f > 0.35 { GOOD } else { BAD }, format!("{:.0} / {:.0}", u.snap.hp, max), 300.0);
                }
                if fp.near_ship {
                    ui.horizontal(|ui| {
                        theme::key(ui, "E");
                        ui.label(strong("Board your ship", 15.0).color(SIGNAL));
                    });
                }
                // What the eyes are aimed at, and what is in the hand.
                if let Some(pile) = fp.aimed().and_then(|id| world.piles.get(&id)) {
                    let names: Vec<String> = pile.snap.items.iter().map(|(k, n)| item_label(content, k, n)).collect();
                    ui.horizontal(|ui| {
                        theme::key(ui, "Click");
                        ui.label(strong(format!("Pick up {}", names.join(", ")), 15.0).color(SIGNAL));
                    });
                }
                if !fp.bag_open
                    && let Some(b) = fp.near_store().and_then(|id| world.buildings.get(&id))
                {
                    ui.horizontal(|ui| {
                        theme::key(ui, "Tab");
                        ui.label(strong(format!("Open the {}", content.building(b.snap.kind).name), 15.0).color(SIGNAL));
                    });
                }
                if let Some(item) = world.my_stats().and_then(|s| s.hand)
                    && content.item(item).weapon.is_some()
                {
                    ui.horizontal(|ui| {
                        theme::key(ui, "Left click");
                        ui.label(strong(format!("Fire the {} (hold for automatic)", content.item(item).name), 15.0).color(SIGNAL));
                    });
                }
                if let Some(item) = world.my_stats().and_then(|s| s.hand) {
                    ui.horizontal(|ui| {
                        theme::key(ui, "Right click");
                        ui.label(strong(format!("Throw away {}", content.item(item).name), 15.0).color(PAPER));
                    });
                }
                if fp.climbing {
                    ui.label(caps("climbing", 11.0).color(SIGNAL));
                }
                theme::keys(ui, &[("WASD", "walk"), ("Shift", "sprint"), ("Space", "jump"), ("Tab", "bag"), ("Esc", "back")]);
                ui.label(RichText::new("Walk into a wall to climb it.").small().color(DIM));
            });
        });
    }
    // --- Bag window (Tab / I in first person) -----------------------------------------------
    if fp.walking() && fp.bag_open {
        let bag = world.my_stats().map(|s| (s.bag.clone(), s.hand)).unwrap_or_default();
        let mut open = true;
        egui::Window::new(caps("Bag", 12.5).color(DIM))
            .id(egui::Id::new("bag_window"))
            .frame(egui::Frame::window(&ctx.global_style()).fill(INK))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::RIGHT_CENTER, vec2(-24.0, 0.0))
            .show(&ctx, |ui| {
                ui.set_width(360.0);
                let used = bag.0.mass(&content.items) as f32;
                let cap = bag.0.max_mass.map(|m| m as f32);
                match cap {
                    Some(cap) => theme::stat_bar(ui, "Load", (used / cap).clamp(0.0, 1.0), SIGNAL, format!("{:.1} / {:.1} kg", used / 1000.0, cap / 1000.0), 220.0),
                    None => {
                        ui.label(mono(format!("{:.1} kg", used / 1000.0), 13.0).color(PAPER));
                    }
                }
                ui.add_space(6.0);
                theme::hairline(ui);
                if bag.0.items.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Empty. Click items on the ground to pick them up.").color(DIM));
                }
                let store = fp.near_store().and_then(|id| world.buildings.get(&id));
                for (kind, amount) in bag.0.items.iter() {
                    let held = bag.1 == Some(kind);
                    ui.horizontal(|ui| {
                        ui.label(strong(item_label(content, kind, amount), 15.0).color(if held { SIGNAL } else { PAPER }));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::small_button(ui, "Throw", BAD).clicked() {
                                net.command(GameCommand::Drop { item: kind, amount: cc_core::item::MILLI as u64, dir: fp.throw_spot() });
                            }
                            if held {
                                theme::tag(ui, "in hand", SIGNAL);
                            } else if theme::small_button(ui, "Hold", PAPER).clicked() {
                                net.command(GameCommand::Hold { item: Some(kind) });
                            }
                            if let Some(b) = store
                                && theme::small_button(ui, "Store", PAPER).on_hover_text("Put all of it into the storage").clicked()
                            {
                                net.command(GameCommand::Deposit { building: b.snap.id, item: kind, amount });
                            }
                        });
                    });
                }
                if bag.1.is_some() {
                    ui.add_space(6.0);
                    if theme::small_button(ui, "Empty hand", DIM).clicked() {
                        net.command(GameCommand::Hold { item: None });
                    }
                }
                // The storage building next to me: what is in it, and buttons to move things.
                if let Some(b) = store {
                    let def = content.building(b.snap.kind);
                    let cap = def.storage.as_ref().map_or(0.0, |s| s.capacity * 1000.0);
                    let inside: f32 = b.snap.items.iter().map(|(k, v)| (v * content.item(k).mass / cc_core::item::MILLI as u64) as f32).sum();
                    ui.add_space(10.0);
                    theme::hairline(ui);
                    group_label(ui, &def.name);
                    theme::stat_bar(ui, "Stored", if cap > 0.0 { (inside / cap).clamp(0.0, 1.0) } else { 0.0 }, SIGNAL, format!("{:.1} / {:.1} t", inside / 1e6, cap / 1e6), 220.0);
                    if b.snap.items.is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new("Empty. Put things in from your bag.").color(DIM));
                    }
                    for (kind, amount) in b.snap.items.iter() {
                        ui.horizontal(|ui| {
                            ui.label(strong(item_label(content, kind, amount), 15.0).color(PAPER));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                for (label, take) in [("All", amount), ("10", 10 * cc_core::item::MILLI as u64), ("1", cc_core::item::MILLI as u64)] {
                                    if theme::small_button(ui, label, PAPER).on_hover_text("Take into the bag").clicked() {
                                        net.command(GameCommand::Withdraw { building: b.snap.id, item: kind, amount: take });
                                    }
                                }
                            });
                        });
                    }
                }
                ui.add_space(4.0);
                ui.label(RichText::new("Tab or Esc closes the bag.").small().color(FAINT));
            });
        if !open {
            fp.bag_open = false;
        }
    }
    if let Some(s) = fp.ship_hud() {
        egui::Area::new("ship_hud".into()).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -24.0)).show(&ctx, |ui| {
            theme::hud_panel(ui, |ui| {
                ui.set_width(560.0);
                if let Some(u) = world.units.get(&s.ship) {
                    let max = world.stats_of(world.me).map(|st| st.unit(u.snap.kind).hp).unwrap_or(content.unit(u.snap.kind).hp);
                    let f = (u.snap.hp / max).clamp(0.0, 1.0);
                    theme::stat_bar(ui, "Skiff", f, if f > 0.35 { GOOD } else { BAD }, format!("{:.0} / {:.0}", u.snap.hp, max), 300.0);
                }
                let (mode, keys): (&str, &[(&str, &str)]) = match s.mode {
                    FlightMode::Level => ("Level", &[("E", "up"), ("Q", "down"), ("WASD", "tilt"), ("Mouse", "turn")]),
                    FlightMode::Race => ("Race", &[("Q E", "yaw"), ("A D", "roll"), ("W S", "pitch"), ("Wheel", "throttle")]),
                };
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    theme::tag(ui, mode, SIGNAL);
                    ui.add_space(8.0);
                    ui.label(caps("Speed", 10.5).color(FAINT));
                    ui.label(mono(format!("{:.0} m/s", s.speed), 15.0).color(PAPER));
                    ui.add_space(8.0);
                    ui.label(caps("Alt", 10.5).color(FAINT));
                    ui.label(mono(format!("{:.0} m", s.altitude), 15.0).color(PAPER));
                });
                if s.mode == FlightMode::Race {
                    theme::stat_bar(ui, "Throttle", s.throttle, SIGNAL, format!("{:.0} %", s.throttle * 100.0), 200.0);
                }
                theme::keys(ui, keys);
                let out = if s.landed { ("F", "step out") } else { ("—", "land to step out") };
                theme::keys(ui, &[("R", "switch mode"), out, ("Esc", "command")]);
            });
        });
    }

    // --- Notices: right edge, under the camera strip, newest first --------------------------
    egui::Area::new("notices".into()).anchor(Align2::RIGHT_TOP, vec2(-12.0, BAR_H + 68.0)).interactable(false).show(&ctx, |ui| {
        ui.with_layout(Layout::top_down(Align::Max), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (text, life) in notices.0.iter().rev() {
                let a = life.clamp(0.0, 1.0);
                let g = theme::text_galley(ui.painter(), text, FontId::proportional(14.5), 0.0);
                let (r, _) = ui.allocate_exact_size(g.size() + vec2(28.0, 14.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(r, 0.0, PANEL.gamma_multiply(a));
                p.rect_stroke(r, 0.0, Stroke::new(1.0, LINE.gamma_multiply(a)), egui::StrokeKind::Inside);
                p.rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, notice_color(text).gamma_multiply(a));
                p.galley(pos2(r.left() + 15.0, r.center().y - g.size().y / 2.0), g, PAPER.gamma_multiply(a));
            }
        });
    });

    // --- Box selection ---------------------------------------------------------------------
    if drag.is_box()
        && let Some(start) = drag.start
    {
        // Window pixels -> egui points (the interface is zoomed).
        let z = ctx.zoom_factor();
        let rect = Rect::from_two_pos(pos2(start.x, start.y) / z, pos2(drag.current.x, drag.current.y) / z);
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, "box".into()));
        p.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(250, 140, 40, 18));
        p.rect_stroke(rect, 0.0, Stroke::new(1.0, SIGNAL.gamma_multiply(0.8)), egui::StrokeKind::Inside);
        theme::corner_marks(&p, rect.expand(3.0), 8.0, SIGNAL);
    }

    // --- Menu & end of match ---------------------------------------------------------------
    let defeated = world.my_stats().is_some_and(|s| s.defeated);
    if let Some(winner) = mres.game_over {
        theme::shade(&ctx, 0.5);
        egui::Window::new("match_over").title_bar(false).resizable(false).anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(&ctx, |ui| {
            ui.set_width(460.0);
            ui.label(label("Match over"));
            ui.add_space(6.0);
            match winner {
                Some(w) if w == world.me => {
                    ui.label(title("Victory", 56.0).color(SIGNAL));
                    ui.label(RichText::new("The system is yours, commander.").size(17.0).color(PAPER));
                }
                Some(w) => {
                    ui.label(title("Defeat", 56.0).color(BAD));
                    ui.label(RichText::new(format!("{} rules the system.", world.name_of(w))).size(17.0).color(PAPER));
                }
                None => {
                    ui.label(title("Game over", 48.0));
                }
            }
            ui.add_space(18.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            theme::hairline(ui);
            if theme::row_link(ui, "01", "Back to the lobby", "Play again with the same people", 460.0, true).clicked() {
                *screen = MenuScreen::Lobby;
                next.set(AppState::Menu);
            }
        });
    } else if defeated || hud.menu_open {
        egui::Window::new("game_menu").title_bar(false).resizable(false).anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(&ctx, |ui| {
            let w = 400.0;
            ui.set_width(w);
            let leave = if defeated {
                ui.label(label("Your last base has fallen"));
                ui.add_space(6.0);
                ui.label(title("Defeated", 48.0).color(BAD));
                ui.label(RichText::new("You can keep watching or leave.").color(DIM));
                ui.add_space(16.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                theme::hairline(ui);
                theme::row_link(ui, "01", "Leave match", "Back to the main menu", w, true).clicked()
            } else {
                ui.label(label("Menu"));
                ui.add_space(6.0);
                ui.label(title("Command", 40.0));
                ui.add_space(14.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                theme::hairline(ui);
                if theme::row_link(ui, "01", "Resume", "Back to the game", w, true).clicked() {
                    hud.menu_open = false;
                }
                if theme::row_link(ui, "02", "Settings", "Graphics, sound, camera, interface", w, true).clicked() {
                    settings_window.open = true;
                    hud.menu_open = false;
                }
                if theme::row_link(ui, "03", "Surrender", "Give up the match and watch", w, true).clicked() {
                    net.command(GameCommand::Surrender);
                    hud.menu_open = false;
                }
                theme::row_link(ui, "04", "Leave match", "Counts as surrender; a host closes the server", w, true).clicked()
            };
            if leave {
                hud.menu_open = false;
                // Leaving counts as surrender on the server; a host also closes its server.
                net.disconnect();
                hosted.stop();
                next.set(AppState::Menu);
                *screen = MenuScreen::Main;
            }
        });
    }
    Ok(())
}

/// A slim HUD panel (the camera strip): smaller margins, items in a row.
fn panel_strip(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let r = theme::panel_frame().inner_margin(egui::Margin::symmetric(14, 9)).show(ui, |ui| {
        ui.horizontal(add);
    });
    theme::corner_marks(ui.painter(), r.response.rect, 8.0, DIM);
}

/// Planet names floating over the globes. Your own planets (where you have buildings) carry your
/// colour; nobody else's presence is shown. The planet a click would fly to is highlighted.
pub fn planet_labels(
    mut contexts: EguiContexts,
    world: Option<Res<ClientWorld>>,
    orbit: Option<Res<OrbitCam>>,
    planet_hover: Res<PlanetHover>,
    cam_q: Query<(&Camera, &GlobalTransform), With<crate::game::scene::MainCamera>>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    let (Some(world), Ok((cam, cam_t))) = (world, cam_q.single()) else { return Ok(()) };
    let painter = ctx.layer_painter(egui::LayerId::background());
    let eye = cam_t.translation();
    let mine = world.players.iter().find(|p| p.id == world.me).map(|p| p.color);
    for p in &world.system.planets {
        let hovered = planet_hover.0 == Some(p.id);
        let focused = orbit.as_ref().is_some_and(|o| !o.is_free() && o.focus == Some(p.id) && o.dist < p.radius * 4.0);
        if focused && !hovered {
            continue;
        }
        if (p.center - eye).dot(cam_t.forward().as_vec3()) <= 0.0 {
            continue;
        }
        let Ok(pos) = cam.world_to_viewport(cam_t, label_anchor(p)) else { continue };
        let own = mine.filter(|_| world.presence(world.me, p.id));
        let color = match (hovered, own) {
            (true, _) => SIGNAL,
            (false, Some(c)) => player_color32(c),
            (false, None) => Color32::from_rgb(214, 210, 202),
        };
        let size = if hovered { 16.5 } else { 14.0 };
        // Window pixels -> egui points (the interface is zoomed).
        let z = ctx.zoom_factor();
        let at = egui::pos2(pos.x / z, pos.y / z - 8.0);
        let name = theme::text_galley(&painter, &p.name, FontId::new(size, theme::semibold()), 0.3);
        let name_h = name.size().y;
        theme::shadow_text(&painter, at, Align2::CENTER_BOTTOM, name, color);
        if own.is_some() && !hovered {
            // A small square in your colour: your foothold.
            painter.rect_filled(Rect::from_center_size(at + vec2(0.0, 5.0), vec2(4.0, 4.0)), 0.0, color);
        }
        if hovered {
            // Above the name: below it would cover the globe.
            let hint = theme::caps_galley(&painter, &format!("{} · click to go", p.biome.label()), 10.5);
            theme::shadow_text(&painter, at - vec2(0.0, name_h + 2.0), Align2::CENTER_BOTTOM, hint, PAPER);
        }
    }
    Ok(())
}
