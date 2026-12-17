//! A top-down map of the star system the current settings generate (setup screens and lobby):
//! the sun, every home planet in its player's colour, neutral planets in their biome colour.

use bevy::prelude::*;
use bevy_egui::egui;
use cc_core::settings::MatchSettings;
use cc_core::system::{Biome, Planet, SUN_RADIUS, StarSystem, generate};
use egui::{Align2, Color32, FontId, Stroke};

use super::player_color32;
use super::theme::Tr as _;
use crate::i18n::tr;
use crate::trf;
use super::theme::{self, DIM, FAINT, INK, LINE, LINE_2, SIGNAL};

/// The last generated system (generation takes a few milliseconds; settings rarely change).
#[derive(Resource, Default)]
pub struct PreviewCache {
    key: Option<(u64, u8, u8, usize)>,
    system: Option<StarSystem>,
}

impl PreviewCache {
    fn get(&mut self, settings: &MatchSettings, players: usize) -> &StarSystem {
        let key = (settings.seed, settings.size as u8, settings.abundance as u8, players);
        if self.key != Some(key) || self.system.is_none() {
            self.system = Some(generate(settings, players));
            self.key = Some(key);
        }
        self.system.as_ref().expect("generated")
    }
}

pub fn biome_color(b: Biome) -> Color32 {
    match b {
        Biome::Terran => Color32::from_rgb(70, 140, 190),
        Biome::Desert => Color32::from_rgb(214, 170, 100),
        Biome::Ice => Color32::from_rgb(205, 228, 245),
        Biome::Volcanic => Color32::from_rgb(170, 60, 40),
        Biome::Barren => Color32::from_rgb(140, 132, 124),
        Biome::Jungle => Color32::from_rgb(60, 150, 70),
        Biome::Toxic => Color32::from_rgb(170, 200, 60),
        Biome::GasGiant => Color32::from_rgb(205, 160, 110),
        Biome::IceGiant => Color32::from_rgb(90, 140, 215),
    }
}

/// Planet type, size and what it is good and bad for (tooltips).
pub fn planet_info(p: &Planet) -> String {
    let t = p.biome.traits();
    let rings = if p.rings { tr(", ringed") } else { "" };
    format!("{} · {}{rings}\n+ {}\n− {}", tr(p.biome.label()), trf!("radius {} m", format!("{:.0}", p.radius)), tr(t.pros), tr(t.cons))
}

/// Draws the system into a square of `size` points. `colors[i]` is the colour of the player on
/// home slot `i` (missing entries are drawn as open seats).
pub fn system_preview(ui: &mut egui::Ui, cache: &mut PreviewCache, settings: &MatchSettings, players: usize, colors: &[u8], size: f32) {
    let players = players.max(1);
    let sys = cache.get(settings, players);
    let (full, resp) = ui.allocate_exact_size(egui::vec2(size, size + 22.0), egui::Sense::hover());
    let rect = egui::Rect::from_min_size(full.min, egui::vec2(size, size));
    let painter = ui.painter_at(full);
    let c = rect.center();
    // A figure with crop marks (website `.fig`) around a round chart.
    painter.rect_filled(rect, 0.0, INK);
    theme::corner_marks(&painter, rect, 12.0, LINE_2);
    painter.circle_stroke(c, size * 0.5 - 6.0, Stroke::new(1.0, LINE));
    painter.hline(rect.left() + 6.0..=rect.left() + 18.0, c.y, Stroke::new(1.0, LINE_2));
    painter.hline(rect.right() - 18.0..=rect.right() - 6.0, c.y, Stroke::new(1.0, LINE_2));
    painter.vline(c.x, rect.top() + 6.0..=rect.top() + 18.0, Stroke::new(1.0, LINE_2));
    painter.vline(c.x, rect.bottom() - 18.0..=rect.bottom() - 6.0, Stroke::new(1.0, LINE_2));
    let extent = sys.planets.iter().map(|p| p.center.length() + p.radius).fold(SUN_RADIUS, f32::max) * 1.08;
    let scale = (size * 0.5 - 8.0) / extent;
    let to_screen = |v: Vec3| c + egui::vec2(v.x, v.z) * scale;
    // Faint stars.
    for i in 0..60u32 {
        let h = i.wrapping_mul(2_654_435_761) ^ (settings.seed as u32);
        let a = (h % 6283) as f32 / 1000.0;
        let r = ((h / 6283) % 1000) as f32 / 1000.0;
        let p = c + egui::vec2(a.cos(), a.sin()) * r.sqrt() * size * 0.48;
        painter.circle_filled(p, 0.8, Color32::from_white_alpha(40 + (h % 60) as u8));
    }
    // The ring the home planets sit on.
    if let Some(home) = sys.planets.iter().find(|p| p.home.is_some()) {
        let r = egui::vec2(home.center.x, home.center.z).length() * scale;
        painter.circle_stroke(c, r, Stroke::new(1.0, Color32::from_white_alpha(22)));
    }
    // Sun with a glow.
    let sun_r = (SUN_RADIUS * scale).max(5.0);
    for k in (1..=4).rev() {
        painter.circle_filled(c, sun_r * (1.0 + k as f32 * 0.35), Color32::from_rgba_unmultiplied(255, 190, 80, 10 * k as u8));
    }
    painter.circle_filled(c, sun_r, Color32::from_rgb(255, 214, 120));
    let hover = resp.hover_pos();
    let mut tip: Option<String> = None;
    for p in &sys.planets {
        let at = to_screen(p.center);
        let r = (p.radius * scale * 1.6).max(3.0);
        if p.rings {
            painter.line_segment([at - egui::vec2(r * 2.0, -r * 0.5), at + egui::vec2(r * 2.0, -r * 0.5)], Stroke::new(1.5, Color32::from_rgba_unmultiplied(220, 200, 160, 150)));
        }
        painter.circle_filled(at, r, biome_color(p.biome));
        // Day side: lighter towards the sun.
        let towards = (c - at).normalized() * r * 0.35;
        painter.circle_filled(at + towards, r * 0.55, Color32::from_white_alpha(28));
        if let Some(slot) = p.home {
            let color = colors.get(slot as usize).map(|c| player_color32(*c)).unwrap_or(DIM);
            painter.circle_stroke(at, r + 2.5, Stroke::new(2.0, color));
            if colors.get(slot as usize).is_none() {
                painter.text(at, Align2::CENTER_CENTER, "?", FontId::proportional(r.max(8.0)), Color32::from_white_alpha(180));
            }
        }
        if let Some(h) = hover
            && h.distance(at) <= r + 3.0
        {
            let deposits = sys.deposits.iter().filter(|d| d.planet == p.id).count();
            let kind = tr(if p.home.is_some() { "home world" } else { "neutral" });
            tip = Some(trf!("{} ({}, {} deposits)\n{}", p.name, kind, deposits, planet_info(p)));
        }
    }
    let neutrals = sys.planets.iter().filter(|p| p.home.is_none()).count();
    // Caption (website `figcaption`): a signal tag, then the facts.
    let tag = theme::caps_galley(&painter, "Map", 11.0);
    let text = theme::caps_galley(&painter, &trf!("{} home · {} neutral", players, neutrals), 11.0);
    let y = full.bottom() - tag.size().y;
    let tag_w = tag.size().x;
    painter.galley(egui::pos2(rect.left(), y), tag, SIGNAL);
    painter.galley(egui::pos2(rect.left() + tag_w + 8.0, y), text, FAINT);
    if let Some(t) = tip {
        resp.tip(t);
    }
}
