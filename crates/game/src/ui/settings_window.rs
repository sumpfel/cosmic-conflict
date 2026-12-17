//! The settings window: graphics quality (presets for weaker PCs and single options), sound and
//! camera. Opened from the main menu and the in-game menu; changes apply at once.

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use egui::Align2;

use super::theme::Tr as _;
use crate::i18n::{LANGUAGES, tr};
use super::theme::{self, DIM, PAPER, caps, label};
use super::{smooth, smooth_hover};
use crate::settings::{AntiAliasing, Graphics, Level, Settings};

#[derive(Resource, Default)]
pub struct SettingsWindow {
    pub open: bool,
    /// Sound / camera sliders changed: saved when the window closes.
    dirty: bool,
}

const SURFACE: [Level; 4] = [Level::Low, Level::Medium, Level::High, Level::Ultra];
const MESH: [Level; 3] = [Level::Low, Level::Medium, Level::High];

/// One option: name, a drop-down with `options`, and what the chosen step does.
fn level_row(ui: &mut egui::Ui, name: &str, value: &mut Level, options: &[Level], help: fn(Level) -> &'static str) {
    row_label(ui, name);
    smooth_hover(ui, |ui| {
        egui::ComboBox::from_id_salt(name)
            .selected_text(tr(value.label()))
            .width(110.0)
            .show_ui(ui, |ui| {
                for l in options {
                    ui.selectable_value(value, *l, tr(l.label())).tip(help(*l));
                }
            })
            .response
    });
    ui.label(theme::rich(help(*value)).small().color(DIM));
    ui.end_row();
}

/// The name column of a settings grid.
fn row_label(ui: &mut egui::Ui, name: &str) -> egui::Response {
    ui.allocate_ui_with_layout(egui::vec2(150.0, 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(150.0);
        ui.label(label(name))
    })
    .inner
}

/// The language choice: one cell per language, each in its own language.
pub fn language_picker(ui: &mut egui::Ui, code: &mut String) {
    let mut chosen = LANGUAGES.iter().position(|l| l.code == code.as_str()).unwrap_or(0);
    let all: Vec<usize> = (0..LANGUAGES.len()).collect();
    if theme::segments(ui, &mut chosen, &all, |i| LANGUAGES[i].native, true) {
        *code = LANGUAGES[chosen].code.to_string();
    }
}

