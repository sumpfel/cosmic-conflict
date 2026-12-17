# Languages

The interface is available in English (the source text) and Japanese. Adding a language is a
translation file plus one line of code.

## How it works (`crates/game/src/i18n.rs`)

- **The English text is the key** (like gettext): `tr("Start match")` returns the translation, or
  the English text when there is none, so a missing translation is never a hole.
- The `ui::theme` widgets (`caps`, `label`, `title`, `strong`, `button`, `tile`, `tag`, `segments`,
  `section`, tooltips through `.tip(..)`, `theme::rich(..)` instead of `RichText::new`) translate the
  text they draw, so most screens need no call. Content (`name` / `description` of
  `data/*.ron`) is translated the same way, by its English text.
- Sentences with values: `trf!("{} ready.", name)` — `{}` in order, `{0}` `{1}` by position, because
  other languages order the words differently. One key per plural form (`"{} human"`, `"{} humans"`).
- Messages the server builds ("Factory ready.", "X joined.") are matched against keys with `{}`
  (`tr_text`), the values inside are translated too.
- Raw text of data (key caps like `Space`, the words of the quiz) is not translated: `theme::raw_galley`.

## Adding a language

1. Copy `crates/game/assets/lang/ja.ron` to `<code>.ron` (`de`, `ko` …) and translate the values.
   `python3 tools/i18n_missing.py <code>` lists what is still missing, `CC_I18N_MISSING=1 cargo run`
   prints what the screens asked for and did not find.
2. Add a row to `LANGUAGES` in `i18n.rs` (code, name in its own language, English name, `include_str!`).
3. A script the fonts lack (CJK, Cyrillic, Arabic …): `tools/make_lang_font.py` cuts a font down to
   the characters of the language files; give it the source font of that script (see its header),
   check with `--check`, and add the font credit to `assets/fonts/CREDITS.md`. Latin languages
   (German, French …) need nothing — Archivo has the accented letters.
4. The assistant's voice: see "The assistant's voice" below (`python3 tools/make_voice.py <code>`), and
   add the `voice: include_str!("../assets/audio/voice/<code>/index.txt")` of the row.
5. `cargo test -p cosmic-conflict i18n` checks: the file parses, no key twice, `{}` counts match, every
   key is a text of the game (catches typos), every topic has a translation, the quiz has ≥ 40 words.

The language is picked in the settings window and in the main menu's bottom bar, saved in
`settings.ron` (`language`; the system language the first time). Dev helper: `CC_LANG=ja`.

## Format

```ron
{
    "Start match": "試合開始",                                              // plain
    "Metal": (text: "金属", reading: "kinzoku", topic: "Resources"),        // vocabulary
    "{} ready.": "{}が完成しました。",                                       // values
}
```

## The assistant (ARIA) and its voice

`game/assistant.rs` turns what happens (building / unit / research finished, colony founded, attack,
building lost, population full, victory, defeat) into a `Call`: a subtitle in the HUD and, where the
language has clips, a voice. The sentences are ordinary texts of the language files (English template
with `{}` for the name, e.g. `"Construction of your {} is complete."`); names are the translated
names of buildings, units, techs and planets.

- Write natural, polite sentences (Japanese: です・ます, "司令官、…").
- For the voice a text may carry `spoken:` — how to read it aloud. The speech synthesiser cannot
  read kanji reliably, so **in Japanese every call must be speakable in kana**: every unit / building /
  tech name containing kanji needs `spoken: "…"` (kana) — the test
  `every_call_is_said_in_every_language_and_has_a_clip` fails otherwise.
- `cosmic-conflict --voice-lines <code>` prints every call (`key`, text, spoken). `python3 tools/make_voice.py
  <code>` reads them with espeak-ng, filters them as a ship radio, writes
  `assets/audio/voice/<code>/<key>.ogg` and the `index.txt` (key, seconds) the game checks. A new
  language: add its espeak-ng voice to `VOICES` in the script. Without clips a language still gets
  subtitles (timed by length). Re-run the script after changing any ARIA sentence or a name.
- The settings have "Assistant: Subtitles / Voice".

## The vocabulary game

The lobby's arcade has a fourth game, **Vocabulary** (`ui/arcade/vocab.rs`): four answers per word,
Japanese → English or English → Japanese, 3 lives, a timer that shortens, streak and speed bonus;
missed words come back after three answers and are listed at the end. Its words are the entries
with a `topic` (resources, units, buildings, planets, numbers …) — the game's own vocabulary, with
the reading (`reading`, romaji for Japanese). Any new language file with topics is learnable at once
(a button in the arcade switches the language when there is more than one). Entries with a `topic`
need not appear on any screen, so add everyday words freely.

Translators: keep one translation per word where you can (the test warns when many words share
one), and give readings for scripts that are hard to read.
