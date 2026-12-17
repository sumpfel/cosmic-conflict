//! The look of the interface, taken from the project website (`website/css/style.css`): a
//! technical data sheet — near-black ink, warm paper-white text, hairlines instead of shadows,
//! square corners, monospace capitals for labels and data, and exactly one signal colour (the
//! orange of player colour 7). Fonts as on the website: Archivo for text and headings (one
//! variable font: regular, semibold, bold and the wide display cut) and IBM Plex Mono for labels.
//!
//! Besides the egui style this module has the few widgets the screens share: segmented choices,
//! square colour swatches, the die for random settings, key caps, stat bars and build tiles.

use std::sync::Arc;

use crate::i18n::tr;

use bevy_egui::egui;
use egui::epaint::text::VariationCoords;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Galley, Margin, Painter, Pos2, Rect, Response, RichText, Sense,
    Shadow, Stroke, StrokeKind, Ui, pos2, vec2,
};

// --- Colours (website tokens) --------------------------------------------------------------------

/// Background.
pub const INK: Color32 = Color32::from_rgb(12, 13, 15);
/// Surfaces.
pub const INK_2: Color32 = Color32::from_rgb(18, 19, 22);
pub const INK_3: Color32 = Color32::from_rgb(26, 28, 32);
/// Hairlines.
pub const LINE: Color32 = Color32::from_rgb(37, 39, 44);
pub const LINE_2: Color32 = Color32::from_rgb(56, 59, 66);
/// Text.
pub const PAPER: Color32 = Color32::from_rgb(235, 231, 223);
pub const DIM: Color32 = Color32::from_rgb(156, 152, 143);
pub const FAINT: Color32 = Color32::from_rgb(102, 99, 93);
/// The one accent: actions, the current choice, highlighted paths.
pub const SIGNAL: Color32 = Color32::from_rgb(250, 140, 40);
/// Text on the signal colour.
pub const SIGNAL_INK: Color32 = Color32::from_rgb(28, 14, 2);
/// States (kept muted so the signal stays the loudest colour).
pub const GOOD: Color32 = Color32::from_rgb(132, 204, 122);
pub const BAD: Color32 = Color32::from_rgb(236, 92, 74);
pub const WARN: Color32 = Color32::from_rgb(232, 200, 110);
/// Panels over the 3D scene (website navigation: ink at 94 %).
pub const PANEL: Color32 = Color32::from_rgba_premultiplied(12, 13, 15, 250);

/// Height of the bar at the top of every screen (menu navigation, in-game resources).
pub const BAR_H: f32 = 56.0;

// --- Fonts --------------------------------------------------------------------------------------

const ARCHIVO: &[u8] = include_bytes!("../../assets/fonts/Archivo.ttf");
const PLEX_MONO: &[u8] = include_bytes!("../../assets/fonts/IBMPlexMono-Medium.ttf");
// Fallback for scripts the two fonts above lack (Japanese): a subset of Noto Sans CJK, see
// `tools/make_lang_font.py`.
const LANG_REGULAR: &[u8] = include_bytes!("../../assets/fonts/lang-regular.otf");
const LANG_BOLD: &[u8] = include_bytes!("../../assets/fonts/lang-bold.otf");

/// Archivo SemiBold (buttons).
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Archivo Bold (names, headings).
pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

/// Archivo ExtraBold Expanded (the big titles, always in capitals).
pub fn display() -> FontFamily {
    FontFamily::Name("display".into())
}

pub fn fonts() -> egui::FontDefinitions {
    let mut f = egui::FontDefinitions::default();
    let archivo = |weight: f32, width: f32| {
        let coords = VariationCoords::new([(b"wght", weight), (b"wdth", width)]);
        Arc::new(egui::FontData::from_static(ARCHIVO).tweak(egui::FontTweak { coords, ..Default::default() }))
    };
    f.font_data.insert("archivo".into(), archivo(430.0, 100.0));
    f.font_data.insert("archivo_semibold".into(), archivo(600.0, 100.0));
    f.font_data.insert("archivo_bold".into(), archivo(720.0, 100.0));
    f.font_data.insert("archivo_display".into(), archivo(820.0, 125.0));
    f.font_data.insert("plex_mono".into(), Arc::new(egui::FontData::from_static(PLEX_MONO)));
    f.font_data.insert("lang_regular".into(), Arc::new(egui::FontData::from_static(LANG_REGULAR)));
    f.font_data.insert("lang_bold".into(), Arc::new(egui::FontData::from_static(LANG_BOLD)));
    // egui's own fonts stay behind ours for symbols and emoji; the language font comes right
    // after the Latin one, so only characters Archivo lacks (kana, kanji) are taken from it.
    let fallback = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let proportional = f.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "archivo".into());
    proportional.insert(1, "lang_regular".into());
    let monospace = f.families.entry(FontFamily::Monospace).or_default();
    monospace.insert(0, "plex_mono".into());
    monospace.insert(1, "lang_regular".into());
    for (family, font, lang) in [("semibold", "archivo_semibold", "lang_bold"), ("bold", "archivo_bold", "lang_bold"), ("display", "archivo_display", "lang_bold")] {
        let mut list = vec![font.to_string(), lang.to_string()];
        list.extend(fallback.iter().cloned());
        f.families.insert(FontFamily::Name(family.into()), list);
    }
    f
}

