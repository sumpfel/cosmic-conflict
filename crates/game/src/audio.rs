//! Sound effects. Other systems request sounds through the `Sound` resource:
//! `sound.ui(Sfx::Order)` for interface sounds and `sound.at(Sfx::FireLaser, position)` for
//! things in the world, which get quieter with the distance from the camera. Sounds are played
//! once per frame (the loudest of each kind), with a little random pitch so a battle does not
//! sound like one sample on repeat. The files are synthesised by `tools/synth_sounds.py`.
//! `CC_MUTE=1` silences everything (test runs).

use bevy::audio::{PlaybackSettings, Volume};
use bevy::prelude::*;
use cc_core::content::DamageKind;

use crate::settings::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sfx {
    Select,
    Order,
    Attack,
    Place,
    Error,
    BuildingDone,
    UnitReady,
    ResearchDone,
    /// An enemy attacks us (the assistant announces it).
    Alert,
    Victory,
    Defeat,
    /// The assistant starts / stops talking.
    CommOpen,
    CommClose,
    Explosion,
    ExplosionLarge,
    Click,
    FireKinetic,
    FireLaser,
    FireExplosive,
    FirePlasma,
    FireIon,
}

impl Sfx {
    fn file(self) -> &'static str {
        match self {
            Sfx::Select => "audio/select.ogg",
            Sfx::Order => "audio/order.ogg",
            Sfx::Attack => "audio/order_attack.ogg",
            Sfx::Place => "audio/place.ogg",
            Sfx::Error => "audio/error.ogg",
            Sfx::BuildingDone => "audio/building_done.ogg",
            Sfx::UnitReady => "audio/unit_ready.ogg",
            Sfx::ResearchDone => "audio/research_done.ogg",
            Sfx::Alert => "audio/alert.ogg",
            Sfx::Victory => "audio/victory.ogg",
            Sfx::Defeat => "audio/defeat.ogg",
            Sfx::CommOpen => "audio/comm_open.ogg",
            Sfx::CommClose => "audio/comm_close.ogg",
            Sfx::Explosion => "audio/explosion_small.ogg",
            Sfx::ExplosionLarge => "audio/explosion_large.ogg",
            Sfx::Click => "audio/ui_click.ogg",
            Sfx::FireKinetic => "audio/fire_kinetic.ogg",
            Sfx::FireLaser => "audio/fire_laser.ogg",
            Sfx::FireExplosive => "audio/fire_explosive.ogg",
            Sfx::FirePlasma => "audio/fire_plasma.ogg",
            Sfx::FireIon => "audio/fire_ion.ogg",
        }
    }

    /// Loudness of the file (they are all normalised to the same peak).
    fn gain(self) -> f32 {
        match self {
            Sfx::Click => 0.45,
            Sfx::Select => 0.35,
            Sfx::Order => 0.4,
            Sfx::Attack => 0.4,
            Sfx::Place => 0.6,
            Sfx::Error => 0.3,
            Sfx::BuildingDone | Sfx::UnitReady | Sfx::ResearchDone => 0.5,
            Sfx::Alert => 0.45,
            Sfx::Victory | Sfx::Defeat => 0.6,
            Sfx::CommOpen | Sfx::CommClose => 0.35,
            Sfx::Explosion => 0.55,
            Sfx::ExplosionLarge => 0.8,
            Sfx::FireKinetic => 0.3,
            Sfx::FireLaser => 0.22,
            Sfx::FireExplosive => 0.4,
            Sfx::FirePlasma => 0.4,
            Sfx::FireIon => 0.25,
        }
    }

    /// How much the pitch varies (± fraction): effects that repeat a lot vary more.
    fn pitch_spread(self) -> f32 {
        match self {
            Sfx::FireKinetic | Sfx::FireLaser | Sfx::FireIon | Sfx::Explosion => 0.12,
            Sfx::FireExplosive | Sfx::FirePlasma | Sfx::ExplosionLarge => 0.08,
            Sfx::Click | Sfx::Select | Sfx::Order | Sfx::Attack => 0.03,
            _ => 0.0,
        }
    }

    /// The sound of a weapon of this damage kind.
    pub fn fire(kind: DamageKind) -> Sfx {
        match kind {
            DamageKind::Kinetic => Sfx::FireKinetic,
            DamageKind::Laser => Sfx::FireLaser,
            DamageKind::Explosive => Sfx::FireExplosive,
            DamageKind::Plasma => Sfx::FirePlasma,
            DamageKind::Ion => Sfx::FireIon,
        }
    }
}

/// Distance at which a sound in the world is half as loud (squared fall-off).
const REFERENCE_DISTANCE: f32 = 90.0;
/// Quieter than this is not played at all.
const AUDIBLE: f32 = 0.05;

