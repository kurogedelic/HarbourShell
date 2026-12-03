//! Rows: 0 the input and the reference, 1-3 the note, 4-5 the needle, the rest the strobe.
//!
//! Tuner: the note the microphone hears, big, how many cents off it is on a needle, and a strobe
//! band that drifts left when flat, right when sharp and stands still in tune. It listens through
//! the same input as the Input page (YIN pitch, 60 Hz to 2 kHz).

use super::*;

/// The reference A4 the page may be set to (a baroque 415 to a bright 466).
const REF_MIN: f32 = 415.0;
const REF_MAX: f32 = 466.0;
/// Within this many cents the needle reads "in tune".
pub(super) const IN_TUNE: f32 = 3.0;
/// The last note stays this long after the sound stops (faint), so it can be read.
const HOLD: Duration = Duration::from_millis(1500);

pub(super) struct TunerView {
    pub ref_hz: f32,
    /// The note last heard (MIDI number) and the frequency.
    pub note: Option<i32>,
    pub freq: f32,
    /// The needle, smoothed.
    pub cents: f32,
    /// Where the strobe's stripes are (px).
    pub phase: f32,
    pub heard: Option<Instant>,
}

/// MIDI note and cents of `f` against `ref_hz` for A4.
pub(super) fn tune(f: f32, ref_hz: f32) -> (i32, f32) {
    let m = 69.0 + 12.0 * (f / ref_hz).log2();
    let n = m.round();
    (n as i32, (m - n) * 100.0)
}

pub(super) fn note_name(n: i32) -> (&'static str, i32) {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    (NAMES[n.rem_euclid(12) as usize], n.div_euclid(12) - 1)
}

impl TunerView {
    pub fn new() -> Self {
        TunerView { ref_hz: 440.0, note: None, freq: 0.0, cents: 0.0, phase: 0.0, heard: None }
    }

    /// A pitch reading (or none) `dt` seconds after the one before.
    pub fn update(&mut self, pitch: Option<f32>, now: Instant, dt: f32) {
        if let Some(f) = pitch {
            let (n, c) = tune(f, self.ref_hz);
            // A new note jumps; the same note glides, so the needle does not shake.
            if self.note != Some(n) || self.heard.map_or(true, |t| now.duration_since(t) > HOLD) {
                self.cents = c;
            } else {
                self.cents += (c - self.cents) * (dt * 12.0).min(1.0);
            }
            self.note = Some(n);
            self.freq = f;
            self.heard = Some(now);
        }
        if self.live(now) {
            // Stripes move with the error: 1 cent = 2 px a second, still when in tune.
            let v = if self.cents.abs() <= IN_TUNE { 0.0 } else { self.cents * 2.0 };
            self.phase = (self.phase + v * dt).rem_euclid(1000.0);
        }
    }

    /// Hearing a note now (not only holding the last one).
    pub fn live(&self, now: Instant) -> bool {
        self.heard.map_or(false, |t| now.duration_since(t) < Duration::from_millis(250))
    }

    pub fn held(&self, now: Instant) -> bool {
        self.heard.map_or(false, |t| now.duration_since(t) < HOLD)
    }

    pub fn step_ref(&mut self, d: f32) {
        self.ref_hz = (self.ref_hz + d).clamp(REF_MIN, REF_MAX);
    }
}

impl Interceptor {
    pub(super) fn tuner_key(&mut self, key: Keycode) -> bool {
        match arrow_alias(key) {
            Keycode::J | Keycode::Minus => self.tuner.step_ref(-1.0),
            Keycode::K | Keycode::Equals | Keycode::Plus => self.tuner.step_ref(1.0),
            Keycode::A | Keycode::Home => self.tuner.ref_hz = 440.0,
            Keycode::N => self.input_next_device(),
            _ => return false,
        }
        true
    }