/// Fonts, colours and spacing of the whole interface.
pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = INK_2;
    v.window_stroke = Stroke::new(1.0, LINE_2);
    v.window_corner_radius = CornerRadius::ZERO;
    v.menu_corner_radius = CornerRadius::ZERO;
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow::NONE;
    v.window_highlight_topmost = false;
    v.extreme_bg_color = INK;
    v.text_edit_bg_color = Some(INK);
    v.faint_bg_color = Color32::from_rgba_unmultiplied(235, 231, 223, 5);
    v.code_bg_color = INK_3;
    v.hyperlink_color = SIGNAL;
    v.warn_fg_color = WARN;
    v.error_fg_color = BAD;
    // Website `::selection`: signal background, ink text. Also selected buttons and list items.
    v.selection.bg_fill = SIGNAL;
    v.selection.stroke = Stroke::new(1.0, SIGNAL_INK);
    v.text_cursor.stroke = Stroke::new(2.0, SIGNAL);
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.5 };
    v.striped = false;
    let w = &mut v.widgets;
    // Labels, separators, frames.
    w.noninteractive.bg_fill = INK_2;
    w.noninteractive.weak_bg_fill = INK_2;
    w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    w.noninteractive.fg_stroke = Stroke::new(1.0, PAPER);
    // Website `.btn-line`: no fill, a hairline that turns paper on hover, paper when pressed.
    w.inactive.weak_bg_fill = Color32::from_rgba_unmultiplied(235, 231, 223, 6);
    w.inactive.bg_fill = INK_3;
    w.inactive.bg_stroke = Stroke::new(1.0, LINE_2);
    w.inactive.fg_stroke = Stroke::new(1.0, PAPER);
    w.hovered.weak_bg_fill = INK_3;
    w.hovered.bg_fill = INK_3;
    w.hovered.bg_stroke = Stroke::new(1.0, PAPER);
    w.hovered.fg_stroke = Stroke::new(1.5, PAPER);
    w.active.weak_bg_fill = PAPER;
    w.active.bg_fill = PAPER;
    w.active.bg_stroke = Stroke::new(1.0, PAPER);
    w.active.fg_stroke = Stroke::new(1.5, INK);
    w.open.weak_bg_fill = INK_3;
    w.open.bg_fill = INK_3;
    w.open.bg_stroke = Stroke::new(1.0, PAPER);
    w.open.fg_stroke = Stroke::new(1.0, PAPER);
    for s in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        s.corner_radius = CornerRadius::ZERO;
        s.expansion = 0.0;
    }
    ctx.set_visuals(v);
    // The size comes from `apply_ui_scale` (Ctrl + / - would fight with it).
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(12.0, 5.0);
        s.spacing.interact_size = vec2(40.0, 30.0);
        s.spacing.slider_rail_height = 4.0;
        s.spacing.window_margin = Margin::same(16);
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.scroll = egui::style::ScrollStyle::thin();
        for (style, font) in s.text_styles.iter_mut() {
            *font = match style {
                egui::TextStyle::Heading => FontId::new(22.0, bold()),
                egui::TextStyle::Body => FontId::new(16.0, FontFamily::Proportional),
                egui::TextStyle::Button => FontId::new(15.5, semibold()),
                egui::TextStyle::Small => FontId::new(13.5, FontFamily::Proportional),
                egui::TextStyle::Monospace => FontId::new(14.0, FontFamily::Monospace),
                _ => font.clone(),
            };
        }
    });
}

// --- Text ---------------------------------------------------------------------------------------

/// Monospace capitals with a little letter spacing (website `.label`, `.mono`).
pub fn caps(text: impl AsRef<str>, size: f32) -> RichText {
    RichText::new(tr(text.as_ref()).to_uppercase()).family(FontFamily::Monospace).size(size).extra_letter_spacing(size * 0.07)
}

/// Plain text in the current language (what `RichText::new` is elsewhere).
pub fn rich(text: impl Into<String>) -> RichText {
    let text = text.into();
    RichText::new(tr(&text).to_string())
}

/// A player's or a game's name in Archivo Bold: what they chose is never translated.
pub fn name(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).family(bold()).size(size).color(PAPER)
}

