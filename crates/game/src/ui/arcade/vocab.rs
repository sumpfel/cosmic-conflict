//! **Vocabulary**: a quiz that teaches a language of the game with the game's own words — the
//! resources, units, buildings, menus. The words are the entries of the language file that have
//! a `topic` (`i18n::vocabulary`), so a new language is playable as soon as its file has some.
//!
//! A question shows a word in the language being learned and four English answers, or an English
//! word and four translations (alternating at random; wrong answers come from the same topic
//! where possible). 10 points per answer, more for a streak and for speed; a wrong answer or a
//! timeout costs one of three lives and the right answer stays on screen for a moment. Missed
//! words come back a few questions later, and the end screen lists them.

use std::collections::VecDeque;

use bevy_egui::egui;
use egui::{Color32, FontId, Rect, Stroke, StrokeKind, pos2, vec2};

use super::{Board, Controls, Events, Rng, W, banner, diamond};
use crate::i18n::Word;
use crate::trf;
use crate::ui::theme::{self, BAD, DIM, FAINT, GOOD, INK_2, INK_3, LINE, LINE_2, PAPER, SIGNAL};

/// Answers per question.
pub const CHOICES: usize = 4;
pub const LIVES: u32 = 3;
/// How long the right answer stays after a right / a wrong one (seconds).
const SHOW_RIGHT: f32 = 0.8;
const SHOW_WRONG: f32 = 2.2;
/// Feedback can be skipped after this long.
const SKIP_AFTER: f32 = 0.35;

/// Where answer `i` is, in board units (two columns, two rows under the question).
pub fn option_rect(i: usize) -> Rect {
    let w = (W - 3.0 - 0.6) / 2.0;
    let x = 1.5 + (i % 2) as f32 * (w + 0.6);
    let y = 8.2 + (i / 2) as f32 * 3.9;
    Rect::from_min_size(pos2(x, y), vec2(w, 3.5))
}

#[derive(Clone, Debug)]
struct Question {
    word: usize,
    /// The word is shown in the foreign language and the answers are English (else the reverse).
    to_english: bool,
    options: [usize; CHOICES],
    correct: usize,
}

/// What is shown after an answer: the slot picked (`None`: out of time) and the time left.
#[derive(Clone, Copy, Debug)]
struct Feedback {
    picked: Option<usize>,
    left: f32,
    total: f32,
}

#[derive(Clone, Debug)]
pub struct Quiz {
    pub lang: String,
    words: Vec<Word>,
    rng: Rng,
    pub score: u32,
    pub lives: u32,
    pub streak: u32,
    /// Right answers so far.
    pub answered: u32,
    pub over: bool,
    q: Question,
    time_left: f32,
    feedback: Option<Feedback>,
    recent: VecDeque<usize>,
    /// Missed words and after how many right answers they are asked again.
    retry: Vec<(u32, usize)>,
    /// Missed words, in order, without repeats (the end screen).
    pub missed: Vec<usize>,
    hover: Option<usize>,
}

impl Quiz {
    /// A run over the words of language `lang` (`i18n::vocabulary`).
    pub fn new(seed: u64, lang: &str) -> Self {
        Quiz::with_words(seed, lang, crate::i18n::vocabulary(lang))
    }

    pub fn with_words(seed: u64, lang: &str, words: Vec<Word>) -> Self {
        let mut quiz = Quiz {
            lang: lang.to_string(),
            over: words.len() < CHOICES,
            words,
            rng: Rng::new(seed),
            score: 0,
            lives: LIVES,
            streak: 0,
            answered: 0,
            q: Question { word: 0, to_english: true, options: [0; CHOICES], correct: 0 },
            time_left: 0.0,
            feedback: None,
            recent: VecDeque::new(),
            retry: Vec::new(),
            missed: Vec::new(),
            hover: None,
        };
        if !quiz.over {
            quiz.next_question();
        }
        quiz
    }

    /// Seconds for a question: 10, down to 5 as the run goes on.
    fn time_limit(&self) -> f32 {
        (10.0 - 0.15 * self.answered as f32).max(5.0)
    }

    /// What answer `i` of the current question says.
    fn shown(&self, word: usize, to_english: bool) -> &str {
        if to_english { &self.words[word].english } else { &self.words[word].text }
    }

