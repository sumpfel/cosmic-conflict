//! Interface languages.
//!
//! The English text *is* the key (like gettext): `tr("Start match")` returns the translation in
//! the current language, or the text itself when there is none, so the game never shows a hole
//! and English needs no file. The `ui::theme` widgets translate the text they draw, so most of
//! the interface needs no call at all; sentences with values use `trf!("{} ready.", name)`.
//!
//! **Adding a language** (see `docs/LANGUAGES.md`): copy `assets/lang/ja.ron`, translate the
//! values, add one row to `LANGUAGES` below and run `tools/make_lang_font.py` when the script
//! needs glyphs the interface fonts lack (it subsets a CJK font to the characters the language
//! files use). Entries with a `topic` are also the vocabulary of the lobby's learning game.
//!
//! File format, one RON map per language, English text → translation:
//!
//! ```ron
//! {
//!     "Start match": "試合開始",                                                      // plain
//!     "Metal": (text: "金属", reading: "kinzoku", topic: "Resources"),                // vocabulary
//!     "{} ready.": "{0}が完成しました。",                                             // placeholders
//! }
//! ```
//!
//! `{}` is replaced by the arguments in order, `{0}`, `{1}` … by position (other languages
//! order the words differently). Keys with `{}` also match server messages ("Barracks ready.").

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::Deserialize;

/// A language the game can show.
pub struct LangInfo {
    /// Short code stored in the settings ("en", "ja", "de" …).
    pub code: &'static str,
    /// Its name in its own language, for the language picker.
    pub native: &'static str,
    /// Its name in English (a key of the other languages' files).
    pub english: &'static str,
    /// The translation file; empty for the language the source text is written in.
    pub source: &'static str,
    /// The voice clips of the assistant that exist for this language: one `key<TAB>seconds` per
    /// line (`assets/audio/voice/<code>/index.txt`, written by `tools/make_voice.py`; may be empty).
    pub voice: &'static str,
}

/// Every language, English first (the source text, no file). **Add new languages here.**
pub const LANGUAGES: &[LangInfo] = &[
    LangInfo { code: "en", native: "English", english: "English", source: "", voice: include_str!("../assets/audio/voice/en/index.txt") },
    LangInfo { code: "ja", native: "日本語", english: "Japanese", source: include_str!("../assets/lang/ja.ron"), voice: include_str!("../assets/audio/voice/ja/index.txt") },
];

pub const DEFAULT: &str = "en";

/// One translated text. `reading` (how to pronounce it, e.g. romaji) and `topic` are for the
/// vocabulary game: only entries with a `topic` are quizzed.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Entry {
    pub text: String,
    #[serde(default)]
    pub reading: Option<String>,
    #[serde(default)]
    pub topic: Option<String>,
    /// How to say it for the assistant's text-to-speech when `text` is not pronounceable as it is
    /// (Japanese: the kana of a kanji word).
    #[serde(default)]
    pub spoken: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Raw {
    Plain(String),
    Full(Entry),
}

/// A word of the vocabulary game.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub english: String,
    pub text: String,
    pub reading: Option<String>,
    pub topic: String,
}

struct Table {
    entries: BTreeMap<String, Entry>,
    /// Keys with `{}`, split at the placeholders: server messages are matched against them.
    patterns: Vec<(Vec<String>, String)>,
}

fn parse(source: &str) -> Result<Table, String> {
    let raw: BTreeMap<String, Raw> = ron::from_str(source).map_err(|e| e.to_string())?;
    let entries: BTreeMap<String, Entry> = raw
        .into_iter()
        .map(|(k, v)| {
            (
                k,
                match v {
                    Raw::Plain(text) => Entry { text, ..Default::default() },
                    Raw::Full(e) => e,
                },
            )
        })
        .collect();
    let patterns = entries.keys().filter(|k| k.contains("{}")).map(|k| (k.split("{}").map(str::to_string).collect(), k.clone())).collect();
    Ok(Table { entries, patterns })
}

fn tables() -> &'static Vec<Table> {
    static TABLES: OnceLock<Vec<Table>> = OnceLock::new();
    TABLES.get_or_init(|| {
        LANGUAGES
            .iter()
            .map(|l| {
                if l.source.is_empty() {
                    Table { entries: BTreeMap::new(), patterns: Vec::new() }
                } else {
                    // The tests check every file; a broken one must not stop the game.
                    parse(l.source).unwrap_or_else(|e| {
                        eprintln!("language file {}: {e}", l.code);
                        Table { entries: BTreeMap::new(), patterns: Vec::new() }
                    })
                }
            })
            .collect()
    })
}