/// Tooltips in the current language.
pub trait Tr {
    fn tip(self, text: impl AsRef<str>) -> Response;
    fn tip_disabled(self, text: impl AsRef<str>) -> Response;
}

impl Tr for Response {
    fn tip(self, text: impl AsRef<str>) -> Response {
        self.on_hover_text(tr(text.as_ref()))
    }

    fn tip_disabled(self, text: impl AsRef<str>) -> Response {
        self.on_disabled_hover_text(tr(text.as_ref()))
    }
}

/// A field label: small dim capitals.
pub fn label(text: impl AsRef<str>) -> RichText {
    caps(text, 12.0).color(DIM)
}

/// Data: numbers, addresses, seeds.
pub fn mono(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).family(FontFamily::Monospace).size(size)
}

/// A name or heading in Archivo Bold.
pub fn strong(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(tr(&text.into()).to_string()).family(bold()).size(size).color(PAPER)
}

/// The wide display cut in capitals, for titles.
pub fn title(text: impl AsRef<str>, size: f32) -> RichText {
    RichText::new(tr(text.as_ref()).to_uppercase()).family(display()).size(size).line_height(Some(size * 0.92)).color(PAPER)
}

/// One line of text laid out for painting (colour `PLACEHOLDER`: give it when painting).
pub fn text_galley(p: &Painter, text: &str, font: FontId, spacing: f32) -> Arc<Galley> {
    raw_galley(p, tr(text), font, spacing)
}

/// `text_galley` without translation (text that is translated already or is data).
pub fn raw_galley(p: &Painter, text: &str, font: FontId, spacing: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_string(), TextFormat { font_id: font, color: Color32::PLACEHOLDER, extra_letter_spacing: spacing, ..Default::default() });
    job.wrap = TextWrapping::no_max_width();
    p.layout_job(job)
}

/// Monospace capitals laid out for painting.
pub fn caps_galley(p: &Painter, text: &str, size: f32) -> Arc<Galley> {
    raw_galley(p, &tr(text).to_uppercase(), FontId::monospace(size), size * 0.07)
}

/// One line cut to `width` with an ellipsis.
pub fn clipped_galley(p: &Painter, text: &str, font: FontId, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(tr(text).to_string(), TextFormat { font_id: font, color: Color32::PLACEHOLDER, ..Default::default() });
    job.wrap = TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    p.layout_job(job)
}

/// Paints a galley with its left edge at `x`, vertically centred on `y`.
fn paint_left(p: &Painter, g: Arc<Galley>, x: f32, y: f32, color: Color32) -> f32 {
    let w = g.size().x;
    p.galley(pos2(x, y - g.size().y / 2.0), g, color);
    x + w
}

// --- Lines and frames ---------------------------------------------------------------------------

/// A hairline across the available width.
pub fn hairline(ui: &mut Ui) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, LINE));
}

/// A numbered section head (website `.sec-label`): "01  STAR SYSTEM" over a hairline.
pub fn section(ui: &mut Ui, num: &str, name: &str) {
    section_with(ui, num, name, |_| {});
}

/// A section head with something on its right (buttons, a spinner).
pub fn section_with(ui: &mut Ui, num: &str, name: &str, right: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(caps(num, 12.5).color(SIGNAL));
        ui.label(caps(name, 12.5).color(PAPER));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
    ui.add_space(2.0);
    hairline(ui);
    ui.add_space(8.0);
}

/// Panels: ink, a hairline border, square corners.
pub fn panel_frame() -> egui::Frame {
    egui::Frame::NONE.fill(PANEL).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(16))
}

/// Crop marks at the corners of `rect` (website `.fig`).
pub fn corner_marks(p: &Painter, rect: Rect, len: f32, color: Color32) {
    let r = rect.shrink(0.5);
    let s = Stroke::new(1.0, color);
    for (c, dx, dy) in [(r.left_top(), 1.0, 1.0), (r.right_top(), -1.0, 1.0), (r.left_bottom(), 1.0, -1.0), (r.right_bottom(), -1.0, -1.0)] {
        p.line_segment([c, c + vec2(dx * len, 0.0)], s);
        p.line_segment([c, c + vec2(0.0, dy * len)], s);
    }
}

/// A panel of the in-game HUD: the panel frame with brighter crop marks at its corners.
pub fn hud_panel<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let r = panel_frame().show(ui, add);
    corner_marks(ui.painter(), r.response.rect, 9.0, DIM);
    r.inner
}