    fn next_question(&mut self) {
        let n = self.words.len();
        let due = self.retry.iter().position(|(after, _)| *after <= self.answered);
        let word = match due {
            Some(i) => self.retry.remove(i).1,
            None => {
                // Not one of the last few words (at most half the vocabulary).
                let keep = (n / 2).min(8);
                let mut w = self.rng.below(n as u32) as usize;
                for _ in 0..32 {
                    if !self.recent.iter().rev().take(keep).any(|r| *r == w) {
                        break;
                    }
                    w = self.rng.below(n as u32) as usize;
                }
                w
            }
        };
        self.recent.push_back(word);
        if self.recent.len() > 16 {
            self.recent.pop_front();
        }
        let to_english = self.rng.below(2) == 0;
        // Wrong answers: other words of the topic first, then any; never the same text twice.
        let right = self.shown(word, to_english).to_string();
        let mut options = vec![word];
        let mut shown = vec![right];
        for same_topic in [true, false] {
            let mut pool: Vec<usize> = (0..n).filter(|i| *i != word && (!same_topic || self.words[*i].topic == self.words[word].topic)).collect();
            while options.len() < CHOICES && !pool.is_empty() {
                let i = pool.swap_remove(self.rng.below(pool.len() as u32) as usize);
                let text = self.shown(i, to_english);
                if !shown.iter().any(|s| s == text) {
                    shown.push(text.to_string());
                    options.push(i);
                }
            }
        }
        // Too few different texts: the run ends before it starts.
        if options.len() < CHOICES {
            self.over = true;
            return;
        }
        let correct = self.rng.below(CHOICES as u32) as usize;
        options.swap(0, correct);
        let mut arr = [0; CHOICES];
        arr.copy_from_slice(&options);
        self.q = Question { word, to_english, options: arr, correct };
        self.time_left = self.time_limit();
    }

    fn answer(&mut self, slot: Option<usize>, ev: &mut Events) {
        let right = slot == Some(self.q.correct);
        if right {
            self.streak += 1;
            self.answered += 1;
            self.score += 10 + (self.streak - 1).min(5) * 2 + self.time_left.max(0.0).ceil() as u32;
            ev.scored = true;
        } else {
            self.lives -= 1;
            self.streak = 0;
            ev.hit = true;
            let w = self.q.word;
            if !self.missed.contains(&w) {
                self.missed.push(w);
            }
            self.retry.push((self.answered + 3, w));
        }
        let total = if right { SHOW_RIGHT } else { SHOW_WRONG };
        self.feedback = Some(Feedback { picked: slot, left: total, total });
    }

    pub fn update(&mut self, dt: f32, c: &Controls) -> Events {
        let mut ev = Events::default();
        if self.over {
            return ev;
        }
        self.hover = c.pointer.and_then(|p| (0..CHOICES).find(|i| option_rect(*i).contains(pos2(p.x, p.y))));
        let pick = c.choice.or_else(|| c.click.and_then(|p| (0..CHOICES).find(|i| option_rect(*i).contains(pos2(p.x, p.y)))));
        if let Some(f) = &mut self.feedback {
            f.left -= dt;
            let skip = (pick.is_some() || c.action) && f.total - f.left > SKIP_AFTER;
            if f.left <= 0.0 || skip {
                self.feedback = None;
                if self.lives == 0 {
                    self.over = true;
                    ev.over = true;
                } else {
                    self.next_question();
                }
            }
            return ev;
        }
        self.time_left -= dt;
        match pick {
            Some(slot) => self.answer(Some(slot), &mut ev),
            None if self.time_left <= 0.0 => self.answer(None, &mut ev),
            None => {}
        }
        ev
    }

    /// The missed words as "金属 (kinzoku) = Metal" lines for the end screen.
    pub fn missed_lines(&self, most: usize) -> Vec<String> {
        self.missed.iter().take(most).map(|w| word_line(&self.words[*w])).collect()
    }
}

fn word_line(w: &Word) -> String {
    match &w.reading {
        Some(r) => format!("{} ({}) = {}", w.text, r, w.english),
        None => format!("{} = {}", w.text, w.english),
    }
}

// --- Drawing -------------------------------------------------------------------------------------

/// A galley of data text (never translated: the words of the quiz are the content).
fn text(b: &Board, s: &str, size: f32, bold: bool) -> std::sync::Arc<egui::Galley> {
    let font = if bold { FontId::new(b.len(size), theme::bold()) } else { FontId::proportional(b.len(size)) };
    theme::raw_galley(b.p, s, font, 0.0)
}

fn centered(b: &Board, g: std::sync::Arc<egui::Galley>, at: egui::Pos2, color: Color32) {
    b.p.galley(b.at(at) - g.size() / 2.0, g, color);
}

