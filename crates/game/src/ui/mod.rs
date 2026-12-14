//! User interface (egui): main menu, host/join, lobby, loading screen and the in-game HUD.

mod hud;
mod menu;
mod preview;
pub mod settings_window;

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPrimaryContextPass, egui};
use egui::{Color32, CornerRadius, Stroke};

use crate::AppState;

pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<menu::MenuUi>()
            .init_resource::<preview::PreviewCache>()
            .init_resource::<settings_window::SettingsWindow>()
            .init_resource::<hud::HudState>()
            .add_systems(EguiPrimaryContextPass, (setup_style, apply_ui_scale).chain())
            .add_systems(OnEnter(AppState::Menu), menu::reset_menu_intro)
            .add_systems(EguiPrimaryContextPass, menu::menu_ui.run_if(in_state(AppState::Menu)).after(setup_style))
            .add_systems(EguiPrimaryContextPass, menu::loading_ui.run_if(in_state(AppState::Loading)).after(setup_style))
            .add_systems(EguiPrimaryContextPass, (hud::planet_labels, hud::hud_ui).chain().run_if(in_state(AppState::InGame)).after(setup_style))
            // Last, so the window is drawn over the menu and the HUD.
            .add_systems(
                EguiPrimaryContextPass,
                settings_window::settings_ui.after(menu::menu_ui).after(menu::loading_ui).after(hud::hud_ui),
            );
    }
}

pub const ACCENT: Color32 = Color32::from_rgb(90, 200, 255);
pub const TEXT: Color32 = Color32::from_rgb(220, 228, 240);
pub const DIM: Color32 = Color32::from_rgb(140, 152, 172);
pub const GOOD: Color32 = Color32::from_rgb(110, 230, 140);
pub const BAD: Color32 = Color32::from_rgb(255, 100, 90);
pub const PANEL: Color32 = Color32::from_rgba_premultiplied(8, 12, 22, 248);

pub fn res_color(r: cc_core::Res) -> Color32 {
    match r {
        cc_core::Res::Metal => Color32::from_rgb(200, 200, 212),
        cc_core::Res::Crystal => Color32::from_rgb(90, 225, 255),
        cc_core::Res::Gas => Color32::from_rgb(140, 255, 120),
    }
}

pub fn player_color32(i: u8) -> Color32 {
    let (r, g, b) = cc_core::PLAYER_COLORS[i as usize % cc_core::PLAYER_COLORS.len()];
    Color32::from_rgb(r, g, b)
}

pub fn panel_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(PANEL)
        .stroke(Stroke::new(1.0, Color32::from_rgba_premultiplied(90, 200, 255, 70)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(10))
}

/// Scales the whole interface with the window (and the player's "Interface size").
fn apply_ui_scale(
    mut contexts: EguiContexts,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    settings: Res<crate::settings::Settings>,
) -> Result {
    let Ok(window) = windows.single() else { return Ok(()) };
    let zoom = settings.ui_zoom(window.width(), window.height());
    let ctx = contexts.ctx_mut()?;
    if (ctx.zoom_factor() - zoom).abs() > 0.005 {
        ctx.set_zoom_factor(zoom);
    }
    Ok(())
}

fn setup_style(mut contexts: EguiContexts, mut done: Local<bool>) -> Result {
    if *done {
        return Ok(());
    }
    let ctx = contexts.ctx_mut()?;
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0, Color32::from_rgba_premultiplied(90, 200, 255, 90));
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = Color32::from_rgb(30, 90, 130);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(22, 34, 52);
    v.widgets.inactive.bg_fill = Color32::from_rgb(22, 34, 52);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(32, 58, 88);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(40, 90, 130);
    v.widgets.inactive.corner_radius = CornerRadius::same(4);
    v.widgets.hovered.corner_radius = CornerRadius::same(4);
    v.widgets.active.corner_radius = CornerRadius::same(4);
    ctx.set_visuals(v);
    // The size comes from `apply_ui_scale` (Ctrl + / - would fight with it).
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        for (style, font) in s.text_styles.iter_mut() {
            font.size = match style {
                egui::TextStyle::Heading => 24.0,
                egui::TextStyle::Body | egui::TextStyle::Button => 16.5,
                egui::TextStyle::Small => 13.5,
                egui::TextStyle::Monospace => 15.0,
                _ => font.size,
            };
        }
    });
    *done = true;
    Ok(())
}

