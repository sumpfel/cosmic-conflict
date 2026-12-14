//! User interface (egui): main menu, host/join, lobby, loading screen and the in-game HUD.

mod hud;
mod menu;
mod preview;
pub mod settings_window;
pub mod theme;

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPrimaryContextPass, egui};
use egui::Color32;

use crate::AppState;

pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<menu::MenuUi>()
            .init_resource::<preview::PreviewCache>()
            .init_resource::<settings_window::SettingsWindow>()
            .init_resource::<hud::HudState>()
            .init_resource::<StyleState>()
            .add_systems(EguiPrimaryContextPass, (setup_style, apply_ui_scale).chain())
            .add_systems(EguiPrimaryContextPass, menu::menu_ui.run_if(in_state(AppState::Menu)).run_if(style_ready).after(setup_style))
            .add_systems(EguiPrimaryContextPass, menu::loading_ui.run_if(in_state(AppState::Loading)).run_if(style_ready).after(setup_style))
            .add_systems(
                EguiPrimaryContextPass,
                (hud::planet_labels, hud::hud_ui)
                    .chain()
                    .run_if(in_state(AppState::InGame))
                    .run_if(style_ready)
                    // Dev helper: `CC_NO_HUD=1` hides the HUD and labels (clean screenshots).
                    .run_if(|| std::env::var_os("CC_NO_HUD").is_none())
                    .after(setup_style),
            )
            // Last, so the window is drawn over the menu and the HUD.
            .add_systems(
                EguiPrimaryContextPass,
                settings_window::settings_ui.run_if(style_ready).after(menu::menu_ui).after(menu::loading_ui).after(hud::hud_ui),
            );
    }
}

pub use theme::{BAD, GOOD, panel_frame};

pub fn res_color(r: cc_core::Res) -> Color32 {
    match r {
        cc_core::Res::Metal => Color32::from_rgb(196, 198, 206),
        cc_core::Res::Crystal => Color32::from_rgb(110, 206, 236),
        cc_core::Res::Gas => Color32::from_rgb(156, 218, 112),
    }
}

pub fn player_color32(i: u8) -> Color32 {
    let (r, g, b) = cc_core::PLAYER_COLORS[i as usize % cc_core::PLAYER_COLORS.len()];
    Color32::from_rgb(r, g, b)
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

/// Frames since the style was applied: egui switches to new fonts at the start of the next
/// frame, so the interface waits one frame (the theme's font families do not exist before).
#[derive(Resource, Default)]
struct StyleState(u8);

fn style_ready(state: Res<StyleState>) -> bool {
    state.0 >= 2
}

fn setup_style(mut contexts: EguiContexts, mut state: ResMut<StyleState>) -> Result {
    if state.0 >= 2 {
        return Ok(());
    }
    if state.0 == 0 {
        theme::apply(contexts.ctx_mut()?);
    }
    state.0 += 1;
    Ok(())
}