pub fn draw(b: &Board, q: &Quiz, color: Color32) {
    let p = b.p;
    // Time bar along the top.
    let frac = (q.time_left / q.time_limit()).clamp(0.0, 1.0);
    let track = b.rect(Rect::from_min_size(pos2(1.5, 0.9), vec2(W - 3.0, 0.22)));
    p.rect_filled(track, 0.0, LINE);
    let mut fill = track;
    fill.set_width(track.width() * if q.feedback.is_some() { 0.0 } else { frac });
    p.rect_filled(fill, 0.0, if frac < 0.3 { BAD } else { color });
    // Lives and streak.
    for i in 0..LIVES {
        diamond(p, b.at(pos2(1.9 + i as f32 * 0.9, 1.9)), b.len(0.32), if i < q.lives { color } else { LINE_2 });
    }
    if q.streak >= 2 {
        let g = theme::caps_galley(p, &trf!("{} in a row", q.streak), b.len(0.62).max(10.0));
        p.galley(b.at(pos2(W - 1.5, 1.9)) - vec2(g.size().x, g.size().y / 2.0), g, SIGNAL);
    }

    let ask = &q.q;
    let w = &q.words[ask.word];
    // The question: a caption, the word, and how it is read.
    let cap_size = b.len(0.62).max(10.0);
    let caption = theme::caps_galley(p, if ask.to_english { "What does this mean?" } else { "How do you say this?" }, cap_size);
    p.galley(b.at(pos2(W / 2.0, 3.0)) - caption.size() / 2.0, caption, DIM);
    if ask.to_english {
        centered(b, text(b, &w.text, 2.7, true), pos2(W / 2.0, 4.9), PAPER);
        if let Some(r) = &w.reading {
            centered(b, text(b, r, 1.05, false), pos2(W / 2.0, 6.6), DIM);
        }
    } else {
        centered(b, text(b, &w.english, 2.7, true), pos2(W / 2.0, 5.2), PAPER);
    }

    // The answers.
    for (slot, &word) in ask.options.iter().enumerate() {
        let area = option_rect(slot);
        let r = b.rect(area);
        let picked = q.feedback.is_some_and(|f| f.picked == Some(slot));
        let (fill, line) = match q.feedback {
            Some(_) if slot == ask.correct => (GOOD.gamma_multiply(0.22), GOOD),
            Some(_) if picked => (BAD.gamma_multiply(0.22), BAD),
            Some(_) => (INK_2, LINE),
            None if q.hover == Some(slot) => (INK_3, PAPER),
            None => (INK_2, LINE_2),
        };
        p.rect_filled(r, 0.0, fill);
        p.rect_stroke(r, 0.0, Stroke::new(1.0, line), StrokeKind::Inside);
        // The key that picks it.
        let key = theme::raw_galley(p, &(slot + 1).to_string(), FontId::monospace(cap_size), 0.0);
        p.galley(r.left_top() + vec2(b.len(0.45), b.len(0.35)), key, FAINT);
        let ink = if q.feedback.is_some() && slot != ask.correct && !picked { DIM } else { PAPER };
        let at = area.center();
        let option = &q.words[word];
        if ask.to_english {
            centered(b, text(b, &option.english, 1.5, true), at, ink);
        } else if let Some(reading) = &option.reading {
            centered(b, text(b, &option.text, 1.55, true), at - vec2(0.0, 0.55), ink);
            centered(b, text(b, reading, 0.9, false), at + vec2(0.0, 0.95), DIM);
        } else {
            centered(b, text(b, &option.text, 1.55, true), at, ink);
        }
    }
    // After a wrong answer the whole pair, so it can be read.
    if q.feedback.is_some_and(|f| f.picked != Some(ask.correct)) {
        centered(b, text(b, &word_line(w), 0.95, false), pos2(W / 2.0, 7.55), SIGNAL);
    }
}

