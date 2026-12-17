//! ARIA, the commander's assistant: reports what happens ("Construction of your Factory is
//! complete.", "Commander, our base on Kepler is under attack!") as a subtitle in the HUD and,
//! when the language has voice clips, aloud.
//!
//! Events are found by comparing every snapshot with the state before it (no protocol message):
//! buildings finishing, units appearing, finished research, shots hitting my things, my buildings
//! destroyed, the population limit. Every event is a [`Call`]; its key names the voice clip
//! (`assets/audio/voice/<language>/<key>.ogg`) and its English template the sentence, which
//! the language files translate like any other text. `cosmic-conflict --voice-lines <language>`
//! prints every call with its text and how to say it — `tools/make_voice.py` turns that into the
//! clips. Calls are queued by priority, throttled per kind and dropped when they come too late.

use std::collections::{HashMap, VecDeque};

use bevy::prelude::*;
use cc_core::content::ContentDb;
use cc_protocol::*;

use super::world::ClientWorld;
use crate::audio::{Sfx, Sound};
use crate::i18n;
use crate::net::MatchRes;
use crate::settings::Settings;

/// Something the assistant says. Names are the English names of the content (translated when
/// said); planets are named by their English name too.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    Welcome,
    BuildingComplete(String),
    UnitReady(String),
    ResearchComplete(String),
    /// `place`: the planet (`None`: in space); `base`: a building is hit, else units.
    UnderAttack { place: Option<String>, base: bool },
    BuildingLost(String),
    ColonyFounded(String),
    PopulationFull,
    Victory,
    Defeat,
}

fn slug(name: &str) -> String {
    name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

impl Call {
    /// The clip name (and the key of the cooldown).
    pub fn key(&self) -> String {
        match self {
            Call::Welcome => "welcome".into(),
            Call::BuildingComplete(n) => format!("building_complete.{}", slug(n)),
            Call::UnitReady(n) => format!("unit_ready.{}", slug(n)),
            Call::ResearchComplete(n) => format!("research_complete.{}", slug(n)),
            Call::UnderAttack { place: Some(p), base: true } => format!("attack_base.{}", slug(p)),
            Call::UnderAttack { place: Some(p), base: false } => format!("attack_forces.{}", slug(p)),
            Call::UnderAttack { place: None, .. } => "attack_space".into(),
            Call::BuildingLost(n) => format!("building_lost.{}", slug(n)),
            Call::ColonyFounded(p) => format!("colony.{}", slug(p)),
            Call::PopulationFull => "population_full".into(),
            Call::Victory => "victory".into(),
            Call::Defeat => "defeat".into(),
        }
    }

    /// The sentence in English, `{}` where a name goes — the translation key.
    fn template(&self) -> &'static str {
        match self {
            Call::Welcome => "Commander, all systems are online. Awaiting your orders.",
            Call::BuildingComplete(_) => "Construction of your {} is complete.",
            Call::UnitReady(_) => "Your {} is ready.",
            Call::ResearchComplete(_) => "Research on {} is complete.",
            Call::UnderAttack { place: Some(_), base: true } => "Commander, our base on {} is under attack!",
            Call::UnderAttack { place: Some(_), base: false } => "Commander, our forces on {} are under attack!",
            Call::UnderAttack { place: None, .. } => "Commander, our ships are under attack in deep space!",
            Call::BuildingLost(_) => "Commander, the {} has been destroyed.",
            Call::ColonyFounded(_) => "Commander, we have established a colony on {}.",
            Call::PopulationFull => "Population limit reached. We need more housing.",
            Call::Victory => "Victory, Commander! The system is ours.",
            Call::Defeat => "Our last base has fallen. The battle is lost.",
        }
    }

    fn name(&self) -> Option<&str> {
        match self {
            Call::BuildingComplete(n) | Call::UnitReady(n) | Call::ResearchComplete(n) | Call::BuildingLost(n) | Call::ColonyFounded(n) => Some(n),
            Call::UnderAttack { place: Some(p), .. } => Some(p),
            _ => None,
        }
    }

    /// The sentence in the current language; `spoken`: as the text-to-speech has to read it.
    pub fn text(&self, spoken: bool) -> String {
        let say = |s: &str| if spoken { i18n::spoken(s).to_string() } else { i18n::tr(s).to_string() };
        let args: Vec<String> = self.name().map(|n| vec![say(n)]).unwrap_or_default();
        i18n::fill(&say(self.template()), &args)
    }

    #[cfg(test)]
    fn text_in_english(&self) -> String {
        let args: Vec<String> = self.name().map(|n| vec![n.to_string()]).unwrap_or_default();
        i18n::fill(self.template(), &args)
    }

    /// 0 – 3: higher calls go first and are never dropped for being late.
    fn priority(&self) -> u8 {
        match self {
            Call::Victory | Call::Defeat => 3,
            Call::UnderAttack { .. } | Call::BuildingLost(_) => 2,
            Call::Welcome | Call::ResearchComplete(_) | Call::BuildingComplete(_) | Call::ColonyFounded(_) | Call::PopulationFull => 1,
            Call::UnitReady(_) => 0,
        }
    }

    /// The sound before the voice.
    fn sfx(&self) -> Sfx {
        match self {
            Call::UnderAttack { .. } | Call::BuildingLost(_) => Sfx::Alert,
            Call::BuildingComplete(_) | Call::ColonyFounded(_) => Sfx::BuildingDone,
            Call::UnitReady(_) => Sfx::UnitReady,
            Call::ResearchComplete(_) => Sfx::ResearchDone,
            Call::Victory => Sfx::Victory,
            Call::Defeat => Sfx::Defeat,
            Call::Welcome | Call::PopulationFull => Sfx::CommOpen,
        }
    }

    /// Seconds from the sound to the voice.
    fn lead(&self) -> f32 {
        match self.sfx() {
            Sfx::Alert => 0.9,
            Sfx::BuildingDone => 0.6,
            Sfx::ResearchDone => 0.7,
            Sfx::UnitReady => 0.35,
            Sfx::Victory => 1.3,
            Sfx::Defeat => 1.5,
            _ => 0.2,
        }
    }

    /// The same call is not repeated sooner than this (seconds).
    fn cooldown(&self) -> f32 {
        match self {
            Call::UnderAttack { .. } => 25.0,
            Call::BuildingLost(_) => 6.0,
            Call::UnitReady(_) => 10.0,
            Call::PopulationFull => 60.0,
            Call::Victory | Call::Defeat | Call::Welcome => 600.0,
            _ => 3.0,
        }
    }
}