/// Adds a widget (normally a button) whose hover look fades in and out over 0.18 s; egui
/// itself switches it in a single frame.
pub fn smooth(ui: &mut egui::Ui, enabled: bool, widget: impl egui::Widget) -> egui::Response {
    smooth_core(ui, enabled, None, |ui| ui.add_enabled(enabled, widget))
}

/// A choice button (tab, segment, list entry) whose selection highlight fades from the old
/// choice to the new one, hover fading too. `framed`: drawn as a button when not chosen
/// (otherwise only the highlight shows, like egui's selectable labels).
pub fn smooth_select(ui: &mut egui::Ui, selected: bool, framed: bool, button: egui::Button) -> egui::Response {
    smooth_core(ui, true, Some((selected, framed)), |ui| ui.add(button))
}

/// Smooth hover for anything that draws one interactive widget, e.g. a combo box.
pub fn smooth_hover(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> egui::Response) -> egui::Response {
    smooth_core(ui, true, None, add)
}

/// Blends the widget look in a child scope from last frame's hover / selection state (egui
/// reads `inactive` / `hovered`, so both are set to the eased look).
fn smooth_core(ui: &mut egui::Ui, enabled: bool, selected: Option<(bool, bool)>, add: impl FnOnce(&mut egui::Ui) -> egui::Response) -> egui::Response {
    ui.scope(|ui| {
        // `unique_id`: sibling scopes share `id()`, which would make neighbours animate together.
        let key = ui.unique_id().with("smooth_hover");
        let was = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
        let h = ui.ctx().animate_bool_with_time(key, was, 0.18);
        let s = selected.map(|(sel, _)| ui.ctx().animate_bool_with_time(key.with("selected"), sel, 0.22));
        let selection = ui.visuals().selection;
        let w = &mut ui.style_mut().visuals.widgets;
        let mut idle = w.inactive.clone();
        if let Some((_, false)) = selected {
            idle.weak_bg_fill = Color32::TRANSPARENT;
            idle.bg_fill = Color32::TRANSPARENT;
            idle.bg_stroke = egui::Stroke::NONE;
        }
        let mut look = blend_visuals(&idle, &w.hovered, h);
        if let Some(s) = s {
            let mut chosen = look.clone();
            chosen.weak_bg_fill = selection.bg_fill;
            chosen.bg_fill = selection.bg_fill;
            chosen.fg_stroke = selection.stroke;
            look = blend_visuals(&look, &chosen, s);
        }
        w.inactive = look.clone();
        w.hovered = look;
        let resp = add(ui);
        let now = resp.hovered() && enabled;
        ui.data_mut(|d| d.insert_temp(key, now));
        resp
    })
    .inner
}

fn blend_visuals(a: &egui::style::WidgetVisuals, b: &egui::style::WidgetVisuals, t: f32) -> egui::style::WidgetVisuals {
    let stroke = |x: egui::Stroke, y: egui::Stroke| egui::Stroke::new(x.width + (y.width - x.width) * t, x.color.lerp_to_gamma(y.color, t));
    egui::style::WidgetVisuals {
        bg_fill: a.bg_fill.lerp_to_gamma(b.bg_fill, t),
        weak_bg_fill: a.weak_bg_fill.lerp_to_gamma(b.weak_bg_fill, t),
        bg_stroke: stroke(a.bg_stroke, b.bg_stroke),
        corner_radius: if t < 0.5 { a.corner_radius } else { b.corner_radius },
        fg_stroke: stroke(a.fg_stroke, b.fg_stroke),
        expansion: a.expansion + (b.expansion - a.expansion) * t,
    }
}