/// How loud a sound `distance` metres from the camera is, 0..1.
pub fn attenuation(distance: f32) -> f32 {
    1.0 / (1.0 + (distance / REFERENCE_DISTANCE).powi(2))
}

#[derive(Resource, Default)]
pub struct Sound {
    /// What to play this frame: the sound and its loudness 0..1 (the loudest of a kind wins).
    queue: Vec<(Sfx, f32)>,
    /// World sounds wait here for the camera position (`play_sounds` has the camera).
    world: Vec<(Sfx, Vec3)>,
    /// Extra files to play (the assistant's voice), with their gain.
    voices: Vec<(String, f32)>,
}

impl Sound {
    /// An interface sound.
    pub fn ui(&mut self, s: Sfx) {
        self.add(s, 1.0);
    }

    /// A sound at a position in the world.
    pub fn at(&mut self, s: Sfx, position: Vec3) {
        self.world.push((s, position));
    }

    /// A voice clip (`audio/voice/…`).
    pub fn voice(&mut self, file: String, gain: f32) {
        self.voices.push((file, gain));
    }

    fn add(&mut self, s: Sfx, loudness: f32) {
        match self.queue.iter_mut().find(|(k, _)| *k == s) {
            Some((_, l)) => *l = l.max(loudness),
            None => self.queue.push((s, loudness)),
        }
    }
}

pub struct SoundPlugin;

impl Plugin for SoundPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Sound>().add_systems(PostUpdate, play_sounds);
    }
}

fn play_sounds(
    mut commands: Commands,
    mut sound: ResMut<Sound>,
    assets: Res<AssetServer>,
    settings: Res<Settings>,
    camera: Query<&GlobalTransform, With<Camera3d>>,
) {
    let muted = std::env::var("CC_MUTE").is_ok();
    let listener = camera.iter().next().map(|t| t.translation());
    let world: Vec<(Sfx, Vec3)> = sound.world.drain(..).collect();
    for (s, at) in world {
        // Without a camera (menus) everything counts as close.
        let loudness = listener.map_or(1.0, |l| attenuation(l.distance(at)));
        if loudness >= AUDIBLE {
            sound.add(s, loudness);
        }
    }
    let voices: Vec<(String, f32)> = sound.voices.drain(..).collect();
    let queue: Vec<(Sfx, f32)> = sound.queue.drain(..).collect();
    if muted || settings.volume <= 0.0 {
        return;
    }
    for (s, loudness) in queue {
        let speed = 1.0 + s.pitch_spread() * (rand::random::<f32>() * 2.0 - 1.0);
        commands.spawn((
            AudioPlayer::new(assets.load(s.file())),
            PlaybackSettings::DESPAWN.with_volume(Volume::Linear(s.gain() * loudness.sqrt() * settings.volume)).with_speed(speed),
        ));
    }
    for (file, gain) in voices {
        commands.spawn((AudioPlayer::new(assets.load(file)), PlaybackSettings::DESPAWN.with_volume(Volume::Linear(gain * settings.volume))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_sounds_are_quieter_and_very_far_ones_silent() {
        assert!((attenuation(0.0) - 1.0).abs() < 1e-6);
        assert!(attenuation(90.0) > 0.45 && attenuation(90.0) < 0.55);
        assert!(attenuation(200.0) < attenuation(100.0));
        assert!(attenuation(2000.0) < AUDIBLE);
    }

    #[test]
    fn the_loudest_sound_of_a_kind_wins_and_every_kind_has_a_file() {
        let mut s = Sound::default();
        s.add(Sfx::FireLaser, 0.2);
        s.add(Sfx::FireLaser, 0.7);
        s.add(Sfx::FireLaser, 0.4);
        assert_eq!(s.queue, vec![(Sfx::FireLaser, 0.7)]);
        for kind in [DamageKind::Kinetic, DamageKind::Laser, DamageKind::Explosive, DamageKind::Plasma, DamageKind::Ion] {
            let file = Sfx::fire(kind).file();
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(file);
            assert!(path.exists(), "{file} is missing (python3 tools/synth_sounds.py)");
        }
    }

    #[test]
    fn all_sound_files_exist() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        for s in [
            Sfx::Select, Sfx::Order, Sfx::Attack, Sfx::Place, Sfx::Error, Sfx::BuildingDone, Sfx::UnitReady, Sfx::ResearchDone,
            Sfx::Alert, Sfx::Victory, Sfx::Defeat, Sfx::CommOpen, Sfx::CommClose, Sfx::Explosion, Sfx::ExplosionLarge, Sfx::Click,
        ] {
            assert!(root.join(s.file()).exists(), "{} is missing", s.file());
        }
    }
}