/// Every call the assistant can make in a match (for the voice clips and the tests).
pub fn all_calls(content: &ContentDb) -> Vec<Call> {
    let mut calls = vec![Call::Welcome, Call::PopulationFull, Call::Victory, Call::Defeat, Call::UnderAttack { place: None, base: false }];
    for b in content.buildings.iter().filter(|b| !b.obsolete) {
        calls.push(Call::BuildingComplete(b.name.clone()));
        calls.push(Call::BuildingLost(b.name.clone()));
    }
    calls.extend(content.units.iter().filter(|u| !u.obsolete && !u.piloted()).map(|u| Call::UnitReady(u.name.clone())));
    calls.extend(content.techs.iter().map(|t| Call::ResearchComplete(t.name.clone())));
    for p in cc_core::system::NAMES {
        calls.push(Call::ColonyFounded(p.to_string()));
        calls.push(Call::UnderAttack { place: Some(p.to_string()), base: true });
        calls.push(Call::UnderAttack { place: Some(p.to_string()), base: false });
    }
    calls
}

/// What is being said now.
pub struct Speaking {
    pub text: String,
    pub started: f32,
    pub duration: f32,
}

#[derive(Resource, Default)]
pub struct Assistant {
    queue: VecDeque<(Call, f32)>,
    last: HashMap<String, f32>,
    pub speaking: Option<Speaking>,
    /// A clip that starts when the time comes (after the sound that announces it).
    voice_at: Option<(f32, String)>,
    /// Buildings of mine that were shot at recently (a destroyed one was; a demolished one not).
    hit: HashMap<EntityId, f32>,
}

/// Seconds a subtitle stays after the voice ends.
const LINGER: f32 = 1.6;
/// A call waits at most this long in the queue (lower priorities are dropped after it).
const STALE: f32 = 20.0;
const QUEUE_MAX: usize = 5;

impl Assistant {
    /// A new call, unless the same one was made recently.
    pub fn say(&mut self, call: Call, now: f32) {
        let key = call.key();
        if self.last.get(&key).is_some_and(|t| now - t < call.cooldown()) {
            return;
        }
        // Several attacks at once: one call is enough.
        if matches!(call, Call::UnderAttack { .. }) && self.last.iter().any(|(k, t)| k.starts_with("attack_") && now - t < 8.0) {
            return;
        }
        self.last.insert(key, now);
        let p = call.priority();
        let at = self.queue.iter().position(|(c, _)| c.priority() < p).unwrap_or(self.queue.len());
        self.queue.insert(at, (call, now));
        while self.queue.len() > QUEUE_MAX {
            self.queue.pop_back();
        }
    }