/// Darkens the screen from the left so text stays readable over the 3D backdrop
/// (website `.shade-left`).
pub fn shade_left(ctx: &egui::Context) {
    let r = ctx.content_rect();
    let stops = [(0.0, 0.93), (0.36, 0.72), (0.68, 0.0)];
    let mut mesh = egui::Mesh::default();
    for (i, (x, a)) in stops.iter().enumerate() {
        let x = r.left() + r.width() * x;
        let c = Color32::from_rgba_unmultiplied(12, 13, 15, (a * 255.0) as u8);
        mesh.colored_vertex(pos2(x, r.top()), c);
        mesh.colored_vertex(pos2(x, r.bottom()), c);
        if i > 0 {
            let k = i as u32 * 2;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
    }
    ctx.layer_painter(egui::LayerId::background()).add(egui::Shape::mesh(mesh));
}

/// An even dark veil over the whole screen (website `.shade`).
pub fn shade(ctx: &egui::Context, alpha: f32) {
    let c = Color32::from_rgba_unmultiplied(12, 13, 15, (alpha * 255.0) as u8);
    ctx.layer_painter(egui::LayerId::background()).rect_filled(ctx.content_rect(), 0.0, c);
}

/// The logo of the website: a planet with an orange ring.
pub fn brand_mark(p: &Painter, c: Pos2, r: f32) {
    p.circle_filled(c, r, PAPER);
    // Night side.
    let night: Vec<Pos2> = (0..=24)
        .map(|i| {
            let a = std::f32::consts::PI * (i as f32 / 24.0) - 0.3;
            c + vec2(a.cos(), a.sin()) * r
        })
        .chain((0..=24).rev().map(|i| {
            let a = std::f32::consts::PI * (i as f32 / 24.0) - 0.3;
            c + vec2(a.cos() * 0.55 + 0.2, a.sin() * 0.9) * r
        }))
        .collect();
    p.add(egui::Shape::convex_polygon(night, Color32::from_black_alpha(80), Stroke::NONE));
    // The ring, tilted.
    let (s, k) = (-0.35f32).sin_cos();
    let ring: Vec<Pos2> = (0..=48)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / 48.0;
            let (x, y) = (a.cos() * r * 1.75, a.sin() * r * 0.45);
            c + vec2(x * k - y * s, x * s + y * k)
        })
        .collect();
    p.add(egui::Shape::line(ring, Stroke::new(1.6, SIGNAL)));
}

/// The game's name next to the logo, as in the website's navigation.
pub fn brand(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(30.0, 24.0), Sense::hover());
    brand_mark(ui.painter(), r.center(), 8.5);
    ui.label(RichText::new("COSMIC CONFLICT").family(display()).size(14.5).extra_letter_spacing(0.6).color(PAPER));
}

// --- Motion -------------------------------------------------------------------------------------

/// How long hover looks take to fade in and out (as `ui::smooth`).
pub const FADE: f32 = 0.18;

/// 0 → 1 while `on`, eased over `FADE` instead of switching in a single frame.
pub fn fade(ui: &Ui, id: egui::Id, on: bool) -> f32 {
    ui.ctx().animate_bool_with_time(id.with("fade"), on, FADE)
}

/// 0 → 1 while a choice is the chosen one (the highlight moves over from the old choice).
fn chosen_fade(ui: &Ui, id: egui::Id, on: bool) -> f32 {
    ui.ctx().animate_bool_with_time(id.with("chosen"), on, 0.22)
}

/// Blends two colours (`t` 0 → `a`, 1 → `b`).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t)
}

/// Ease-out cubic over `[0, 1]`.
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

// --- Controls -----------------------------------------------------------------------------------