static CURRENT: AtomicUsize = AtomicUsize::new(0);

fn index_of(code: &str) -> Option<usize> {
    LANGUAGES.iter().position(|l| l.code == code)
}

/// Switches the language (an unknown code selects English).
pub fn set(code: &str) {
    CURRENT.store(index_of(code).unwrap_or(0), Ordering::Relaxed);
}

pub fn current() -> &'static LangInfo {
    &LANGUAGES[CURRENT.load(Ordering::Relaxed)]
}

/// The language the system is set to, if the game has it (`LC_ALL`, `LC_MESSAGES`, `LANG`).
pub fn detect() -> &'static str {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(var) {
            let lang = v.split(['_', '.', '@', '-']).next().unwrap_or("");
            if let Some(l) = LANGUAGES.iter().find(|l| l.code == lang) {
                return l.code;
            }
        }
    }
    DEFAULT
}

/// The name a player has until they pick one: "Commander" in the current language.
pub fn default_name() -> &'static str {
    tr("Commander")
}

/// Is `name` the untouched default of some language? (It follows the language, a chosen name never.)
pub fn is_default_name(name: &str) -> bool {
    name == "Commander" || tables().iter().any(|t| t.entries.get("Commander").is_some_and(|e| e.text == name))
}

/// Dev helper `CC_I18N_MISSING=1`: prints every text without a translation once.
fn log_missing(key: &str) {
    static ON: OnceLock<bool> = OnceLock::new();
    static SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("CC_I18N_MISSING").is_some())
        && key.chars().any(|c| c.is_ascii_alphabetic())
        && key.chars().all(|c| (c as u32) < 0x3000)
        && SEEN.get_or_init(Default::default).lock().is_ok_and(|mut s| s.insert(key.to_string()))
    {
        eprintln!("i18n: no {} translation for {key:?}", current().code);
    }
}

/// The text in the current language, or `key` itself.
pub fn tr(key: &str) -> &str {
    let i = CURRENT.load(Ordering::Relaxed);
    if i == 0 {
        return key;
    }
    match tables()[i].entries.get(key) {
        Some(e) => &e.text,
        None => {
            log_missing(key);
            key
        }
    }
}

/// What the voice says for a text: its `spoken` form, else its translation, else the text itself.
pub fn spoken(key: &str) -> &str {
    let i = CURRENT.load(Ordering::Relaxed);
    if i == 0 {
        return key;
    }
    tables()[i].entries.get(key).map_or(key, |e| e.spoken.as_deref().unwrap_or(&e.text))
}

/// The voice clips of the current language: key → length in seconds.
pub fn voice_clips() -> &'static std::collections::HashMap<String, f32> {
    static CLIPS: OnceLock<Vec<std::collections::HashMap<String, f32>>> = OnceLock::new();
    &CLIPS.get_or_init(|| {
        LANGUAGES
            .iter()
            .map(|l| l.voice.lines().filter_map(|line| line.split_once('\t')).filter_map(|(k, s)| Some((k.to_string(), s.trim().parse().ok()?))).collect())
            .collect()
    })[CURRENT.load(Ordering::Relaxed)]
}

/// Fills `{}` (in order) and `{0}`, `{1}` … (by position) of a template.
pub fn fill(template: &str, args: &[String]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut next = 0;
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find('}') else { break };
        let name = &rest[1..end];
        let index = if name.is_empty() {
            next += 1;
            Some(next - 1)
        } else {
            name.parse::<usize>().ok()
        };
        match index.and_then(|i| args.get(i)) {
            Some(a) => out.push_str(a),
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// A sentence with values: `trf!("{} ready.", name)`; the text is the translation key.
#[macro_export]
macro_rules! trf {
    ($key:expr $(, $arg:expr)* $(,)?) => {
        $crate::i18n::fill($crate::i18n::tr($key), &[$($arg.to_string()),*])
    };
}

/// Text that may be a sentence built by the server ("Barracks ready.", "Research complete:
/// Lasers."): an exact translation, else a pattern with `{}` whose values are translated too.
pub fn tr_text(text: &str) -> Cow<'_, str> {
    text_in(CURRENT.load(Ordering::Relaxed), text)
}

fn text_in(language: usize, text: &str) -> Cow<'_, str> {
    if language == 0 {
        return Cow::Borrowed(text);
    }
    let table = &tables()[language];
    if let Some(e) = table.entries.get(text) {
        return Cow::Borrowed(&e.text);
    }
    for (pieces, key) in &table.patterns {
        if let Some(args) = capture(pieces, text) {
            let args: Vec<String> = args.into_iter().map(|a| table.entries.get(a).map_or(a, |e| e.text.as_str()).to_string()).collect();
            return Cow::Owned(fill(&table.entries[key].text, &args));
        }
    }
    Cow::Borrowed(text)
}