    /// Compares a snapshot with the world before it and makes the calls.
    pub fn observe(&mut self, world: &ClientWorld, snap: &Snapshot, content: &ContentDb, now: f32) {
        let me = world.me;
        // The first snapshot only creates the world: nothing "appears" in it.
        let first = world.stats.is_empty();
        let planet_name = |p: u16| world.system.planet(p).map(|p| p.name.clone());
        let home = world.home_planet();

        // Buildings finished (or founded finished) and lost.
        for s in snap.buildings.iter().filter(|s| s.owner == me) {
            let def = content.building(s.kind);
            let before = world.buildings.get(&s.id).map(|v| v.snap.progress);
            let finished = s.progress >= 1.0 && before.is_none_or(|p| p < 1.0) && !(first && before.is_none());
            if finished {
                if def.core && Some(s.planet) != home {
                    if let Some(p) = planet_name(s.planet) {
                        self.say(Call::ColonyFounded(p), now);
                    }
                } else {
                    self.say(Call::BuildingComplete(def.name.clone()), now);
                }
            }
        }
        for (id, v) in world.buildings.iter().filter(|(_, v)| v.snap.owner == me && v.snap.progress >= 1.0) {
            if snap.buildings.iter().any(|s| s.id == *id) {
                continue;
            }
            if self.hit.get(id).is_some_and(|t| now - t < 8.0) {
                self.say(Call::BuildingLost(content.building(v.snap.kind).name.clone()), now);
            }
        }
        self.hit.retain(|_, t| now - *t < 30.0);

        // Units that appeared.
        if !first {
            for s in snap.units.iter().filter(|s| s.owner == me && !world.units.contains_key(&s.id)) {
                let def = content.unit(s.kind);
                if !def.piloted() {
                    self.say(Call::UnitReady(def.name.clone()), now);
                }
            }
        }

        // Research and housing.
        let (old, new) = (world.my_stats(), snap.players.iter().find(|p| p.id == me));
        if let (Some(old), Some(new)) = (old, new) {
            for t in new.techs.iter().filter(|t| !old.techs.contains(t)) {
                self.say(Call::ResearchComplete(content.tech(*t).name.clone()), now);
            }
            if new.pop_cap > 0 && new.pop >= new.pop_cap && old.pop < old.pop_cap {
                self.say(Call::PopulationFull, now);
            }
        }

        // Shots at my things by someone else.
        for shot in &snap.shots {
            let Some(attacker) = world.owner_of(shot.from) else { continue };
            if attacker == me {
                continue;
            }
            if let Some(b) = world.buildings.get(&shot.to).filter(|b| b.snap.owner == me) {
                self.hit.insert(shot.to, now);
                self.say(Call::UnderAttack { place: planet_name(b.snap.planet), base: true }, now);
            } else if let Some(u) = world.units.get(&shot.to).filter(|u| u.snap.owner == me && !content.unit(u.snap.kind).piloted()) {
                let place = (u.snap.planet != NO_PLANET).then(|| planet_name(u.snap.planet)).flatten();
                self.say(Call::UnderAttack { place, base: false }, now);
            }
        }
    }
}

/// Plays the next call when the assistant is quiet, and ends the one being said.
pub fn assistant_tick(time: Res<Time>, settings: Res<Settings>, mut assistant: ResMut<Assistant>, mut sound: ResMut<Sound>, mres: Res<MatchRes>, mut told: Local<bool>) {
    let now = time.elapsed_secs();
    // The end of the match.
    if let Some(winner) = mres.game_over {
        if !*told {
            *told = true;
            let me = mres.start.as_ref().map(|s| s.you);
            assistant.say(if winner.is_some() && winner == me { Call::Victory } else { Call::Defeat }, now);
        }
    } else {
        *told = false;
    }
    if !settings.assistant {
        assistant.queue.clear();
        assistant.speaking = None;
        assistant.voice_at = None;
        return;
    }
    if let Some((at, file)) = assistant.voice_at.clone()
        && now >= at
    {
        sound.voice(file, 0.9);
        assistant.voice_at = None;
    }
    if assistant.speaking.as_ref().is_some_and(|s| now >= s.started + s.duration) {
        assistant.speaking = None;
        sound.ui(Sfx::CommClose);
    }
    if assistant.speaking.is_some() {
        return;
    }
    while let Some((call, queued)) = assistant.queue.pop_front() {
        if call.priority() < 2 && now - queued > STALE {
            continue;
        }
        let key = call.key();
        let clip = i18n::voice_clips().get(&key).copied().filter(|_| settings.assistant_voice);
        let text = call.text(false);
        let lead = call.lead();
        // Without a clip the subtitle stays as long as it takes to read.
        let spoken_for = clip.unwrap_or(1.2 + text.chars().count() as f32 * 0.055);
        sound.ui(call.sfx());
        if clip.is_some() {
            assistant.voice_at = Some((now + lead, format!("audio/voice/{}/{key}.ogg", i18n::current().code)));
        }
        assistant.speaking = Some(Speaking { text, started: now, duration: lead + spoken_for + LINGER });
        break;
    }
}