/// The main action of a screen (website `.btn-signal` with `.arrow`): signal orange with ink
/// text and an arrow that moves on hover; paper while hovered.
pub fn primary(ui: &mut Ui, text: &str, min_width: f32, enabled: bool) -> Response {
    let p = ui.painter();
    let g = text_galley(p, text, FontId::new(17.0, bold()), 0.0);
    let arrow = text_galley(p, "→", FontId::monospace(19.0), 0.0);
    let pad = 22.0;
    let w = (g.size().x + arrow.size().x + 18.0 + pad * 2.0).max(min_width);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 46.0), if enabled { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(rect) {
        let t = fade(ui, resp.id, enabled && resp.hovered());
        let (fill, ink) = if enabled { (mix(SIGNAL, PAPER, t), mix(SIGNAL_INK, INK, t)) } else { (LINE_2, FAINT) };
        let p = ui.painter();
        p.rect_filled(rect, 0.0, fill);
        let y = rect.center().y;
        paint_left(p, g, rect.left() + pad, y, ink);
        let shift = 3.0 * t;
        paint_left(p, arrow.clone(), rect.right() - pad - arrow.size().x + shift, y, ink);
    }
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

/// An entry of a menu (website `.row-link`): number, title, a line of explanation and an
/// arrow; title, number and arrow turn orange on hover.
pub fn row_link(ui: &mut Ui, num: &str, name: &str, sub: &str, width: f32, compact: bool) -> Response {
    row_link_in(ui, num, name, sub, width, compact, 1.0)
}

/// `row_link` that slides in from the left as `appear` goes 0 → 1, with a band of light
/// sweeping across it as it arrives (home-screen intro).
pub fn row_link_in(ui: &mut Ui, num: &str, name: &str, sub: &str, width: f32, compact: bool, appear: f32) -> Response {
    let h = if compact { 60.0 } else { 74.0 };
    let (slot, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    let a = ease(appear);
    if a <= 0.0 {
        return resp;
    }
    let rect = slot.translate(vec2((1.0 - a) * -40.0, 0.0));
    let t = fade(ui, resp.id, resp.hovered());
    let mut p = ui.painter().clone();
    p.multiply_opacity(a);
    let p = &p;
    if t > 0.0 {
        p.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(235, 231, 223, (7.0 * t).round() as u8));
    }
    p.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, LINE));
    let sweep = appear - 0.25;
    if (0.0..1.0).contains(&sweep) {
        let x = rect.left() + rect.width() * ease(sweep);
        let clip = p.with_clip_rect(rect);
        let glow = 1.0 - sweep;
        clip.rect_filled(Rect::from_center_size(pos2(x, rect.center().y), vec2(40.0, rect.height())), 0.0, SIGNAL.gamma_multiply(0.12 * glow));
        clip.rect_filled(Rect::from_center_size(pos2(x, rect.center().y), vec2(2.0, rect.height())), 0.0, PAPER.gamma_multiply(0.8 * glow));
    }
    let name_g = text_galley(p, name, FontId::new(if compact { 21.0 } else { 24.0 }, bold()), 0.0);
    let sub_g = text_galley(p, sub, FontId::proportional(14.5), 0.0);
    let block = name_g.size().y + 2.0 + sub_g.size().y;
    let top = rect.center().y - block / 2.0;
    let x = rect.left() + 58.0;
    let num_g = caps_galley(p, num, 12.0);
    p.galley(pos2(rect.left() + 6.0, top + (name_g.size().y - num_g.size().y) / 2.0), num_g, mix(FAINT, SIGNAL, t));
    let name_h = name_g.size().y;
    // The text leans a little to the right on hover.
    p.galley(pos2(x + 4.0 * t, top), name_g, mix(PAPER, SIGNAL, t));
    p.galley(pos2(x + 4.0 * t, top + name_h + 2.0), sub_g, mix(DIM, PAPER, t * 0.6));
    let arrow = text_galley(p, "→", FontId::monospace(20.0), 0.0);
    p.galley(pos2(rect.right() - 12.0 - arrow.size().x + 4.0 * t, rect.center().y - arrow.size().y / 2.0), arrow, mix(DIM, SIGNAL, t));
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// A link in a bar of height `h` (website navigation): dim text, paper on hover, a signal line
/// along the bottom edge under the active one, an optional key cap after the text.
pub fn nav_item(ui: &mut Ui, text: &str, key_cap: Option<&str>, active: bool, h: f32) -> Response {
    let g = text_galley(ui.painter(), text, FontId::new(14.5, semibold()), 0.0);
    let k = key_cap.map(|k| raw_galley(ui.painter(), k, FontId::monospace(11.0), 0.3));
    let key_w = k.as_ref().map(|k| k.size().x + 10.0 + 8.0).unwrap_or(0.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + key_w + 26.0, h), Sense::click());
    let t = fade(ui, resp.id, resp.hovered() && !active);
    let color = if active { PAPER } else { mix(DIM, PAPER, t) };
    let p = ui.painter();
    if t > 0.0 {
        p.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(235, 231, 223, (6.0 * t).round() as u8));
    }
    let y = rect.center().y;
    let end = paint_left(p, g, rect.left() + 13.0, y, color);
    if let Some(k) = k {
        let kr = Rect::from_min_size(pos2(end + 8.0, y - 10.0), vec2(k.size().x + 10.0, 20.0));
        p.rect_filled(kr, 0.0, INK_3);
        p.rect_stroke(kr, 0.0, Stroke::new(1.0, LINE_2), StrokeKind::Inside);
        p.galley(kr.center() - k.size() / 2.0, k, color);
    }
    if active {
        p.hline(rect.left() + 13.0..=rect.right() - 13.0, rect.bottom() - 1.0, Stroke::new(2.0, SIGNAL));
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Joined cells of which some can be on (website `.modes`), each with a key cap; returns the
/// clicked one.
pub fn mode_cells(ui: &mut Ui, items: &[(&str, &str, bool)]) -> Option<usize> {
    let mut clicked = None;
    let h = 32.0;
    let row = ui
        .horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, (text, key_cap, on)) in items.iter().enumerate() {
            let g = caps_galley(ui.painter(), text, 11.5);
            let k = raw_galley(ui.painter(), key_cap, FontId::monospace(10.5), 0.2);
            let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + k.size().x + 34.0, h), Sense::click());
            let h = fade(ui, resp.id, resp.hovered() && !*on);
            let s = chosen_fade(ui, resp.id, *on);
            let fill = mix(mix(Color32::TRANSPARENT, INK_3, h), PAPER, s);
            let ink = mix(mix(DIM, PAPER, h), INK, s);
            let p = ui.painter();
            p.rect_filled(r, 0.0, fill);
            if i > 0 {
                p.vline(r.left(), r.y_range(), Stroke::new(1.0, LINE_2));
            }
            let end = paint_left(p, g, r.left() + 11.0, r.center().y, ink);
            let kr = Rect::from_min_size(pos2(end + 6.0, r.center().y - 8.5), vec2(k.size().x + 7.0, 17.0));
            p.rect_stroke(kr, 0.0, Stroke::new(1.0, mix(LINE_2, INK.gamma_multiply(0.5), s)), StrokeKind::Inside);
            p.galley(kr.center() - k.size() / 2.0, k, ink);
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                clicked = Some(i);
            }
        }
    })
        .response
        .rect;
    ui.painter().rect_stroke(Rect::from_min_size(row.min, vec2(row.width(), h)), 0.0, Stroke::new(1.0, LINE_2), StrokeKind::Inside);
    clicked
}