/// The parts of `text` standing where a pattern has `{}` (pieces are the fixed texts between).
fn capture<'a>(pieces: &[String], text: &'a str) -> Option<Vec<&'a str>> {
    let (first, rest) = pieces.split_first()?;
    let mut text = text.strip_prefix(first.as_str())?;
    let mut out = Vec::new();
    for (n, piece) in rest.iter().enumerate() {
        if n + 1 == rest.len() {
            // The last piece must end the text.
            let value = text.strip_suffix(piece.as_str())?;
            if value.is_empty() {
                return None;
            }
            out.push(value);
        } else {
            let at = text.find(piece.as_str()).filter(|at| *at > 0)?;
            out.push(&text[..at]);
            text = &text[at + piece.len()..];
        }
    }
    Some(out)
}

/// Languages the vocabulary game can teach: everything but the source language that has words.
pub fn learnable() -> Vec<&'static LangInfo> {
    LANGUAGES.iter().enumerate().skip(1).filter(|(i, _)| tables()[*i].entries.values().any(|e| e.topic.is_some())).map(|(_, l)| l).collect()
}

/// The words of a language for the vocabulary game, in a fixed order.
pub fn vocabulary(code: &str) -> Vec<Word> {
    let Some(i) = index_of(code) else { return Vec::new() };
    tables()[i]
        .entries
        .iter()
        .filter_map(|(en, e)| e.topic.as_ref().map(|t| Word { english: en.clone(), text: e.text.clone(), reading: e.reading.clone(), topic: t.clone() }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn files_under(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                files_under(&p, ext, out);
            } else if p.extension().is_some_and(|x| x == ext) {
                out.push(p);
            }
        }
    }

    /// Placeholders of a text: the number of `{}` and the highest `{n}` + 1.
    fn placeholders(text: &str) -> (usize, usize) {
        let mut empty = 0;
        let mut indexed = 0;
        let mut rest = text;
        while let Some(at) = rest.find('{') {
            let Some(end) = rest[at..].find('}') else { break };
            match &rest[at + 1..at + end] {
                "" => empty += 1,
                n => indexed = indexed.max(n.parse::<usize>().map_or(0, |n| n + 1)),
            }
            rest = &rest[at + end + 1..];
        }
        (empty, indexed)
    }

    #[test]
    fn fills_placeholders_in_order_and_by_position() {
        let a = ["a".to_string(), "b".to_string()];
        assert_eq!(fill("{} then {}", &a), "a then b");
        assert_eq!(fill("{1} before {0}", &a), "b before a");
        assert_eq!(fill("{} and {} and {}", &a), "a and b and {}", "a missing argument stays visible");
        assert_eq!(fill("no values", &a), "no values");
        assert_eq!(fill("100 % {", &a), "100 % {", "a stray brace stays as it is");
    }

    #[test]
    fn patterns_capture_the_values() {
        let p = |s: &str| s.split("{}").map(str::to_string).collect::<Vec<_>>();
        assert_eq!(capture(&p("{} ready."), "Barracks ready."), Some(vec!["Barracks"]));
        assert_eq!(capture(&p("{} founded on {}."), "Outpost founded on Mars."), Some(vec!["Outpost", "Mars"]));
        assert_eq!(capture(&p("Research complete: {}."), "Research complete: Lasers."), Some(vec!["Lasers"]));
        assert_eq!(capture(&p("{} ready."), "Barracks done."), None);
        assert_eq!(capture(&p("{} ready."), " ready."), None, "a value is never empty");
    }

    #[test]
    fn english_is_the_identity() {
        assert_eq!(tr("Anything at all"), "Anything at all");
        assert_eq!(text_in(0, "Barracks ready."), "Barracks ready.");
    }

    #[test]
    fn server_messages_are_translated_with_their_values() {
        let ja = index_of("ja").unwrap();
        assert_eq!(text_in(ja, "Factory ready."), "工場が完成しました。");
        assert_eq!(text_in(ja, "Research complete: Focused Lasers."), "研究完了:集束レーザー。");
        assert_eq!(text_in(ja, "Outpost founded on Kepler."), "前哨基地をケプラーに設立しました。");
        assert_eq!(text_in(ja, "Land first."), "先に着陸してください。");
        assert_eq!(text_in(ja, "Something unknown."), "Something unknown.");
    }

    #[test]
    fn every_language_file_parses_without_duplicates_and_keeps_its_placeholders() {
        for (i, l) in LANGUAGES.iter().enumerate().skip(1) {
            let table = parse(l.source).unwrap_or_else(|e| panic!("{}: {e}", l.code));
            assert!(table.entries.len() > 100, "{} is nearly empty", l.code);
            // RON maps accept a key twice (the last wins): count the keys in the text.
            let mut seen = HashSet::new();
            for line in l.source.lines().map(str::trim_start).filter(|l| l.starts_with('"')) {
                let key = line[1..].split("\":").next().unwrap_or("");
                assert!(seen.insert(key.to_string()), "{}: duplicate key {key:?}", l.code);
            }
            for (key, e) in &table.entries {
                assert!(!e.text.is_empty(), "{}: {key:?} has no text", l.code);
                let (k_empty, k_indexed) = placeholders(key);
                let (t_empty, t_indexed) = placeholders(&e.text);
                assert_eq!(k_indexed, 0, "keys use plain {{}}: {key:?}");
                if t_empty > 0 {
                    assert_eq!(t_empty, k_empty, "{}: {key:?} and its translation take different numbers of values", l.code);
                } else {
                    assert!(t_indexed <= k_empty, "{}: {key:?} translation names a value the text lacks", l.code);
                }
            }
            for (key, e) in &table.entries {
                if let Some(topic) = &e.topic {
                    assert!(table.entries.contains_key(topic), "{}: the topic {topic:?} of {key:?} needs a translation", l.code);
                }
            }
            let _ = i;
        }
    }

    #[test]
    fn every_text_of_a_language_file_is_used_by_the_game() {
        // Typos in a key make a text silently stay English: every key must be a string literal of the
        // game (source, data rows) — vocabulary-only entries and the derived texts are exempt.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        for dir in ["game/src", "cc_core/src", "cc_sim/src", "cc_protocol/src", "cc_server/src"] {
            files_under(&root.join(dir), "rs", &mut files);
        }
        files_under(&root.join("../data"), "ron", &mut files);
        let mut code = String::new();
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            // The server writes "{name} ready."; keys write "{} ready.".
            let mut plain = String::new();
            let mut rest = text.as_str();
            while let Some(at) = rest.find('{') {
                plain.push_str(&rest[..at]);
                rest = &rest[at..];
                match rest.find('}') {
                    Some(end) if rest[1..end].chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':' || c == '.' || c == '?') && !rest[1..end].is_empty() && end < 24 => {
                        plain.push_str("{}");
                        rest = &rest[end + 1..];
                    }
                    _ => {
                        plain.push('{');
                        rest = &rest[1..];
                    }
                }
            }
            plain.push_str(rest);
            code.push_str(&plain);
            code.push_str(&text);
        }
        // Texts the code makes from other texts (`to_lowercase()`, `{:?}` of an enum).
        const DERIVED: &[&str] = &["sight", "radar", "seismic", "deep space", "detection", "Idle", "Moving", "Attacking", "Building"];
        for l in LANGUAGES.iter().skip(1) {
            let table = parse(l.source).unwrap();
            for (key, e) in &table.entries {
                let is_topic = table.entries.values().any(|o| o.topic.as_ref() == Some(key));
                if e.topic.is_some() || is_topic || DERIVED.contains(&key.as_str()) || LANGUAGES.iter().any(|o| o.english == key) {
                    continue;
                }
                let escaped = key.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
                assert!(code.contains(&format!("\"{escaped}\"")), "{}: no `\"{key}\"` in the game (typo, or no longer used?)", l.code);
            }
        }
    }

    #[test]
    fn learnable_languages_have_enough_words_for_the_quiz() {
        let languages = learnable();
        assert!(languages.iter().any(|l| l.code == "ja"));
        for l in languages {
            let words = vocabulary(l.code);
            assert!(words.len() >= 40, "{}: only {} words", l.code, words.len());
            let texts: HashSet<&str> = words.iter().map(|w| w.text.as_str()).collect();
            assert!(texts.len() * 10 >= words.len() * 9, "{}: too many words share one translation", l.code);
        }
    }

    #[test]
    fn the_registry_is_consistent() {
        assert_eq!(LANGUAGES[0].code, DEFAULT, "English (the source text) comes first");
        let mut codes: Vec<&str> = LANGUAGES.iter().map(|l| l.code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), LANGUAGES.len(), "language codes are unique");
        assert_eq!(index_of("ja"), Some(1));
        assert_eq!(index_of("xx"), None);
    }
}