    pub(super) fn draw_tuner(&mut self, c: &mut Canvas, ctx: &Ctx, p: &Pal) {
        let now = Instant::now();
        let t = &self.tuner;
        let iv = &self.input;
        header_band(c, ctx, p, 0, &iv.device_name(), &format!("A4 = {:.0} Hz", t.ref_hz));
        if let Some(e) = &iv.err {
            empty_note(c, ctx, p, 1, e, "Check the microphone, then N for the next input.");
            return;
        }
        let w = list_w();
        let x0 = LIST_X;
        let live = t.live(now);
        let shown = t.note.filter(|_| t.held(now));
        let in_tune = live && t.cents.abs() <= IN_TUNE;
        let col = if live { p.ink } else { p.faint };

        // Rows 1-3: the note, big, in the middle; Hz on the left, cents on the right.
        let top = BODY_Y + ROW;
        let area = Rect::new(x0, top, w as u32, (3 * ROW) as u32);
        if in_tune {
            ui::fill_rect(c, area, p.ink);
        }
        let fg = if in_tune { p.paper } else { col };
        match shown {
            Some(n) => {
                let (name, oct) = note_name(n);
                let big = |s: &str| ctx.fs.display.as_ref().map_or(ctx.fs.measure_text(s), |f| f.measure_scaled(s, 3));
                let nw = big(name);
                let nx = x0 + (w - nw) / 2 - 6;
                match &ctx.fs.display {
                    Some(f) => f.draw_scaled(c, nx, top + 6, name, fg, 3),
                    None => ctx.fs.draw_text(c, nx, top + 16, name, fg),
                }
                ctx.fs.draw_text(c, nx + nw + 4, top + 2 * ROW + 1, &oct.to_string(), fg);
                ctx.fs.draw_text(c, x0 + 6, top + ROW + 1, &fmt_hz(t.freq), fg);
                let ct = if in_tune { i18n::tr_s("In tune") } else { format!("{:+.0} c", t.cents) };
                let cw = ctx.fs.measure_text(&ct);
                ctx.fs.draw_text(c, x0 + w - 6 - cw, top + ROW + 1, &ct, fg);
            }
            None => {
                if iv.listening {
                    let s = i18n::tr_s("Play or sing a note");
                    let sw = ctx.fs.measure_text(&s);
                    ctx.fs.draw_text(c, x0 + (w - sw) / 2, top + ROW + 1, &s, p.faint);
                } else {
                    // Waiting for the microphone: the big round indicator in the middle of the note area.
                    widgets::draw_spinner(c, x0 + w / 2, top + ROW + ROW / 2, 20, widgets::busy_phase(), p.ink, p.faint);
                    self.drew_busy = true;
                }
            }
        }

        // Rows 4-5: the needle on a -50..+50 cent scale.
        let sy = BODY_Y + 4 * ROW;
        let scale = Rect::new(x0 + 8, sy + 4, (w - 16) as u32, (2 * ROW - 8) as u32);
        let cx = scale.x() + scale.width() as i32 / 2;
        let px = |cents: f32| cx + (cents.clamp(-50.0, 50.0) / 50.0 * (scale.width() as f32 / 2.0 - 1.0)) as i32;
        ui::line(c, scale.x(), scale.bottom() - 1, scale.right() - 1, scale.bottom() - 1, p.ink);
        for k in (-50..=50).step_by(10) {
            let x = px(k as f32);
            let h = if k == 0 { 12 } else if k % 50 == 0 { 8 } else { 4 };
            ui::line(c, x, scale.bottom() - 1 - h, x, scale.bottom() - 1, p.ink);
        }
        // The in-tune window, shaded.
        let (a, b) = (px(-IN_TUNE), px(IN_TUNE));
        dither::fill(c, Rect::new(a, scale.y(), (b - a + 1).max(1) as u32, (scale.height() - 1) as u32), p.ink, Pattern::Half);
        ctx.fs.draw_text(c, scale.x(), scale.y() - 3, "-50", p.faint);
        let r50 = ctx.fs.measure_text("+50");
        ctx.fs.draw_text(c, scale.right() - r50, scale.y() - 3, "+50", p.faint);
        if shown.is_some() {
            let x = px(t.cents);
            ui::fill_rect(c, Rect::new(x - 1, scale.y(), 3, scale.height() - 1), col);
            // A little head on the needle.
            ui::fill_rect(c, Rect::new(x - 3, scale.y(), 7, 3), col);
        }

        // The rows left (one on 320 x 170, more in a bigger window): the strobe. Stripes 8 px
        // apart; they stand still in tune. Inset, so the page's row grid stays whole at its edge.
        let rows = body_rows() - 6;
        if rows < 1 {
            return;
        }
        let st = Rect::new(x0 + 8, BODY_Y + 6 * ROW + 1, (w - 16) as u32, (rows * ROW - 2) as u32);
        ui::draw_rect(c, st, p.ink);
        if live {
            let inner = Rect::new(st.x() + 1, st.y() + 1, st.width() - 2, st.height() - 2);
            let off = t.phase.rem_euclid(16.0) as i32;
            let mut x = inner.x() - 16 + off;
            while x < inner.right() {
                let l = x.max(inner.x());
                let r = (x + 8).min(inner.right());
                if r > l {
                    ui::fill_rect(c, Rect::new(l, inner.y(), (r - l) as u32, inner.height()), p.ink);
                }
                x += 16;
            }
        } else {
            let s = i18n::tr_s("Strobe: still when in tune");
            let sw = ctx.fs.measure_text(&s);
            ctx.fs.draw_text(c, st.x() + (st.width() as i32 - sw) / 2, st.y() + (st.height() as i32 - 14) / 2, &s, p.faint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_and_cents_against_the_reference() {
        assert_eq!(tune(440.0, 440.0), (69, 0.0));
        let (n, c) = tune(445.0, 440.0);
        assert_eq!(n, 69);
        assert!((c - 19.56).abs() < 0.1, "{c}");
        // With A4 = 442, 440 Hz is flat.
        assert!(tune(440.0, 442.0).1 < -7.0);
        assert_eq!(note_name(69), ("A", 4));
        assert_eq!(note_name(40), ("E", 2), "a guitar's low string");
        assert_eq!(note_name(60), ("C", 4));
    }

    #[test]
    fn the_needle_glides_the_strobe_stops_in_tune_and_the_note_is_held() {
        let mut t = TunerView::new();
        let t0 = Instant::now();
        t.update(Some(445.0), t0, 0.02);
        assert_eq!(t.note, Some(69));
        assert!((t.cents - 19.56).abs() < 0.1, "a new note jumps");
        let ph = t.phase;
        t.update(Some(440.0), t0 + Duration::from_millis(20), 0.02);
        assert!(t.cents > 5.0 && t.cents < 19.0, "the same note glides: {}", t.cents);
        assert!(t.phase > ph, "sharp: the stripes move right");
        for i in 0..100 {
            t.update(Some(440.0), t0 + Duration::from_millis(40 + i * 20), 0.02);
        }
        let ph = t.phase;
        t.update(Some(440.0), t0 + Duration::from_millis(2100), 0.02);
        assert!(t.cents.abs() <= IN_TUNE);
        assert_eq!(t.phase, ph, "in tune: still");
        // Silence: the note is held a while, then gone.
        let quiet = t0 + Duration::from_millis(2600);
        t.update(None, quiet, 0.02);
        assert!(!t.live(quiet) && t.held(quiet));
        assert!(!t.held(t0 + Duration::from_millis(4000)));
        t.step_ref(100.0);
        assert_eq!(t.ref_hz, 466.0);
    }
}