/// The banner of a finished run: the score and the words to practise.
pub fn over_banner(p: &egui::Painter, rect: Rect, q: &Quiz, new_best: bool) {
    let mut lines = vec![(trf!("{} points", q.score), PAPER)];
    if new_best {
        lines.push((crate::i18n::tr("New best").to_string(), SIGNAL));
    }
    lines.push((trf!("{} right answers", q.answered), DIM));
    if !q.missed.is_empty() {
        lines.push((crate::i18n::tr("To practise:").to_string(), FAINT));
        lines.extend(q.missed_lines(3).into_iter().map(|l| (l, PAPER)));
    }
    lines.push((crate::i18n::tr("Click or press Space to play again").to_string(), DIM));
    banner(p, rect, "Game over", &lines);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Vec<Word> {
        let w = |en: &str, text: &str, topic: &str| Word { english: en.into(), text: text.into(), reading: Some(format!("r-{text}")), topic: topic.into() };
        vec![w("Metal", "金属", "Resources"), w("Crystal", "結晶", "Resources"), w("Gas", "ガス", "Resources"), w("Drone", "ドローン", "Units"), w("Tank", "戦車", "Units"), w("Fighter", "戦闘機", "Units")]
    }

    fn pick(slot: usize) -> Controls {
        Controls { choice: Some(slot), ..Default::default() }
    }

    #[test]
    fn a_question_has_the_right_answer_once_among_distinct_options() {
        for seed in 0..40 {
            let q = Quiz::with_words(seed, "ja", words());
            let ask = &q.q;
            assert_eq!(ask.options[ask.correct], ask.word);
            let mut shown: Vec<&str> = ask.options.iter().map(|o| q.shown(*o, ask.to_english)).collect();
            shown.sort();
            shown.dedup();
            assert_eq!(shown.len(), CHOICES, "four different answers (seed {seed})");
        }
    }

    #[test]
    fn right_answers_score_with_streak_and_speed_and_move_on() {
        let mut q = Quiz::with_words(3, "ja", words());
        let first = q.q.word;
        let slot = q.q.correct;
        let ev = q.update(0.5, &pick(slot));
        assert!(ev.scored && !ev.hit);
        assert_eq!(q.score, 10 + 0 + 10, "base + streak 0 + 9.5 s left rounded up");
        assert_eq!(q.streak, 1);
        // The answer stays up for a moment, then the next question comes.
        q.update(SHOW_RIGHT + 0.1, &Controls::default());
        assert!(q.feedback.is_none());
        assert_ne!(q.q.word, first, "not the same word twice in a row");
        let slot = q.q.correct;
        q.update(0.1, &pick(slot));
        assert_eq!(q.streak, 2);
        assert!(q.score > 40, "the streak adds to the points");
    }

    #[test]
    fn a_wrong_answer_costs_a_life_and_the_word_comes_back() {
        let mut q = Quiz::with_words(5, "ja", words());
        let word = q.q.word;
        let wrong = (q.q.correct + 1) % CHOICES;
        let ev = q.update(0.1, &pick(wrong));
        assert!(ev.hit && q.lives == LIVES - 1 && q.streak == 0);
        assert_eq!(q.missed, vec![word]);
        assert_eq!(q.retry.len(), 1);
        // Right answers bring it back after three of them.
        let mut asked_again = false;
        for _ in 0..8 {
            q.update(SHOW_WRONG + 0.1, &Controls::default());
            if q.q.word == word && q.answered >= 3 {
                asked_again = true;
                break;
            }
            let slot = q.q.correct;
            q.update(0.1, &pick(slot));
        }
        assert!(asked_again, "a missed word is asked again after three right answers");
    }

    #[test]
    fn running_out_of_time_or_lives_ends_the_run() {
        let mut q = Quiz::with_words(9, "ja", words());
        let ev = q.update(11.0, &Controls::default());
        assert!(ev.hit, "no answer in time is a miss");
        let mut over = false;
        for _ in 0..20 {
            let ev = q.update(SHOW_WRONG + 0.1, &Controls::default());
            over |= ev.over;
            if q.over {
                break;
            }
            q.update(11.0, &Controls::default());
        }
        assert!(over && q.over && q.lives == 0);
        assert_eq!(q.update(1.0, &pick(0)), Events::default(), "nothing happens after the end");
    }

    #[test]
    fn clicks_pick_the_answer_under_the_pointer() {
        let mut q = Quiz::with_words(2, "ja", words());
        let slot = q.q.correct;
        let at = option_rect(slot).center();
        let ev = q.update(0.1, &Controls { click: Some(vec2(at.x, at.y)), ..Default::default() });
        assert!(ev.scored);
        for i in 0..CHOICES {
            for j in 0..i {
                assert!(!option_rect(i).intersects(option_rect(j)), "answers do not overlap");
            }
            assert!(option_rect(i).max.x <= W && option_rect(i).max.y <= super::super::H);
        }
    }

    #[test]
    fn too_few_words_make_no_game() {
        let q = Quiz::with_words(1, "ja", words().into_iter().take(3).collect());
        assert!(q.over);
    }

    #[test]
    fn the_word_lines_name_both_sides() {
        let w = &words()[0];
        assert_eq!(word_line(w), "金属 (r-金属) = Metal");
    }
}