/// A secondary button of a given size (website `.btn-line`).
pub fn button(ui: &mut Ui, text: &str, min_width: f32, height: f32) -> Response {
    super::smooth(ui, true, egui::Button::new(RichText::new(tr(text))).min_size(vec2(min_width, height)))
}

/// A small text button in monospace capitals; `color` for its text.
pub fn small_button(ui: &mut Ui, text: &str, color: Color32) -> Response {
    super::smooth(ui, true, egui::Button::new(caps(text, 11.5).color(color)).min_size(vec2(0.0, 24.0)))
}

/// A die: rolls a random value.
pub fn dice(ui: &mut Ui, tip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let t = fade(ui, resp.id, resp.hovered());
        let p = ui.painter();
        p.rect_stroke(rect, 0.0, Stroke::new(1.0, mix(LINE_2, PAPER, t)), StrokeKind::Inside);
        let face = rect.shrink(8.0);
        let pip = mix(DIM, SIGNAL, t);
        for at in [face.left_top(), face.right_top(), face.center(), face.left_bottom(), face.right_bottom()] {
            p.rect_filled(Rect::from_center_size(at, vec2(3.0, 3.0)), 0.0, pip);
        }
    }
    resp.on_hover_text(tr(tip)).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// A square × button (remove, forget, close).
pub fn cross(ui: &mut Ui, tip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let t = fade(ui, resp.id, resp.hovered());
        let p = ui.painter();
        if t > 0.0 {
            p.rect_stroke(rect, 0.0, Stroke::new(1.0, BAD.gamma_multiply(t)), StrokeKind::Inside);
        }
        let c = rect.center();
        let s = Stroke::new(1.5, mix(DIM, BAD, t));
        p.line_segment([c + vec2(-5.0, -5.0), c + vec2(5.0, 5.0)], s);
        p.line_segment([c + vec2(-5.0, 5.0), c + vec2(5.0, -5.0)], s);
    }
    resp.on_hover_text(tr(tip)).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// One choice out of a few, as a row of joined cells (website `.modes`): the chosen one paper
/// with ink text. Returns true when the value changed.
pub fn segments<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, all: &[T], name: fn(T) -> &'static str, enabled: bool) -> bool {
    let size = 12.5;
    let galleys: Vec<Arc<Galley>> = all.iter().map(|v| caps_galley(ui.painter(), name(*v), size)).collect();
    let cell = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max) + 26.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(cell * all.len() as f32, 30.0), Sense::hover());
    let mut changed = false;
    for (i, (v, g)) in all.iter().zip(galleys).enumerate() {
        let r = Rect::from_min_size(rect.min + vec2(i as f32 * cell, 0.0), vec2(cell, rect.height()));
        let cell_resp = ui.interact(r, resp.id.with(i), if enabled { Sense::click() } else { Sense::hover() });
        let chosen = *v == *value;
        let hot = enabled && cell_resp.hovered() && !chosen;
        let h = fade(ui, cell_resp.id, hot);
        let s = chosen_fade(ui, cell_resp.id, chosen);
        let fill = mix(mix(Color32::TRANSPARENT, INK_3, h), if enabled { PAPER } else { DIM }, s);
        let text = mix(mix(if enabled { DIM } else { FAINT }, PAPER, h), INK, s);
        let p = ui.painter();
        p.rect_filled(r, 0.0, fill);
        p.galley(r.center() - g.size() / 2.0, g, text);
        if i > 0 {
            p.vline(r.left(), r.y_range(), Stroke::new(1.0, LINE_2));
        }
        if hot {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if enabled && cell_resp.clicked() && !chosen {
            *value = *v;
            changed = true;
        }
    }
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, LINE_2), StrokeKind::Inside);
    changed
}

