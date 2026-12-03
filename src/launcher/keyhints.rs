//! The key hints at the bottom of the screen, for every app: a row of key caps and what each
//! does, built from the screen's Help rows ([`crate::launcher::help`]).
//!
//! Settings > Display > "Key hints" (`harbour_key_hints` in the host's config) chooses:
//! * After a pause (default): the row slides up over the bottom of the screen when nothing was
//!   pressed for a few seconds, once per screen; any key or the pointer puts it away.
//! * Always: Interceptor, Devices and MIDI keep a row for it under their pages; on other screens
//!   it comes back a moment after each key.
//! * Off.
//!
//! The host owns the timing ([`Idle`]); apps only list their keys.

use crate::font::FontSystem;
use crate::gfx::{Canvas, Color, Rect};
use crate::launcher::{i18n, keycap};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    AfterPause,
    Always,
    Off,
}

/// The labels of Settings, in the order of the config's values (0, 1, 2).
pub const MODE_NAMES: [&str; 3] = ["After a pause", "Always", "Off"];

static MODE: AtomicU8 = AtomicU8::new(0);

/// The host sets it from its config (Settings writes the config).
pub fn set_mode_value(v: i64) {
    MODE.store(v.clamp(0, 2) as u8, Ordering::Relaxed);
}

pub fn mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        1 => Mode::Always,
        2 => Mode::Off,
        _ => Mode::AfterPause,
    }
}

/// How long nothing is pressed before the row comes (After a pause), and before it comes back
/// after a key (Always).
pub const PAUSE: Duration = Duration::from_millis(3500);
pub const PAUSE_ALWAYS: Duration = Duration::from_millis(800);
/// The slide, in and out.
pub const SLIDE: Duration = Duration::from_millis(150);

/// One hint: the key as Help spells it ("Return", "Ctrl+S", "Up / Down") and what it does,
/// already in the user's language.
pub type Hint = (String, String);

/// Pixels between a key cap and its text, and between two hints.
pub const CAP_GAP: i32 = 3;
pub const HINT_GAP: i32 = 8;

fn hint_w(fs: &FontSystem, cap: &str, does: &str) -> i32 {
    keycap::width(cap) + CAP_GAP + fs.measure_text(does)
}

/// The cap for a Help key. A pair Help writes "Return / Right" shows its first key only ("↩OK"):
/// the row has no room for two words in capitals. Pairs with a cap of their own ("Up / Down" is
/// ▲▼) keep it.
pub fn cap_label(key: &str) -> String {
    let lab = keycap::label(key);
    match key.split_once(" / ") {
        Some((first, _)) if lab == key.to_uppercase() => keycap::label(first.trim()),
        _ => lab,
    }
}

/// The hints that fit `room` px, in order, and the way out (an Esc hint) kept for the right end.
/// `rows` are Help rows in English; they are translated here.
pub fn fit(fs: &FontSystem, rows: &[(String, String)], room: i32) -> (Vec<Hint>, Option<Hint>) {
    let all: Vec<Hint> = rows
        .iter()
        .filter(|(k, _)| !k.is_empty())
        .map(|(k, d)| (cap_label(k), i18n::tr_s(d)))
        .collect();
    let esc = all.iter().find(|(k, _)| k == "ESC").cloned();
    let mut used = esc.as_ref().map_or(0, |(k, d)| hint_w(fs, k, d) + HINT_GAP);
    let mut keep = Vec::new();
    for (k, d) in all.into_iter().filter(|(k, _)| k != "ESC") {
        let w = hint_w(fs, &k, &d);
        if used + w > room {
            break;
        }
        used += w + HINT_GAP;
        keep.push((k, d));
    }
    (keep, esc)
}

/// Draw the row in `r`: caps from the left, the Esc hint on the right.
pub fn draw(c: &mut Canvas, fs: &FontSystem, r: Rect, left: &[Hint], esc: Option<&Hint>, ink: Color, bg: Color, faint: Color) {
    let ty = crate::launcher::widgets::text_origin(r.y(), r.height() as i32);
    let one = |c: &mut Canvas, x: i32, k: &str, d: &str| {
        let cr = keycap::draw(c, x, r, k, ink, bg);
        fs.draw_text(c, cr.right() + CAP_GAP, ty, d, faint);
    };
    let mut x = r.x();
    for (k, d) in left {
        one(c, x, k, d);
        x += hint_w(fs, k, d) + HINT_GAP;
    }
    if let Some((k, d)) = esc {
        one(c, r.right() - hint_w(fs, k, d), k, d);
    }
}