pub fn settings_ui(
    mut contexts: EguiContexts,
    mut win: ResMut<SettingsWindow>,
    mut settings: ResMut<Settings>,
    keys: Res<ButtonInput<KeyCode>>,
    mut started: Local<bool>,
) -> Result {
    // Dev helper: `CC_SETTINGS=1` opens the window at start (screenshots).
    if !*started {
        *started = true;
        win.open |= std::env::var_os("CC_SETTINGS").is_some();
    }
    if !win.open {
        return Ok(());
    }
    let ctx = contexts.ctx_mut()?.clone();
    // Edit a copy so `Settings` only counts as changed when something did change.
    let mut s = settings.clone();
    let mut open = true;
    let mut close = keys.just_pressed(KeyCode::Escape);
    egui::Window::new(caps("Settings", 12.5).color(DIM))
        .id(egui::Id::new("settings_window"))
        // Always above the menu, which may appear after the window (intro / loading screen).
        .order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(&ctx, |ui| {
            ui.set_width(600.0);
            theme::section(ui, "01", "Graphics");
            ui.horizontal(|ui| {
                row_label(ui, "Preset");
                let mut preset = s.graphics.preset;
                let all: Vec<Option<Level>> = Graphics::PRESETS.iter().map(|l| Some(*l)).collect();
                if theme::segments(ui, &mut preset, &all, |l| l.map(|l| l.label()).unwrap_or("Custom"), true)
                    && let Some(l) = preset
                {
                    s.graphics = Graphics::preset(l);
                }
                if s.graphics.preset.is_none() {
                    ui.add_space(6.0);
                    theme::tag(ui, "custom", PAPER);
                }
            });
            ui.label(theme::rich("Low and Medium are meant for laptops and older graphics cards.").small().color(DIM));
            ui.add_space(10.0);
            let before = s.graphics;
            egui::Grid::new("graphics_grid").num_columns(3).spacing([14.0, 8.0]).show(ui, |ui| {
                let g = &mut s.graphics;
                level_row(ui, "Planet surface", &mut g.surface, &SURFACE, |l| match l {
                    Level::Off | Level::Low => "plain colours",
                    Level::Medium => "detail noise, rock slopes, ocean glint",
                    Level::High => "+ bump mapping, waves, cloud shadows",
                    Level::Ultra => "+ finest ground detail",
                });
                level_row(ui, "Shadows", &mut g.shadows, &Level::ALL, |l| match l {
                    Level::Off => "no sun shadows",
                    Level::Low => "1024 px, 2 cascades",
                    Level::Medium => "2048 px, 3 cascades, soft",
                    Level::High => "2048 px, 4 cascades, soft",
                    Level::Ultra => "4096 px, 4 cascades, soft",
                });
                level_row(ui, "Atmosphere", &mut g.atmosphere, &Level::ALL, |l| match l {
                    Level::Off => "no air glow",
                    Level::Low => "approximate scattering",
                    Level::Medium => "ray-marched, 8 steps",
                    Level::High => "ray-marched, 12 steps",
                    Level::Ultra => "ray-marched, 16 steps",
                });
                level_row(ui, "Clouds", &mut g.clouds, &Level::ALL, |l| match l {
                    Level::Off => "no clouds",
                    Level::Low => "simple clouds",
                    Level::Medium => "+ cloud shadows on the ground",
                    Level::High => "+ more detail, self-shadowing",
                    Level::Ultra => "finest cloud detail",
                });
                level_row(ui, "Planet mesh", &mut g.planet_mesh, &MESH, |_| "applies to the next match");
                row_label(ui, "Anti-aliasing");
                smooth_hover(ui, |ui| {
                    egui::ComboBox::from_id_salt("aa")
                        .selected_text(tr(g.antialiasing.label()))
                        .width(110.0)
                        .show_ui(ui, |ui| {
                            for a in AntiAliasing::ALL {
                                ui.selectable_value(&mut g.antialiasing, a, tr(a.label()));
                            }
                        })
                        .response
                });
                ui.label(theme::rich("smooth edges").small().color(DIM));
                ui.end_row();
                row_label(ui, "Bloom");
                ui.checkbox(&mut g.bloom, "");
                ui.label(theme::rich("glow around the sun, engines and lights").small().color(DIM));
                ui.end_row();
            });
            if s.graphics != before {
                s.graphics.preset = None;
            }
            ui.add_space(16.0);
            theme::section(ui, "02", "Sound, camera, interface");
            egui::Grid::new("misc_grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                row_label(ui, "Language");
                language_picker(ui, &mut s.language);
                ui.end_row();
                row_label(ui, "Volume");
                ui.add(egui::Slider::new(&mut s.volume, 0.0..=1.0).show_value(true));
                ui.end_row();
                row_label(ui, "Assistant").tip("ARIA reports what happens: attacks, finished buildings and research");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut s.assistant, tr("Subtitles"));
                    ui.add_enabled(s.assistant, egui::Checkbox::new(&mut s.assistant_voice, tr("Voice")));
                });
                ui.end_row();
                row_label(ui, "Camera speed");
                ui.add(egui::Slider::new(&mut s.camera_speed, 0.3..=3.0));
                ui.end_row();
                row_label(ui, "Interface size").tip("Grows with the window on its own; this makes everything bigger or smaller on top");
                ui.horizontal(|ui| {
                    // Steps instead of a slider: the slider would move under the pointer.
                    let i = crate::settings::UI_SCALES.iter().position(|v| (*v - s.ui_scale).abs() < 0.01).unwrap_or(2);
                    if smooth(ui, i > 0, egui::Button::new(theme::rich("A−").size(14.0)).min_size(egui::vec2(36.0, 30.0))).clicked() {
                        s.ui_scale = crate::settings::UI_SCALES[i - 1];
                    }
                    ui.label(theme::mono(format!("{:.0} %", s.ui_scale * 100.0), 15.0).color(PAPER));
                    if smooth(ui, i + 1 < crate::settings::UI_SCALES.len(), egui::Button::new(theme::rich("A+").size(18.0)).min_size(egui::vec2(36.0, 30.0))).clicked() {
                        s.ui_scale = crate::settings::UI_SCALES[i + 1];
                    }
                    if (s.ui_scale - 1.0).abs() > 0.01 && theme::small_button(ui, "Reset", DIM).clicked() {
                        s.ui_scale = 1.0;
                    }
                });
                ui.end_row();
            });
            ui.add_space(16.0);
            theme::hairline(ui);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(theme::rich("Changes apply at once and are saved.").small().color(DIM));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::button(ui, "Close", 110.0, 36.0).clicked() {
                        close = true;
                    }
                });
            });
        });
    let graphics_changed = s.graphics != settings.graphics;
    let scale_changed = s.ui_scale != settings.ui_scale;
    let language_changed = s.language != settings.language;
    if language_changed {
        settings.language = s.language.clone();
        settings.save();
    }
    if graphics_changed || scale_changed || s.volume != settings.volume || s.assistant != settings.assistant || s.assistant_voice != settings.assistant_voice || s.camera_speed != settings.camera_speed {
        settings.graphics = s.graphics;
        settings.volume = s.volume;
        settings.assistant = s.assistant;
        settings.assistant_voice = s.assistant_voice;
        settings.camera_speed = s.camera_speed;
        settings.ui_scale = s.ui_scale;
        if graphics_changed || scale_changed {
            settings.save();
        } else {
            win.dirty = true;
        }
    }
    if close || !open {
        win.open = false;
        if win.dirty {
            settings.save();
            win.dirty = false;
        }
    }
    Ok(())
}