/// Square colour swatches (website `.swatches`); returns the clicked one. `taken` colours are
/// crossed out and cannot be picked.
pub fn swatches(ui: &mut Ui, current: u8, taken: &[u8], color: fn(u8) -> Color32, count: u8) -> Option<u8> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for i in 0..count {
            let is_taken = taken.contains(&i);
            let mine = i == current;
            let (r, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), if is_taken { Sense::hover() } else { Sense::click() });
            // Selection and hover ease in and out; the chosen square grows a little.
            let sel = chosen_fade(ui, resp.id, mine);
            let hov = fade(ui, resp.id, resp.hovered() && !is_taken && !mine);
            let p = ui.painter();
            let inner = r.shrink(3.0 - 1.0 * sel - 0.5 * hov);
            p.rect_filled(inner, 0.0, color(i).gamma_multiply(if is_taken { 0.3 } else { 1.0 }));
            let outline = Stroke::new(1.0 + sel, mix(mix(LINE_2, DIM, hov), PAPER, sel));
            p.rect_stroke(r, 0.0, outline, StrokeKind::Inside);
            if is_taken {
                p.line_segment([inner.left_bottom(), inner.right_top()], Stroke::new(1.0, INK));
            }
            if resp.clicked() && !is_taken && !mine {
                picked = Some(i);
            }
            if !is_taken && !mine {
                resp.on_hover_cursor(CursorIcon::PointingHand);
            }
        }
    });
    picked
}

/// A small filled square in a player's colour.
pub fn swatch(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, color);
}

/// A tag (website `.tag`): monospace capitals in a hairline box.
pub fn tag(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let g = caps_galley(ui.painter(), text, 11.0);
    let (r, resp) = ui.allocate_exact_size(g.size() + vec2(12.0, 6.0), Sense::hover());
    let p = ui.painter();
    p.rect_stroke(r, 0.0, Stroke::new(1.0, color.gamma_multiply(0.8)), StrokeKind::Inside);
    p.galley(r.center() - g.size() / 2.0, g, color);
    resp
}

/// A tag with text that is never translated (a player's name).
pub fn tag_raw(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let g = raw_galley(ui.painter(), &text.to_uppercase(), FontId::monospace(11.0), 11.0 * 0.07);
    let (r, resp) = ui.allocate_exact_size(g.size() + vec2(12.0, 6.0), Sense::hover());
    let p = ui.painter();
    p.rect_stroke(r, 0.0, Stroke::new(1.0, color.gamma_multiply(0.8)), StrokeKind::Inside);
    p.galley(r.center() - g.size() / 2.0, g, color);
    resp
}

/// A key cap (website `kbd`).
pub fn key(ui: &mut Ui, k: &str) {
    let g = raw_galley(ui.painter(), k, FontId::monospace(11.5), 0.3);
    let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 10.0, 20.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 0.0, INK_3);
    p.rect_stroke(r, 0.0, Stroke::new(1.0, LINE_2), StrokeKind::Inside);
    p.galley(r.center() - g.size() / 2.0, g, PAPER);
}

/// Key caps with what they do, wrapped into lines.
pub fn keys(ui: &mut Ui, items: &[(&str, &str)]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(5.0, 6.0);
        for (k, what) in items {
            // Key and meaning wrap together.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                key(ui, k);
                ui.label(RichText::new(tr(what)).size(13.5).color(DIM));
            });
            ui.add_space(9.0);
        }
    });
}

/// A labelled value bar (website `.bars`): "HULL ▬▬▬▬▬▬▭▭▭ 820 / 1200".
pub fn stat_bar(ui: &mut Ui, name: &str, frac: f32, color: Color32, value: String, width: f32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (lr, _) = ui.allocate_exact_size(vec2(64.0, 18.0), Sense::hover());
        let g = caps_galley(ui.painter(), name, 11.0);
        paint_left(ui.painter(), g, lr.left(), lr.center().y, FAINT);
        let (br, _) = ui.allocate_exact_size(vec2(width, 18.0), Sense::hover());
        let track = Rect::from_center_size(br.center(), vec2(br.width(), 6.0));
        let p = ui.painter();
        p.rect_filled(track, 0.0, LINE);
        let mut fill = track;
        fill.set_width(track.width() * frac.clamp(0.0, 1.0));
        p.rect_filled(fill, 0.0, color);
        ui.label(mono(value, 13.0).color(PAPER));
    });
}