/// The welcome call, a moment after the match starts.
pub fn assistant_welcome(time: Res<Time>, world: Option<Res<ClientWorld>>, mut assistant: ResMut<Assistant>, mut since: Local<Option<f32>>) {
    let Some(world) = world else {
        *since = None;
        return;
    };
    if world.stats.is_empty() {
        return;
    }
    let started = *since.get_or_insert(time.elapsed_secs());
    if time.elapsed_secs() - started > 2.5 && started >= 0.0 {
        assistant.say(Call::Welcome, time.elapsed_secs());
        *since = Some(f32::NEG_INFINITY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_clip_names() {
        let content = ContentDb::embedded();
        let calls = all_calls(&content);
        let mut keys: Vec<String> = calls.iter().map(Call::key).collect();
        let n = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), n, "two calls share a clip");
        assert!(keys.iter().all(|k| k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')), "keys are file names");
        assert!(n > 150, "{n} calls");
    }

    #[test]
    fn calls_read_as_sentences_with_the_name_in_place() {
        i18n::set("en");
        assert_eq!(Call::BuildingComplete("Factory".into()).text(false), "Construction of your Factory is complete.");
        assert_eq!(Call::UnderAttack { place: Some("Kepler".into()), base: true }.text(false), "Commander, our base on Kepler is under attack!");
        assert_eq!(Call::UnderAttack { place: None, base: true }.text(false), "Commander, our ships are under attack in deep space!");
        assert_eq!(Call::ResearchComplete("Railguns".into()).text(false), "Research on Railguns is complete.");
    }

    #[test]
    fn every_call_is_said_in_every_language_and_has_a_clip() {
        let content = ContentDb::embedded();
        let calls = all_calls(&content);
        for lang in i18n::LANGUAGES {
            i18n::set(lang.code);
            let clips = i18n::voice_clips();
            for call in &calls {
                let (text, spoken) = (call.text(false), call.text(true));
                assert!(!text.contains('{') && !spoken.contains('{'), "{}: {} leaves a placeholder", lang.code, call.key());
                if lang.code != "en" {
                    assert_ne!(text, Call::text_in_english(call), "{}: {} is not translated", lang.code, call.key());
                    // The voice reads kana, never kanji (the synthesiser would spell them out).
                    assert!(!spoken.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)), "{}: {} has kanji in what is spoken: {spoken}", lang.code, call.key());
                }
                assert!(clips.contains_key(&call.key()), "{}: no voice clip for {} (run tools/make_voice.py {})", lang.code, call.key(), lang.code);
            }
            let keys: std::collections::HashSet<String> = calls.iter().map(Call::key).collect();
            assert!(clips.keys().all(|k| keys.contains(k)), "{}: the voice index lists a call that does not exist", lang.code);
            let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/audio/voice").join(lang.code);
            assert!(clips.keys().all(|k| folder.join(format!("{k}.ogg")).exists()), "{}: a clip of the index is missing", lang.code);
        }
        i18n::set("en");
    }

    #[test]
    fn throttling_orders_and_limits_the_queue() {
        let mut a = Assistant::default();
        a.say(Call::UnitReady("Drone".into()), 0.0);
        a.say(Call::UnitReady("Drone".into()), 1.0);
        assert_eq!(a.queue.len(), 1, "the same call is not repeated at once");
        a.say(Call::UnderAttack { place: Some("Kepler".into()), base: true }, 2.0);
        assert_eq!(a.queue[0].0.priority(), 2, "an attack goes before the ready unit");
        a.say(Call::UnderAttack { place: Some("Orion".into()), base: false }, 3.0);
        assert_eq!(a.queue.len(), 2, "one attack call at a time");
        for (i, n) in ["Trooper", "Lancer", "Sentinel", "Mender", "Fighter", "Surveyor"].iter().enumerate() {
            a.say(Call::UnitReady(n.to_string()), 20.0 + i as f32);
        }
        assert!(a.queue.len() <= QUEUE_MAX);
        assert_eq!(a.queue[0].0.priority(), 2, "the attack stays first");
    }
}