/// The host's timing: when the row shows, and how far it has slid in (0..=1).
pub struct Idle {
    last_input: Instant,
    /// The screen the row was put away on (After a pause: not again on it).
    done_for: Option<String>,
    /// Sliding in (true) or out (false) since this moment; None = resting.
    slide: Option<(Instant, bool)>,
    shown: bool,
}

impl Default for Idle {
    fn default() -> Self {
        Self::new(Instant::now())
    }
}

impl Idle {
    pub fn new(now: Instant) -> Self {
        Self { last_input: now, done_for: None, slide: None, shown: false }
    }

    /// A key or the pointer: the row goes away (and, After a pause, stays away on this screen).
    pub fn input(&mut self, now: Instant, screen: &str) {
        self.last_input = now;
        if self.shown {
            self.shown = false;
            self.slide = Some((now, false));
            if mode() == Mode::AfterPause {
                self.done_for = Some(screen.to_string());
            }
        }
    }

    /// Called every frame with the screen in front (its name, and whether it has keys to show).
    /// Returns true while the row moves (the host repaints).
    pub fn tick(&mut self, now: Instant, screen: &str, has_hints: bool) -> bool {
        let wait = match mode() {
            Mode::Off => None,
            Mode::AfterPause if self.done_for.as_deref() == Some(screen) => None,
            Mode::AfterPause => Some(PAUSE),
            Mode::Always => Some(PAUSE_ALWAYS),
        };
        if self.done_for.as_deref().is_some_and(|d| d != screen) {
            self.done_for = None;
        }
        let want = has_hints && wait.is_some_and(|w| now.duration_since(self.last_input) >= w);
        if want != self.shown {
            self.shown = want;
            self.slide = Some((now, want));
        }
        match self.slide {
            Some((t, _)) if now.duration_since(t) >= SLIDE => {
                self.slide = None;
                true
            }
            Some(_) => true,
            None => false,
        }
    }

    /// How much of the row is up (0 = hidden, 1 = whole).
    pub fn progress(&self, now: Instant) -> f32 {
        match self.slide {
            Some((t, dir)) => {
                let p = (now.duration_since(t).as_secs_f32() / SLIDE.as_secs_f32()).min(1.0);
                if dir {
                    p
                } else {
                    1.0 - p
                }
            }
            None if self.shown => 1.0,
            None => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_comes_after_a_pause_once_per_screen() {
        set_mode_value(0);
        let t0 = Instant::now();
        let mut i = Idle::new(t0);
        assert!(!i.tick(t0 + Duration::from_secs(1), "Files", true));
        assert_eq!(i.progress(t0 + Duration::from_secs(1)), 0.0);
        let t = t0 + PAUSE;
        assert!(i.tick(t, "Files", true), "it starts to slide in");
        assert!(i.progress(t + SLIDE / 2) > 0.3);
        i.tick(t + SLIDE, "Files", true);
        assert_eq!(i.progress(t + SLIDE * 2), 1.0);
        // A key: away, and not again on this screen.
        let k = t + Duration::from_secs(1);
        i.input(k, "Files");
        assert!(i.progress(k + SLIDE) < 0.01);
        i.tick(k + SLIDE, "Files", true);
        i.tick(k + PAUSE * 3, "Files", true);
        assert_eq!(i.progress(k + PAUSE * 3), 0.0, "once per screen");
        // Another screen: again after a pause.
        let n = k + PAUSE * 4;
        i.input(n, "Music");
        i.tick(n + PAUSE, "Music", true);
        assert!(i.progress(n + PAUSE + SLIDE) > 0.99);
        // A screen with nothing to show: never.
        let mut j = Idle::new(t0);
        j.tick(t0 + PAUSE * 2, "Snake", false);
        assert_eq!(j.progress(t0 + PAUSE * 3), 0.0);
    }

    #[test]
    fn hints_fit_with_the_way_out_on_the_right() {
        let fs = FontSystem::new();
        let rows: Vec<(String, String)> = [("Return", "Open"), ("Backspace", "Go up"), ("Ctrl+N", "New Folder..."), ("Esc", "Quit")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let (left, esc) = fit(&fs, &rows, 312);
        assert_eq!(esc.map(|e| e.0), Some("ESC".to_string()));
        assert!(!left.is_empty() && left[0].0 == keycap::label("Return"));
        let (narrow, _) = fit(&fs, &rows, 60);
        assert_eq!(cap_label("Return / Right"), keycap::label("Return"));
        assert_eq!(cap_label("Up / Down"), keycap::label("Up / Down"), "a pair with a cap of its own");
        assert_eq!(cap_label("Ctrl+N"), keycap::label("Ctrl+N"));
        assert!(narrow.len() < left.len());
    }
}