/// A cell with a name and a progress fill (training and research queues).
pub fn progress_cell(ui: &mut Ui, name: &str, frac: f32, color: Color32, width: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 0.0, INK_3);
    let mut fill = r;
    fill.set_width(r.width() * frac.clamp(0.0, 1.0));
    p.rect_filled(fill, 0.0, color.gamma_multiply(0.28));
    p.hline(fill.x_range(), r.bottom() - 1.0, Stroke::new(2.0, color));
    let g = clipped_galley(p, name, FontId::proportional(13.5), width - 16.0);
    paint_left(p, g, r.left() + 8.0, r.center().y, PAPER);
    resp
}

/// A small idle cell in a queue.
pub fn queue_cell(ui: &mut Ui, name: &str, width: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    let p = ui.painter();
    p.rect_stroke(r, 0.0, Stroke::new(1.0, LINE_2), StrokeKind::Inside);
    let g = clipped_galley(p, name, FontId::proportional(13.0), width - 14.0);
    paint_left(p, g, r.left() + 7.0, r.center().y, DIM);
}

/// What a build / train / research tile shows under its name.
pub enum TileInfo<'a> {
    /// A price: (amount, colour) per resource, then the time if any.
    Cost(&'a [(String, Color32)]),
    /// Why it cannot be used.
    Locked,
}

pub const TILE_W: f32 = 144.0;

/// A clickable tile with a name and a price line (build menu, training, research).
pub fn tile(ui: &mut Ui, name: &str, info: TileInfo, enabled: bool, width: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 50.0), if enabled { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(r) {
        let t = fade(ui, resp.id, enabled && resp.hovered());
        let locked = matches!(info, TileInfo::Locked);
        let p = ui.painter();
        p.rect_filled(r, 0.0, mix(INK_2, INK_3, t));
        let border = mix(if locked { LINE } else { LINE_2 }, PAPER, t);
        p.rect_stroke(r, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
        if t > 0.0 {
            p.rect_filled(Rect::from_min_size(r.min, vec2(2.0, r.height() * ease(t))), 0.0, SIGNAL);
        }
        let name_color = if !enabled && locked {
            FAINT
        } else if !enabled {
            DIM
        } else {
            PAPER
        };
        let g = clipped_galley(p, name, FontId::new(14.0, semibold()), width - 18.0);
        paint_left(p, g, r.left() + 9.0, r.top() + 16.0, name_color);
        let y = r.bottom() - 14.0;
        match info {
            TileInfo::Locked => {
                let g = caps_galley(p, "locked", 10.5);
                paint_left(p, g, r.left() + 9.0, y, FAINT);
            }
            TileInfo::Cost(parts) => {
                let mut x = r.left() + 9.0;
                for (text, color) in parts {
                    let g = text_galley(p, text, FontId::monospace(12.0), 0.0);
                    x = paint_left(p, g, x, y, *color) + 8.0;
                }
            }
        }
    }
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

/// A text field whose border lights up in the signal colour while typing.
pub fn field(ui: &mut Ui, edit: egui::TextEdit) -> Response {
    let resp = ui.add(edit.margin(Margin::symmetric(8, 6)));
    if resp.has_focus() {
        ui.painter().rect_stroke(resp.rect, 0.0, Stroke::new(1.0, SIGNAL), StrokeKind::Inside);
    }
    resp
}

/// A readout cell (website `.readout`): a small label over a value, with a hairline on the
/// right. `add` draws the value.
pub fn readout<R>(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(caps(name, 10.5).color(FAINT));
        add(ui)
    })
    .inner
}

/// A vertical hairline the height of `h`, centred in the row.
pub fn vrule(ui: &mut Ui, h: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(1.0, h), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, LINE));
}

/// Text centred on `at` with a dark drop shadow (labels over the 3D scene).
pub fn shadow_text(p: &Painter, at: Pos2, anchor: Align2, g: Arc<Galley>, color: Color32) {
    let rect = anchor.anchor_size(at, g.size());
    p.galley(rect.min + vec2(1.0, 1.0), g.clone(), Color32::from_black_alpha(220));
    p.galley(rect.min, g, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archivo_is_variable_so_the_weights_apply() {
        let data = egui::FontData::from_static(ARCHIVO);
        let axes: Vec<String> = data.variation_axes().iter().map(|a| a.tag.to_string()).collect();
        assert!(axes.contains(&"wght".to_string()) && axes.contains(&"wdth".to_string()), "axes: {axes:?}");
    }

    #[test]
    fn every_family_of_the_theme_is_bound() {
        let ctx = egui::Context::default();
        apply(&ctx);
        // New fonts take effect with the next pass; the second one must find every family.
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.label(title("Cosmic", 40.0));
                ui.label(caps("label", 12.0));
            });
            out.textures_delta.clear();
        }
        let families = ctx.fonts_mut(|f| f.families());
        for family in [FontFamily::Proportional, FontFamily::Monospace, semibold(), bold(), display()] {
            assert!(families.contains(&family), "{family:?} missing");
        }
    }
}
