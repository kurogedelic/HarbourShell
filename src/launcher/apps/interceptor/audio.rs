//! Devices' Audio tool: three tabs.
//!
//! * **Tone** plays a test sound through the shell's own audio device ([`crate::sound`]): sine,
//!   saw, pulse, white noise or pink noise, at any pitch and level, or a sweep from 20 Hz to
//!   20 kHz. Its shape and its spectrum are drawn as it plays (the spectrum is of the very samples
//!   the speaker gets, so a saw shows its harmonics and pink noise its slope).
//! * **Input** listens to a microphone (`arecord`, raw 16-bit mono): a level meter with a peak
//!   that falls back slowly, the waveform, the spectrum and the pitch it hears (whistle a note).
//! * **Cards** lists the sound cards (`aplay -l`, `arecord -l`); Return on an input makes it the
//!   one Input listens to.
//!
//! The signal code (oscillators, FFT, pitch) is pure and tested here; the mock backend feeds Input
//! a made-up voice so the screens can be drawn without a microphone.

use super::*;
use crate::launcher::apps::recorder;
use crate::launcher::keycap;
use std::sync::atomic::{AtomicU32, AtomicU8};

pub(super) const RATE: u32 = 44_100;
/// Samples of input kept for the waveform, the spectrum and the pitch.
const IN_KEEP: usize = 4096;
const FFT_N: usize = 1024;

// =================================================================== signals

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wave {
    Sine,
    Saw,
    Pulse,
    Noise,
    Pink,
}

pub(super) const WAVES: [Wave; 5] = [Wave::Sine, Wave::Saw, Wave::Pulse, Wave::Noise, Wave::Pink];

impl Wave {
    pub fn name(self) -> &'static str {
        match self {
            Wave::Sine => "Sine",
            Wave::Saw => "Saw",
            Wave::Pulse => "Pulse",
            Wave::Noise => "Noise",
            Wave::Pink => "Pink noise",
        }
    }
    fn index(self) -> usize {
        WAVES.iter().position(|w| *w == self).unwrap_or(0)
    }
    pub fn pitched(self) -> bool {
        !matches!(self, Wave::Noise | Wave::Pink)
    }
}

/// PolyBLEP: the correction that takes the alias out of a hard edge at phase 0 (`t` = phase,
/// `dt` = phase step).
fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// One oscillator: the same code makes the sound and the pictures of it.
#[derive(Clone, Debug)]
pub(super) struct Osc {
    pub wave: Wave,
    pub freq: f32,
    /// Pulse width, 0..1 (0.5 = square).
    pub width: f32,
    phase: f32,
    seed: u32,
    pink: [f32; 7],
}

impl Osc {
    pub fn new(wave: Wave, freq: f32, width: f32) -> Self {
        Osc { wave, freq, width, phase: 0.0, seed: 0x1234_5678, pink: [0.0; 7] }
    }

    fn white(&mut self) -> f32 {
        // xorshift32: the same noise for the same start, which keeps test runs and shots still.
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// The next sample at `rate`, -1..1.
    pub fn next(&mut self, rate: f32) -> f32 {
        let dt = (self.freq / rate).clamp(0.0, 0.5);
        let t = self.phase;
        let v = match self.wave {
            Wave::Sine => (t * std::f32::consts::TAU).sin(),
            Wave::Saw => (2.0 * t - 1.0) - blep(t, dt),
            Wave::Pulse => {
                let w = self.width.clamp(0.05, 0.95);
                let mut v = if t < w { 1.0 } else { -1.0 };
                v += blep(t, dt);
                v -= blep((t - w).rem_euclid(1.0), dt);
                // Keep a narrow pulse centred on 0 so it is as loud as a square.
                v - (2.0 * w - 1.0)
            }
            Wave::Noise => self.white(),
            Wave::Pink => {
                // Paul Kellet's filter: white noise through seven poles, -3 dB an octave.
                let w = self.white();
                let b = &mut self.pink;
                b[0] = 0.99886 * b[0] + w * 0.0555179;
                b[1] = 0.99332 * b[1] + w * 0.0750759;
                b[2] = 0.96900 * b[2] + w * 0.1538520;
                b[3] = 0.86650 * b[3] + w * 0.3104856;
                b[4] = 0.55000 * b[4] + w * 0.5329522;
                b[5] = -0.7616 * b[5] - w * 0.0168980;
                let out = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362;
                b[6] = w * 0.115926;
                out * 0.2
            }
        };
        self.phase = (t + dt).fract();
        v
    }

    /// The ideal shape at `phase` (0..1) for a drawing (no aliasing to hide at 2 cycles a screen).
    pub fn shape(&self, phase: f32) -> f32 {
        let t = phase.rem_euclid(1.0);
        match self.wave {
            Wave::Sine => (t * std::f32::consts::TAU).sin(),
            Wave::Saw => 2.0 * t - 1.0,
            Wave::Pulse => {
                if t < self.width.clamp(0.05, 0.95) {
                    1.0
                } else {
                    -1.0
                }
            }
            Wave::Noise | Wave::Pink => 0.0,
        }
    }

    /// `n` samples at `rate` (for the spectrum and the noise drawing).
    pub fn render(&mut self, n: usize, rate: f32) -> Vec<f32> {
        (0..n).map(|_| self.next(rate)).collect()
    }
}

/// Magnitudes (0..~1) of the first `n / 2` bins of `x` (length a power of two), Hann-windowed.
pub(super) fn spectrum(x: &[f32]) -> Vec<f32> {
    let n = x.len();
    if n < 2 || !n.is_power_of_two() {
        return Vec::new();
    }
    let mut re: Vec<f32> = x.iter().enumerate().map(|(i, v)| v * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())).collect();
    let mut im = vec![0f32; n];
    // Bit-reversed order, then the butterflies.
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -std::f32::consts::TAU / len as f32;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (ang * k as f32).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * c - im[b] * s;
                let ti = re[b] * s + im[b] * c;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
    // The window halves the amplitude: a full-scale sine reads ~1.
    (0..n / 2).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt() * 4.0 / n as f32).collect()
}

/// `bands` levels in dB (-90..0) on a log axis from `lo` to `hi` Hz: each band is the loudest bin
/// it covers (a band narrower than a bin takes the bin under it).
pub(super) fn log_bands(mag: &[f32], rate: f32, bands: usize, lo: f32, hi: f32) -> Vec<f32> {
    let n = mag.len();
    if n == 0 || bands == 0 {
        return Vec::new();
    }
    let bin_hz = rate / (2.0 * n as f32);
    (0..bands)
        .map(|b| {
            let f0 = lo * (hi / lo).powf(b as f32 / bands as f32);
            let f1 = lo * (hi / lo).powf((b + 1) as f32 / bands as f32);
            let k0 = ((f0 / bin_hz) as usize).min(n - 1);
            let k1 = ((f1 / bin_hz).ceil() as usize).clamp(k0 + 1, n);
            let m = mag[k0..k1].iter().copied().fold(0f32, f32::max);
            (20.0 * m.max(1e-6).log10()).clamp(-90.0, 0.0)
        })
        .collect()
}

pub(super) fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

pub(super) fn db(v: f32) -> f32 {
    (20.0 * v.max(1e-6).log10()).max(-90.0)
}

/// The pitch of `x` in Hz (60..2000), or None for noise and silence: YIN's normalised difference.
pub(super) fn pitch(x: &[f32], rate: f32) -> Option<f32> {
    // About -56 dB: the built-in mic is quiet (a voice at arm's length is around -45 dB); YIN's
    // own threshold keeps noise out above this.
    if rms(x) < 0.0015 {
        return None;
    }
    let (tmin, tmax) = ((rate / 2000.0) as usize, (rate / 60.0) as usize);
    let w = x.len().checked_sub(tmax)?;
    if w < 256 {
        return None;
    }
    let mut d = vec![0f32; tmax + 1];
    for (tau, dv) in d.iter_mut().enumerate().skip(1) {
        *dv = (0..w).map(|i| {
            let e = x[i] - x[i + tau];
            e * e
        }).sum();
    }
    let mut cm = vec![1f32; tmax + 1];
    let mut sum = 0.0;
    for tau in 1..=tmax {
        sum += d[tau];
        cm[tau] = if sum > 0.0 { d[tau] * tau as f32 / sum } else { 1.0 };
    }
    let mut tau = tmin.max(2);
    while tau < tmax {
        if cm[tau] < 0.15 {
            while tau + 1 < tmax && cm[tau + 1] < cm[tau] {
                tau += 1;
            }
            // A parabola through the dip and its neighbours.
            let (a, b, c) = (cm[tau - 1], cm[tau], cm[tau + 1]);
            let den = a - 2.0 * b + c;
            let shift = if den.abs() > 1e-9 { 0.5 * (a - c) / den } else { 0.0 };
            return Some(rate / (tau as f32 + shift.clamp(-1.0, 1.0)));
        }
        tau += 1;
    }
    None
}

const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// "A4" and the cents off it.
pub(super) fn note_of(freq: f32) -> (String, i32) {
    let m = 69.0 + 12.0 * (freq / 440.0).log2();
    let r = m.round();
    let cents = ((m - r) * 100.0).round() as i32;
    let n = r as i32;
    (format!("{}{}", NOTE_NAMES[n.rem_euclid(12) as usize], n.div_euclid(12) - 1), cents)
}

/// The frequency of MIDI note `n`.
pub(super) fn note_freq(n: f32) -> f32 {
    440.0 * 2f32.powf((n - 69.0) / 12.0)
}

pub(super) fn fmt_hz(f: f32) -> String {
    if f >= 10_000.0 {
        format!("{:.1} kHz", f / 1000.0)
    } else if f >= 1000.0 {
        format!("{:.2} kHz", f / 1000.0)
    } else if f >= 100.0 {
        format!("{f:.1} Hz")
    } else {
        format!("{f:.2} Hz")
    }
}

// ================================================================ the tone

/// What the page sets and the audio thread reads, without a lock.
pub(super) struct ToneCtl {
    wave: AtomicU8,
    freq: AtomicU32,
    level: AtomicU32,
    width: AtomicU32,
}

impl ToneCtl {
    fn new() -> Self {
        ToneCtl { wave: AtomicU8::new(0), freq: AtomicU32::new(440f32.to_bits()), level: AtomicU32::new(0f32.to_bits()), width: AtomicU32::new(0.5f32.to_bits()) }
    }
    fn set(&self, osc: &Osc, level: f32) {
        self.wave.store(osc.wave.index() as u8, Ordering::Relaxed);
        self.freq.store(osc.freq.to_bits(), Ordering::Relaxed);
        self.width.store(osc.width.to_bits(), Ordering::Relaxed);
        self.level.store(level.to_bits(), Ordering::Relaxed);
    }
}

/// The sound itself: glides to the page's pitch and level so a change never clicks.
struct ToneSource {
    ctl: Arc<ToneCtl>,
    osc: Osc,
    gain: f32,
    rate: f32,
}

impl crate::sound::Source for ToneSource {
    fn fill(&mut self, out: &mut [f32]) {
        let wave = WAVES[self.ctl.wave.load(Ordering::Relaxed) as usize % WAVES.len()];
        if wave != self.osc.wave {
            self.osc.wave = wave;
        }
        let want_f = f32::from_bits(self.ctl.freq.load(Ordering::Relaxed));
        let want_g = f32::from_bits(self.ctl.level.load(Ordering::Relaxed));
        self.osc.width = f32::from_bits(self.ctl.width.load(Ordering::Relaxed));
        // About 5 ms to get there.
        let k = 1.0 - (-1.0 / (0.005 * self.rate)).exp();
        for s in out.iter_mut() {
            self.osc.freq += (want_f - self.osc.freq) * k;
            self.gain += (want_g - self.gain) * k;
            *s = self.osc.next(self.rate) * self.gain;
        }
    }
}

/// Levels (0..1 of full scale) the - and = keys step through.
pub(super) const LEVELS: [f32; 10] = [0.02, 0.05, 0.1, 0.15, 0.2, 0.3, 0.4, 0.5, 0.7, 1.0];
pub(super) const WIDTHS: [f32; 4] = [0.5, 0.25, 0.125, 0.0625];
/// Seconds for the sweep from 20 Hz to 20 kHz.
const SWEEP_S: f32 = 12.0;

pub(super) struct ToneView {
    /// The pitch as a (fractional) MIDI note: Up / Down move by a semitone.
    pub note: f32,
    pub wave: Wave,
    pub width_idx: usize,
    pub level_idx: usize,
    pub playing: bool,
    /// The sweep started at this time (its pitch follows the clock).
    pub sweep: Option<Instant>,
    ctl: Arc<ToneCtl>,
    pub err: Option<String>,
    /// Animation: the drawing's phase moves while it plays.
    pub t0: Instant,
    last_draw: Instant,
    /// Repeats of the J / K being held: the steps grow the longer it is held.
    pub held: u32,
    /// The row Up / Down chose (rows of [`TONE_ROWS`]; Note only shows).
    pub row: usize,
}

/// The Tone page's rows, in order; J / K change the chosen one.
pub(super) const TONE_ROWS: [&str; 6] = ["Wave", "Pitch", "Note", "Level", "Width", "Sweep"];

impl ToneView {
    pub fn new() -> Self {
        ToneView { note: 69.0, wave: Wave::Sine, width_idx: 0, level_idx: 4, playing: false, sweep: None, ctl: Arc::new(ToneCtl::new()), err: None, t0: Instant::now(), last_draw: Instant::now(), held: 0, row: 1 }
    }

    pub fn freq(&self) -> f32 {
        note_freq(self.note).clamp(20.0, 20_000.0)
    }

    pub fn level(&self) -> f32 {
        LEVELS[self.level_idx.min(LEVELS.len() - 1)]
    }

    pub fn width(&self) -> f32 {
        WIDTHS[self.width_idx % WIDTHS.len()]
    }

    pub fn osc(&self) -> Osc {
        Osc::new(self.wave, self.freq(), self.width())
    }

    /// Hand the current settings to the audio thread.
    fn push(&self) {
        let lvl = if self.playing { self.level() } else { 0.0 };
        self.ctl.set(&self.osc(), lvl);
    }

    pub fn start(&mut self) {
        if self.playing {
            return;
        }
        // Start silent and glide up: no click.
        self.ctl.set(&self.osc(), 0.0);
        let src = ToneSource { ctl: self.ctl.clone(), osc: self.osc(), gain: 0.0, rate: crate::sound::rate().max(8000) as f32 };
        if crate::sound::set_source(Some(Box::new(src))) {
            self.playing = true;
            self.err = None;
            self.push();
        } else {
            self.err = Some("No audio device".into());
        }
    }

    pub fn stop(&mut self) {
        if !self.playing {
            return;
        }
        self.playing = false;
        self.sweep = None;
        self.push();
        // The level glides to 0 in a few ms; then the source goes.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(40));
            crate::sound::set_source(None);
        });
    }

    pub fn toggle(&mut self) {
        if self.playing {
            self.stop()
        } else {
            self.start()
        }
    }

    pub fn step_note(&mut self, d: f32) {
        self.sweep = None;
        self.note = (self.note.round() + d).clamp(16.0, 135.0);
        self.push();
    }

    pub fn next_wave(&mut self, d: isize) {
        let i = (self.wave.index() as isize + d).rem_euclid(WAVES.len() as isize) as usize;
        self.wave = WAVES[i];
        self.push();
    }

    pub fn step_level(&mut self, d: isize) {
        self.level_idx = (self.level_idx as isize + d).clamp(0, LEVELS.len() as isize - 1) as usize;
        self.push();
    }

    pub fn step_width(&mut self, d: isize) {
        self.width_idx = (self.width_idx as isize + d).clamp(0, WIDTHS.len() as isize - 1) as usize;
        self.push();
    }

    /// Up / Down: the next row that can change (Note only shows; Width only for Pulse).
    pub fn step_row(&mut self, d: isize) {
        let n = TONE_ROWS.len() as isize;
        let mut r = self.row as isize;
        for _ in 0..n {
            r = (r + d).rem_euclid(n);
            if r != 2 && (r != 4 || self.wave == Wave::Pulse) {
                break;
            }
        }
        self.row = r as usize;
    }

    /// J / K on the chosen row: `d` is -1 / +1, `shift` an octave for the pitch.
    pub fn change_row(&mut self, d: isize, shift: bool, now: Instant) {
        match self.row {
            0 => self.next_wave(d),
            1 => self.step_note(d as f32 * if shift { 12.0 } else { tone_step(self.held) }),
            3 => self.step_level(d),
            4 => self.step_width(d),
            5 => {
                // K starts the sweep, J stops it.
                if (d > 0) != self.sweep.is_some() {
                    self.toggle_sweep(now);
                }
            }
            _ => {}
        }
    }

    pub fn next_width(&mut self) {
        self.width_idx = (self.width_idx + 1) % WIDTHS.len();
        self.push();
    }

    /// E: sweep 20 Hz -> 20 kHz (starts the sound), or stop sweeping.
    pub fn toggle_sweep(&mut self, now: Instant) {
        if self.sweep.is_some() {
            self.sweep = None;
            return;
        }
        if !self.wave.pitched() {
            self.wave = Wave::Sine;
        }
        self.sweep = Some(now);
        self.start();
    }

    /// Follow the sweep; true when the page should be drawn again.
    pub fn tick(&mut self, now: Instant) -> bool {
        if let Some(t) = self.sweep {
            let k = now.duration_since(t).as_secs_f32() / SWEEP_S;
            if k >= 1.0 {
                self.sweep = None;
                self.note = 69.0;
                self.stop();
                return true;
            }
            let f = 20.0 * 1000f32.powf(k);
            self.note = 69.0 + 12.0 * (f / 440.0).log2();
            self.push();
        }
        if self.playing && now.duration_since(self.last_draw) >= Duration::from_millis(50) {
            self.last_draw = now;
            return true;
        }
        false
    }
}

impl Drop for ToneView {
    fn drop(&mut self) {
        if self.playing {
            crate::sound::set_source(None);
        }
    }
}

// =============================================================== the input

pub(super) struct InputView {
    pub buf: VecDeque<f32>,
    /// Peak (0..1) that falls back slowly, and the loudest since the page opened.
    pub peak: f32,
    pub max: f32,
    pub rms: f32,
    pub pitch: Option<f32>,
    /// The spectrum's bands (dB) and their slowly falling tops.
    pub bands: Vec<f32>,
    pub tops: Vec<f32>,
    /// None = the default input.
    pub device: Option<recorder::Device>,
    pub err: Option<String>,
    pub listening: bool,
    /// 0 = waveform and spectrum, 1 = waveform, 2 = spectrum.
    pub view: usize,
    last_pitch: Instant,
    mock_t: f32,
    /// The mock voice's phase, carried so its pitch can glide.
    mock_ph: f32,
}

impl InputView {
    pub fn new() -> Self {
        InputView { buf: VecDeque::with_capacity(IN_KEEP), peak: 0.0, max: 0.0, rms: 0.0, pitch: None, bands: Vec::new(), tops: Vec::new(), device: None, err: None, listening: false, view: 0, last_pitch: Instant::now(), mock_t: 0.0, mock_ph: 0.0 }
    }

    pub fn device_name(&self) -> String {
        self.device.as_ref().map_or_else(|| "Default".to_string(), |d| d.name.clone())
    }

    /// What `arecord -D` gets, in order: the chosen card, or the sound server, then each card.
    pub fn devices(&self, cards: &[CardRow]) -> Vec<String> {
        let hw = |d: &recorder::Device| format!("plughw:CARD={},DEV={}", d.id, d.dev);
        match &self.device {
            Some(d) => vec![hw(d)],
            None => std::iter::once("pulse".to_string()).chain(cards.iter().filter(|r| r.input).map(|r| hw(&r.dev))).chain(std::iter::once("default".to_string())).collect(),
        }
    }

    /// New samples: meters fall back, the newest block sets them again.
    pub fn feed(&mut self, s: &[f32], now: Instant) {
        for &v in s {
            if self.buf.len() == IN_KEEP {
                self.buf.pop_front();
            }
            self.buf.push_back(v);
        }
        let pk = s.iter().fold(0f32, |m, v| m.max(v.abs()));
        let secs = s.len() as f32 / RATE as f32;
        // About 20 dB a second down.
        self.peak = (self.peak * 10f32.powf(-secs)).max(pk);
        self.max = self.max.max(pk);
        let tail: Vec<f32> = self.buf.iter().rev().take(2048).rev().copied().collect();
        self.rms = rms(&tail);
        if now.duration_since(self.last_pitch) >= Duration::from_millis(100) || crate::rt::frozen() {
            self.last_pitch = now;
            self.pitch = if tail.len() == 2048 { pitch(&tail, RATE as f32) } else { None };
        }
    }

    /// The spectrum of the newest [`FFT_N`] samples in `n` bands; the tops fall 30 dB a second.
    pub fn analyse(&mut self, n: usize, dt: f32) {
        if self.buf.len() < FFT_N {
            return;
        }
        let x: Vec<f32> = self.buf.iter().skip(self.buf.len() - FFT_N).copied().collect();
        self.bands = log_bands(&spectrum(&x), RATE as f32, n, 40.0, 16_000.0);
        if self.tops.len() != n {
            self.tops = self.bands.clone();
        }
        for (t, b) in self.tops.iter_mut().zip(&self.bands) {
            *t = (*t - 30.0 * dt).max(*b);
        }
    }

    /// The mock microphone: a voice that sings up a scale, breathes and sometimes claps.
    pub fn mock_block(&mut self, secs: f32) -> Vec<f32> {
        let n = (secs * RATE as f32) as usize;
        let mut out = Vec::with_capacity(n);
        let mut osc = Osc::new(Wave::Noise, 1.0, 0.5);
        osc.seed = 0x9e37_79b9 ^ (self.mock_t * 1000.0) as u32;
        for i in 0..n {
            let t = self.mock_t + i as f32 / RATE as f32;
            let step = [0.0, 2.0, 4.0, 5.0, 7.0, 9.0, 11.0, 12.0][((t / 1.2) as usize) % 8];
            // Like a singer: each note starts a little flat and slides in, then wavers a touch,
            // so the tuner has something to show.
            let into = t % 1.2;
            let cents = -35.0 * (-into * 3.5).exp() + 4.0 * (t * 5.5).sin();
            let f = note_freq(57.0 + step + cents / 100.0);
            let env = 0.5 + 0.5 * (t * 1.3).sin();
            self.mock_ph = (self.mock_ph + std::f32::consts::TAU * f / RATE as f32) % std::f32::consts::TAU;
            let ph = self.mock_ph;
            let voice = (ph.sin() + 0.5 * (2.0 * ph).sin() + 0.25 * (3.0 * ph).sin() + 0.12 * (5.0 * ph).sin()) * 0.22 * env;
            out.push(voice + osc.next(RATE as f32) * 0.01);
        }
        self.mock_t += secs;
        out
    }
}

/// Which channel of a stereo recording is the microphone: the louder one, kept until the other is
/// clearly louder (so a quiet moment does not flip it).
#[derive(Default)]
pub(super) struct Side2 {
    right: bool,
    energy: [f32; 2],
}

impl Side2 {
    /// Interleaved S16 LE frames -> the samples of the chosen channel.
    pub fn take(&mut self, bytes: &[u8]) -> Vec<f32> {
        let v = |b: &[u8]| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0;
        let frames: Vec<(f32, f32)> = bytes.chunks_exact(4).map(|f| (v(&f[0..2]), v(&f[2..4]))).collect();
        let (l, r) = frames.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x * x, b + y * y));
        for (e, now) in self.energy.iter_mut().zip([l, r]) {
            *e = *e * 0.9 + now;
        }
        let [el, er] = self.energy;
        if self.right && el > er * 4.0 {
            self.right = false;
        } else if !self.right && er > el * 4.0 {
            self.right = true;
        }
        frames.into_iter().map(|(a, b)| if self.right { b } else { a }).collect()
    }
}

/// The microphone, as raw samples from `arecord` while the Input page is in front. `devices` are
/// tried in order: one that ends at once without a sample gives way to the next (the system's
/// sound server first, then the card itself; `default` has no capture side on the Cardputer Zero).
pub(super) fn start_input(tx: Sender<Ev>, devices: Vec<String>) -> Worker {
    let w = Worker::new();
    let (stop, pid) = (w.stop.clone(), w.pid.clone());
    std::thread::spawn(move || {
        let mut last_err = String::from("No input");
        for dev in devices {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            match listen(&tx, &dev, &stop, &pid) {
                Ok(()) => return,
                Err(e) => last_err = e,
            }
        }
        if !stop.load(Ordering::SeqCst) {
            let _ = tx.send(Ev::AudioErr(last_err));
        }
    });
    w
}

/// One `arecord` run: Ok once it gave samples (and then ended or was stopped), Err when it gave none.
fn listen(tx: &Sender<Ev>, dev: &str, stop: &AtomicBool, pid: &AtomicI32) -> Result<(), String> {
    use std::io::Read as _;
    let rate = RATE.to_string();
    let mut child = Command::new("arecord")
        // Two channels: the Cardputer Zero's built-in mic is on one side only, and a mono
        // recording would average it with the silent other side (half the level).
        .args(["-q", "-D", dev, "-f", "S16_LE", "-r", &rate, "-c", "2", "-t", "raw"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "arecord is missing (alsa-utils)".to_string() } else { e.to_string() })?;
    pid.store(child.id() as i32, Ordering::SeqCst);
    let mut out = child.stdout.take().ok_or("no pipe")?;
    let mut buf = vec![0u8; 4096];
    let mut carry: Vec<u8> = Vec::new();
    let mut side = Side2::default();
    let mut got = false;
    while !stop.load(Ordering::SeqCst) {
        let n = match out.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        got = true;
        let mut bytes = std::mem::take(&mut carry);
        bytes.extend_from_slice(&buf[..n]);
        let whole = bytes.len() / 4 * 4;
        carry = bytes.split_off(whole);
        let s = side.take(&bytes);
        if tx.send(Ev::AudioIn(s)).is_err() {
            break;
        }
    }
    let _ = child.kill();
    let mut why = String::new();
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut why);
    }
    let _ = child.wait();
    pid.store(0, Ordering::SeqCst);
    let line = why.lines().rev().find(|l| !l.trim().is_empty()).map(|l| l.trim().to_string()).unwrap_or_else(|| "arecord stopped".into());
    if got {
        if !stop.load(Ordering::SeqCst) {
            let _ = tx.send(Ev::AudioErr(line));
        }
        Ok(())
    } else {
        Err(line)
    }
}

// =============================================================== the cards

#[derive(Clone, Debug, PartialEq)]
pub(super) struct CardRow {
    pub input: bool,
    pub dev: recorder::Device,
}

pub(super) struct CardsView {
    pub rows: Vec<CardRow>,
    pub loaded: bool,
    pub note: Option<String>,
}

impl CardsView {
    pub fn new() -> Self {
        CardsView { rows: Vec::new(), loaded: false, note: None }
    }
}

fn is_usb(card: u32) -> bool {
    Path::new(&format!("/proc/asound/card{card}/usbid")).exists()
}

/// `aplay -l` and `arecord -l`: outputs first.
pub(super) fn list_cards(mock: bool) -> (Vec<CardRow>, Option<String>) {
    let mk = |card, id: &str, name: &str, dev, usb| recorder::Device { card, id: id.into(), name: name.into(), dev, usb };
    if mock {
        return (
            vec![
                CardRow { input: false, dev: mk(0, "ES8389Audio", "ES8389 Audio", 0, false) },
                CardRow { input: false, dev: mk(1, "vc4hdmi", "vc4-hdmi", 0, false) },
                CardRow { input: true, dev: mk(0, "ES8389Audio", "ES8389 Audio", 0, false) },
                CardRow { input: true, dev: mk(2, "Device", "USB Audio Device", 0, true) },
            ],
            None,
        );
    }
    let mut rows = Vec::new();
    let mut note = None;
    for (prog, input) in [("aplay", false), ("arecord", true)] {
        match Command::new(prog).arg("-l").stdin(Stdio::null()).output() {
            Ok(o) => rows.extend(recorder::parse_arecord_l(&String::from_utf8_lossy(&o.stdout), &is_usb).into_iter().map(|dev| CardRow { input, dev })),
            Err(_) => note = Some(format!("{prog} is missing (alsa-utils)")),
        }
    }
    (rows, note)
}

// ============================================================ the pages

/// Five little pictures of the waves, `w` x `h` at (x, y).
fn draw_wave_icon(c: &mut Canvas, wave: Wave, x: i32, y: i32, w: i32, h: i32, col: Color) {
    let mid = y + h / 2;
    match wave {
        Wave::Noise | Wave::Pink => {
            let mut o = Osc::new(wave, 1.0, 0.5);
            let mut prev = None;
            for i in 0..w {
                let mut v = o.next(RATE as f32);
                if wave == Wave::Pink {
                    v = (v * 2.5).clamp(-1.0, 1.0);
                }
                let py = mid - (v * (h / 2) as f32) as i32;
                if let Some((px, qy)) = prev {
                    ui::line(c, px, qy, x + i, py, col);
                }
                prev = Some((x + i, py));
            }
        }
        _ => {
            let o = Osc::new(wave, 1.0, 0.3);
            let mut prev = None;
            for i in 0..=w {
                let v = o.shape(2.0 * i as f32 / w as f32);
                let py = mid - (v * (h / 2) as f32).round() as i32;
                if let Some((px, qy)) = prev {
                    ui::line(c, px, qy, x + i, py, col);
                }
                prev = Some((x + i, py));
            }
        }
    }
}

/// `n` blocks of a meter in `r`, lit up to `frac`, with the block at `mark` drawn hollow-lit.
fn draw_blocks(c: &mut Canvas, p: &Pal, r: Rect, n: i32, frac: f32, mark: Option<f32>) {
    let bw = (r.width() as i32 + 1) / n - 1;
    let lit = (frac.clamp(0.0, 1.0) * n as f32).round() as i32;
    let mk = mark.map(|m| ((m.clamp(0.0, 1.0) * n as f32).ceil() as i32 - 1).max(0));
    for i in 0..n {
        let b = Rect::new(r.x() + i * (bw + 1), r.y(), bw.max(1) as u32, r.height());
        if i < lit {
            ui::fill_rect(c, b, p.ink);
        } else if mk == Some(i) {
            ui::draw_rect(c, b, p.ink);
        } else {
            dither::fill(c, b, p.faint, Pattern::Quarter);
        }
    }
}

/// A trace of `v` (-1..1) across `r`.
fn draw_trace(c: &mut Canvas, p: &Pal, r: Rect, v: &[f32]) {
    let mid = r.y() + r.height() as i32 / 2;
    let half = (r.height() as i32 / 2 - 2) as f32;
    // The centre line, dotted.
    for x in (r.x() + 1..r.right() - 1).step_by(4) {
        ui::fill_rect(c, Rect::new(x, mid, 1, 1), p.faint);
    }
    if v.len() < 2 {
        return;
    }
    let w = r.width() as i32 - 2;
    let mut prev = None;
    for i in 0..w {
        let k = (i as usize * (v.len() - 1)) / (w.max(2) as usize - 1);
        let y = mid - (v[k].clamp(-1.0, 1.0) * half).round() as i32;
        let x = r.x() + 1 + i;
        if let Some((px, py)) = prev {
            ui::line(c, px, py, x, y, p.ink);
        }
        prev = Some((x, y));
    }
}

/// Bands (dB, -90..0) as bars across `r`, the tops as a dot each; -72 dB is the floor.
fn draw_bands(c: &mut Canvas, p: &Pal, r: Rect, bands: &[f32], tops: &[f32]) {
    if bands.is_empty() {
        return;
    }
    let floor = -72.0;
    let h = r.height() as i32 - 2;
    let bw = ((r.width() as i32 - 2) / bands.len() as i32).max(1);
    let x0 = r.x() + 1 + (r.width() as i32 - 2 - bw * bands.len() as i32) / 2;
    let y_of = |d: f32| r.bottom() - 1 - (((d - floor) / -floor).clamp(0.0, 1.0) * h as f32).round() as i32;
    for (i, &d) in bands.iter().enumerate() {
        let x = x0 + i as i32 * bw;
        let y = y_of(d);
        if y < r.bottom() - 1 {
            let bar = Rect::new(x, y, (bw - 1).max(1) as u32, (r.bottom() - 1 - y) as u32);
            dither::fill(c, bar, p.ink, Pattern::Half);
            ui::fill_rect(c, Rect::new(x, y, (bw - 1).max(1) as u32, 1), p.ink);
        }
        if let Some(&t) = tops.get(i) {
            let ty = y_of(t);
            if ty < r.bottom() - 2 {
                ui::fill_rect(c, Rect::new(x, ty - 1, (bw - 1).max(1) as u32, 1), p.ink);
            }
        }
    }
}

/// Small frequency marks under a spectrum: 100, 1k, 10k.
fn draw_freq_marks(c: &mut Canvas, ctx: &Ctx, p: &Pal, r: Rect, lo: f32, hi: f32) {
    for (f, t) in [(100.0, "100"), (1000.0, "1k"), (10_000.0, "10k")] {
        let k = (f / lo).ln() / (hi / lo).ln();
        let x = r.x() + 1 + (k * (r.width() as f32 - 2.0)) as i32;
        for y in (r.y() + 1..r.bottom() - 1).step_by(3) {
            ui::fill_rect(c, Rect::new(x, y, 1, 1), p.faint);
        }
        ctx.fs.draw_text(c, x + 2, r.y() + 1, t, p.faint);
    }
}

/// Key / value rows down the left column, from body row `first`.
pub(super) fn draw_rows(c: &mut Canvas, ctx: &Ctx, p: &Pal, first: i32, rows: &[(&str, String)]) {
    for (i, (k, v)) in rows.iter().enumerate() {
        let n = first + i as i32;
        if n >= body_rows() {
            break;
        }
        let mut row = row_rect(n);
        row.set_width(ETH_COL_W as u32);
        zebra(c, p, row, n as usize);
        ctx.fs.draw_text(c, row.x() + 4, row.y() + 1, &i18n::tr_s(k), p.faint);
        let v = chrome::fit_text(ctx.fs, v, ETH_COL_W - 58);
        right_text(c, ctx, row.right() - 4, row.y(), &v, p.ink);
    }
}

/// The graph area split: the waveform on top, the spectrum under it (or one of them, whole).
fn split(g: Rect, view: usize) -> (Option<Rect>, Option<Rect>) {
    match view {
        1 => (Some(g), None),
        2 => (None, Some(g)),
        _ => {
            let top = (g.height() as i32 * 9 / 20).max(20);
            (Some(Rect::new(g.x(), g.y(), g.width(), top as u32)), Some(Rect::new(g.x(), g.y() + top - 1, g.width(), g.height() - top as u32 + 1)))
        }
    }
}

/// The step of a held J / K after `held` repeats: 1 at first, then 2, 5, 10.
pub(super) fn hold_step(held: u32) -> i32 {
    match held {
        0..=5 => 1,
        6..=14 => 2,
        15..=29 => 5,
        _ => 10,
    }
}

/// Semitones per step after `held` repeats of a held key: 1 for the first half second or so, then
/// one more every few repeats, an octave at most.
pub(super) fn tone_step(held: u32) -> f32 {
    (1 + held / 6).min(12) as f32
}

fn caps_of(keys: &str) -> Vec<String> {
    keys.chars().map(|k| keycap::label(&k.to_string())).collect()
}

fn caps_width(keys: &str) -> i32 {
    let caps = caps_of(keys);
    caps.iter().map(|k| keycap::width(k)).sum::<i32>() + caps.len().saturating_sub(1) as i32
}

/// The keys that change a row, as the footer's key caps from `x` ("-=" is two caps).
fn draw_caps(c: &mut Canvas, p: &Pal, x: i32, row: Rect, keys: &str) {
    let mut x = x;
    for k in caps_of(keys) {
        let cr = keycap::draw(c, x, row, &k, p.ink, p.bg);
        x = cr.right() + 1;
    }
}

/// [`draw_rows`] with the key that changes each row as key caps at the start of its value column
/// (`| Sweep | [E]     off |`). Returns the label column's width (where its rule is).
pub(super) fn draw_rows_keys(c: &mut Canvas, ctx: &Ctx, p: &Pal, first: i32, rows: &[(&str, String, &str)], sel: Option<usize>) -> i32 {
    let lw = (rows.iter().map(|r| ctx.fs.measure_text(&i18n::tr_s(r.0))).max().unwrap_or(0) + 10).clamp(54, 84);
    for (i, (k, v, key)) in rows.iter().enumerate() {
        let n = first + i as i32;
        if n >= body_rows() {
            break;
        }
        let mut row = row_rect(n);
        row.set_width(ETH_COL_W as u32);
        let on = sel == Some(i);
        let (fg, faint) = if on { (p.sel_fg, p.sel_fg) } else { (p.ink, p.faint) };
        if on {
            ui::fill_rect(c, row, p.sel_bg);
        } else {
            zebra(c, p, row, n as usize);
        }
        ctx.fs.draw_text(c, row.x() + 4, row.y() + 1, &chrome::fit_text(ctx.fs, &i18n::tr_s(k), lw - 7), faint);
        // The chosen row shows J K (they change it); the others their own key, if any.
        let key = if on { "JK" } else { *key };
        let kw = if key.is_empty() { 0 } else { caps_width(key) + 4 };
        if !key.is_empty() {
            draw_caps(c, p, row.x() + lw + 4, row, key);
        }
        let v = chrome::fit_text(ctx.fs, v, ETH_COL_W - lw - 8 - kw);
        right_text(c, ctx, row.right() - 4, row.y(), &v, fg);
    }
    lw
}

impl Interceptor {
    pub(super) fn tone_key(&mut self, key: Keycode, mods: Mod, repeat: bool) -> bool {
        let shift = mods.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        let t = &mut self.tone;
        let k = arrow_alias(key);
        // Held J / K: the pitch moves a semitone at a time at first, then 2, 3... an octave.
        t.held = if repeat && matches!(k, Keycode::J | Keycode::K) { t.held + 1 } else { 0 };
        match k {
            Keycode::Return => t.toggle(),
            Keycode::Up => t.step_row(-1),
            Keycode::Down => t.step_row(1),
            // J / K: less / more of the chosen row (letters: symbols need SYM on the Cardputer).
            Keycode::J => t.change_row(-1, shift, Instant::now()),
            Keycode::K => t.change_row(1, shift, Instant::now()),
            Keycode::PageUp => t.step_note(12.0),
            Keycode::PageDown => t.step_note(-12.0),
            Keycode::N => {
                t.next_wave(if shift { -1 } else { 1 });
                if t.row == 4 && t.wave != Wave::Pulse {
                    t.row = 0;
                }
            }
            Keycode::Equals | Keycode::KpPlus => t.step_level(1),
            Keycode::Minus | Keycode::KpMinus => t.step_level(-1),
            Keycode::RightBracket | Keycode::LeftBracket => t.next_width(),
            Keycode::E => t.toggle_sweep(Instant::now()),
            Keycode::A | Keycode::Home => {
                t.note = 69.0;
                t.sweep = None;
                t.push();
            }
            _ => return false,
        }
        true
    }

    pub(super) fn input_key(&mut self, key: Keycode) -> bool {
        match arrow_alias(key) {
            Keycode::V => self.input.view = (self.input.view + 1) % 3,
            Keycode::N => self.input_next_device(),
            Keycode::Delete | Keycode::Backspace => self.input.max = 0.0,
            _ => return false,
        }
        true
    }

    /// N on Input: the next card that records (after the last, the default again).
    pub(super) fn input_next_device(&mut self) {
        self.cards_load();
        let ins: Vec<recorder::Device> = self.cards.rows.iter().filter(|r| r.input).map(|r| r.dev.clone()).collect();
        let at = self.input.device.as_ref().and_then(|d| ins.iter().position(|e| e == d));
        self.input.device = match at {
            None => ins.first().cloned(),
            Some(i) => ins.get(i + 1).cloned(),
        };
        self.input_restart();
    }

    pub(super) fn input_restart(&mut self) {
        self.input.buf.clear();
        self.input.max = 0.0;
        self.input.peak = 0.0;
        self.input.err = None;
        if matches!(self.page, PAGE_INPUT | PAGE_TUNER) {
            self.last_page_started = None;
            self.worker = None;
        }
    }

    pub(super) fn cards_load(&mut self) {
        if !self.cards.loaded {
            let (rows, note) = list_cards(self.mock);
            self.cards.rows = rows;
            self.cards.note = note;
            self.cards.loaded = true;
        }
    }

    pub(super) fn cards_rescan(&mut self) {
        self.cards.loaded = false;
        self.cards_load();
    }

    /// Return on Cards: an input becomes the one Input listens to, and Input opens.
    pub(super) fn cards_use_selected(&mut self) -> bool {
        let Some(r) = self.cards.rows.get(self.cur[PAGE_CARDS]).cloned() else { return false };
        if !r.input {
            self.cards.note = Some("Only inputs can be listened to".into());
            return true;
        }
        self.input.device = Some(r.dev);
        self.set_page(PAGE_INPUT);
        self.back_to = Some(PAGE_CARDS);
        self.input_restart();
        true
    }

    /// The Audio pages' share of a tick: the sweep, the mock microphone, the spectrum.
    pub(super) fn audio_tick(&mut self, now: Instant, dt: f32) -> bool {
        let mut dirty = self.tone.tick(now);
        if self.group.is_some() && matches!(self.page, PAGE_INPUT | PAGE_TUNER) {
            if self.mock && !self.paused {
                let secs = if crate::rt::frozen() { IN_KEEP as f32 / RATE as f32 } else { dt.clamp(0.0, 0.2) };
                if !(crate::rt::frozen() && self.input.buf.len() >= IN_KEEP) {
                    let s = self.input.mock_block(secs);
                    self.input.feed(&s, now);
                    self.input.listening = true;
                }
            }
            if !self.paused {
                self.input.analyse(audio_bands(), dt);
                self.tuner.update(self.input.pitch, now, dt);
                dirty = true;
            }
        }
        dirty
    }

    pub(super) fn draw_tone(&mut self, c: &mut Canvas, ctx: &Ctx, p: &Pal) {
        let t = &self.tone;
        // Row 0: the five waves; the chosen one is lit.
        let row = {
            let mut r = row_rect(0);
            r.set_width(ETH_COL_W as u32);
            r
        };
        zebra(c, p, row, 0);
        let cell = ETH_COL_W / WAVES.len() as i32;
        for (i, w) in WAVES.iter().enumerate() {
            let x = row.x() + i as i32 * cell;
            let r = Rect::new(x + 1, row.y(), (cell - 2) as u32, (ROW - 1) as u32);
            let on = *w == t.wave;
            if on {
                ui::fill_rect(c, r, p.sel_bg);
            }
            draw_wave_icon(c, *w, x + 5, row.y() + 3, cell - 10, ROW - 7, if on { p.sel_fg } else { p.ink });
        }
        let (name, cents) = note_of(t.freq());
        let pitched = t.wave.pitched();
        let rows: Vec<(&str, String, &str)> = vec![
            ("Wave", i18n::tr_s(t.wave.name()), "N"),
            ("Pitch", if pitched { fmt_hz(t.freq()) } else { "-".into() }, ""),
            ("Note", if pitched { format!("{name} {cents:+}c") } else { "-".into() }, ""),
            ("Level", String::new(), ""),
            ("Width", if t.wave == Wave::Pulse { format!("{:.1}%", t.width() * 100.0) } else { "-".into() }, ""),
            ("Sweep", if t.sweep.is_some() { "20 Hz - 20 kHz".into() } else { i18n::tr_s("off") }, "E"),
        ];
        // On the tab strip no row is chosen yet (J / K do nothing until inside).
        let on = !self.tabs_focus();
        let lw = draw_rows_keys(c, ctx, p, 1, &rows, Some(t.row).filter(|_| on));
        // The level as blocks between the rule and its dB.
        let lr = row_rect(4);
        let dbt = format!("{:.0} dB", db(t.level()));
        let dbx = lr.x() + ETH_COL_W - 4 - ctx.fs.measure_text(&dbt);
        let bx = lr.x() + lw + 4 + if on && t.row == 3 { caps_width("JK") + 4 } else { 0 };
        let bw = (dbx - 4 - bx).clamp(12, 40);
        // On the chosen row the blocks and the dB take the selection's ink.
        let sp = Pal { ink: if on && t.row == 3 { p.sel_fg } else { p.ink }, ..*p };
        draw_blocks(c, &sp, Rect::new(bx, lr.y() + 4, bw as u32, 8), LEVELS.len() as i32, (t.level_idx + 1) as f32 / LEVELS.len() as f32, None);
        ctx.fs.draw_text(c, dbx, lr.y() + 1, &dbt, sp.ink);
        vsep(c, p, LIST_X + lw, 1);

        let g = eth_graph_rect();
        let state = match (&t.err, t.playing) {
            (Some(e), _) => i18n::tr_s(e),
            (None, true) => i18n::tr_s("playing"),
            (None, false) => i18n::tr_s("ready"),
        };
        ctx.fs.draw_text(c, g.x(), BODY_Y + 1, &i18n::tr_s("Tone"), p.faint);
        right_text(c, ctx, g.right(), BODY_Y, &state, p.faint);
        ui::fill_rect(c, g, p.paper);
        let (sr, fr) = split(g, 0);
        let anim = if t.playing && !crate::rt::frozen() { t.t0.elapsed().as_secs_f32() * 0.5 } else { 0.0 };
        let mut osc = t.osc();
        if let Some(sr) = sr {
            let w = sr.width() as usize - 2;
            let v: Vec<f32> = if pitched {
                // Two cycles of the shape, scrolling slowly while it plays.
                (0..w).map(|i| osc.shape(anim + 2.0 * i as f32 / w as f32) * 0.8).collect()
            } else {
                let mut o = osc.clone();
                o.seed ^= (anim * 997.0) as u32;
                let v = o.render(w * 4, RATE as f32);
                v.iter().step_by(4).map(|x| (x * if t.wave == Wave::Pink { 2.5 } else { 0.8 }).clamp(-1.0, 1.0)).collect()
            };
            draw_trace(c, p, sr, &v);
            ui::draw_rect(c, sr, p.ink);
        }
        if let Some(fr) = fr {
            osc.seed ^= (anim * 131.0) as u32;
            let _ = osc.render(256, RATE as f32); // settle the pink filter
            let x = osc.render(FFT_N * 2, RATE as f32);
            let bands = log_bands(&spectrum(&x[FFT_N..]), RATE as f32, audio_bands(), 40.0, 16_000.0);
            let bands: Vec<f32> = bands.iter().map(|d| d + 6.0).collect();
            draw_freq_marks(c, ctx, p, fr, 40.0, 16_000.0);
            draw_bands(c, p, fr, &bands, &[]);
            ui::draw_rect(c, fr, p.ink);
        }
    }

    pub(super) fn draw_input(&mut self, c: &mut Canvas, ctx: &Ctx, p: &Pal) {
        let iv = &self.input;
        let (name, cents) = iv.pitch.map(note_of).unwrap_or_default();
        let rows: Vec<(&str, String)> = vec![
            ("From", iv.device_name()),
            ("Level", String::new()),
            ("Peak", format!("{:.1} dB", db(iv.peak))),
            ("RMS", format!("{:.1} dB", db(iv.rms))),
            ("Loudest", format!("{:.1} dB", db(iv.max))),
            ("Pitch", iv.pitch.map_or_else(|| "-".into(), fmt_hz)),
            ("Note", if iv.pitch.is_some() { format!("{name} {cents:+}c") } else { "-".into() }),
        ];
        draw_rows(c, ctx, p, 0, &rows);
        // -60..0 dB on the blocks, the slow peak as a hollow block.
        let lr = row_rect(1);
        let frac = |v: f32| (db(v) + 60.0) / 60.0;
        draw_blocks(c, p, Rect::new(lr.x() + 54, lr.y() + 4, (ETH_COL_W - 60) as u32, 8), 16, frac(iv.rms * 1.414), Some(frac(iv.peak)));
        vsep(c, p, LIST_X + 54, 0);

        let g = eth_graph_rect();
        let state = match (&iv.err, iv.listening) {
            (Some(e), _) => e.clone(),
            (None, true) if self.paused => i18n::tr_s("paused"),
            (None, true) => i18n::tr_s("listening"),
            (None, false) => i18n::tr_s("starting"),
        };
        ctx.fs.draw_text(c, g.x(), BODY_Y + 1, &i18n::tr_s("Input"), p.faint);
        let st = chrome::fit_text(ctx.fs, &state, g.width() as i32 - 40);
        right_text(c, ctx, g.right(), BODY_Y, &st, p.faint);
        ui::fill_rect(c, g, p.paper);
        let (sr, fr) = split(g, iv.view);
        if let Some(sr) = sr {
            // The newest 1024 samples (~23 ms), started at a rising zero crossing so a steady note
            // stands still.
            let n = iv.buf.len();
            let want = 1024.min(n);
            let mut start = n.saturating_sub(want + 512);
            let lim = n.saturating_sub(want);
            while start + 1 < lim && !(iv.buf[start] <= 0.0 && iv.buf[start + 1] > 0.0) {
                start += 1;
            }
            let v: Vec<f32> = iv.buf.iter().skip(start.min(lim)).take(want).map(|x| x * 1.5).collect();
            draw_trace(c, p, sr, &v);
            ui::draw_rect(c, sr, p.ink);
        }
        if let Some(fr) = fr {
            draw_freq_marks(c, ctx, p, fr, 40.0, 16_000.0);
            draw_bands(c, p, fr, &iv.bands, &iv.tops);
            ui::draw_rect(c, fr, p.ink);
        }
    }

    pub(super) fn draw_cards(&mut self, c: &mut Canvas, ctx: &Ctx, p: &Pal) {
        self.cards_load();
        let (first, rows) = (self.scroll[PAGE_CARDS], body_rows() as usize);
        if self.cards.rows.is_empty() {
            let why = self.cards.note.clone().unwrap_or_else(|| "No sound cards found.".into());
            empty_note(c, ctx, p, 0, &why, "Check the cable, then R to look again.");
            return;
        }
        let cur = self.cur[PAGE_CARDS];
        let using = self.input.device.clone();
        for (i, r) in self.cards.rows.iter().enumerate().skip(first).take(rows) {
            let n = (i - first) as i32;
            let row = row_rect(n);
            let sel = i == cur;
            let (fg, faint) = if sel { (p.sel_fg, p.sel_fg) } else { (p.ink, p.faint) };
            if sel {
                ui::fill_rect(c, row, p.sel_bg);
            } else {
                zebra(c, p, row, n as usize);
            }
            let dir = i18n::tr_s(if r.input { "In" } else { "Out" });
            ctx.fs.draw_text(c, row.x() + 4, row.y() + 1, &dir, faint);
            let mut name = r.dev.name.clone();
            if r.dev.usb {
                name.push_str(" (USB)");
            }
            if r.input && using.as_ref() == Some(&r.dev) {
                name = format!("{name}  *");
            }
            let hw = format!("{}:{}", r.dev.card, r.dev.dev);
            let hw_w = ctx.fs.measure_text(&hw);
            let nm = chrome::fit_text(ctx.fs, &name, row.width() as i32 - 40 - hw_w - 12);
            ctx.fs.draw_text(c, row.x() + 36, row.y() + 1, &nm, fg);
            right_text(c, ctx, row.right() - 4, row.y(), &hw, faint);
        }
        if let Some(n) = &self.cards.note {
            let last = row_rect(body_rows() - 1);
            if self.cards.rows.len() < body_rows() as usize {
                ctx.fs.draw_text(c, last.x() + 4, last.y() + 1, &chrome::fit_text(ctx.fs, &i18n::tr_s(n), last.width() as i32 - 8), p.faint);
            }
        }
    }
}

/// Bars in the spectrum: 2 px each across the graph (72 on 320 x 170, more in a wider window).
pub(super) fn audio_bands() -> usize {
    ((eth_graph_rect().width() as usize).saturating_sub(2) / 3).max(16)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak_bin(mag: &[f32]) -> usize {
        mag.iter().enumerate().fold((0, 0f32), |b, (i, v)| if *v > b.1 { (i, *v) } else { b }).0
    }

    #[test]
    fn the_louder_side_of_a_stereo_recording_is_the_mic() {
        let frame = |l: i16, r: i16| [l.to_le_bytes(), r.to_le_bytes()].concat();
        let block = |l: i16, r: i16| (0..64).flat_map(|i| frame(if i % 2 == 0 { l } else { -l }, if i % 2 == 0 { r } else { -r })).collect::<Vec<u8>>();
        let mut s = Side2::default();
        assert_eq!(s.take(&block(1000, 10))[0], 1000.0 / 32768.0, "the left side");
        // The right side gets louder: it takes over once it is clearly louder.
        let mut last = 0.0;
        for _ in 0..40 {
            last = s.take(&block(10, 3000))[0];
        }
        assert_eq!(last, 3000.0 / 32768.0);
        // A quiet moment keeps the side.
        assert_eq!(s.take(&block(0, 0)).len(), 64);
        assert!(s.right);
    }

    #[test]
    fn a_quiet_voice_still_has_a_pitch() {
        let x: Vec<f32> = (0..4096).map(|i| 0.004 * (std::f32::consts::TAU * 220.0 * i as f32 / 44_100.0).sin()).collect();
        let f = pitch(&x, 44_100.0).unwrap();
        assert!((f - 220.0).abs() < 2.0, "{f}");
    }

    #[test]
    fn a_held_key_takes_bigger_steps() {
        assert_eq!((tone_step(0), tone_step(5), tone_step(6), tone_step(12), tone_step(500)), (1.0, 1.0, 2.0, 3.0, 12.0));
    }

    #[test]
    fn a_sine_is_one_line_in_the_spectrum() {
        let mut o = Osc::new(Wave::Sine, 1000.0, 0.5);
        let x = o.render(1024, 44_100.0);
        let m = spectrum(&x);
        assert_eq!(m.len(), 512);
        let k = peak_bin(&m);
        let hz = k as f32 * 44_100.0 / 1024.0;
        assert!((hz - 1000.0).abs() < 50.0, "{hz}");
        assert!((m[k] - 1.0).abs() < 0.25, "full scale reads about 1: {}", m[k]);
        // Far from the line it is quiet.
        assert!(m[k * 3] < 0.01);
    }

    #[test]
    fn a_saw_has_every_harmonic_and_a_square_only_the_odd_ones() {
        let f = 44_100.0 / 1024.0 * 20.0; // on a bin
        let saw = spectrum(&Osc::new(Wave::Saw, f, 0.5).render(1024, 44_100.0));
        let sq = spectrum(&Osc::new(Wave::Pulse, f, 0.5).render(1024, 44_100.0));
        assert!(saw[40] > 0.2, "saw 2nd: {}", saw[40]);
        assert!(sq[40] < 0.05, "square has no 2nd: {}", sq[40]);
        assert!(sq[60] > 0.2, "square 3rd: {}", sq[60]);
        for x in Osc::new(Wave::Saw, 3000.0, 0.5).render(2000, 44_100.0) {
            assert!(x.abs() <= 1.3);
        }
    }

    #[test]
    fn pink_noise_falls_off_white_noise_does_not() {
        let avg = |w: Wave, lo: usize, hi: usize| {
            let mut o = Osc::new(w, 1.0, 0.5);
            let _ = o.render(4096, 44_100.0);
            let mut s = vec![0f32; 512];
            for _ in 0..16 {
                for (a, b) in s.iter_mut().zip(spectrum(&o.render(1024, 44_100.0))) {
                    *a += b * b;
                }
            }
            s[lo..hi].iter().sum::<f32>() / (hi - lo) as f32
        };
        // 2.5 octaves apart: pink is ~7.5 dB (x5.6 in power) down, white about level.
        let (pl, ph) = (avg(Wave::Pink, 10, 20), avg(Wave::Pink, 60, 120));
        let (wl, wh) = (avg(Wave::Noise, 10, 20), avg(Wave::Noise, 60, 120));
        assert!(pl / ph > 3.0, "pink {}", pl / ph);
        assert!((wl / wh) < 2.0 && (wl / wh) > 0.5, "white {}", wl / wh);
    }

    #[test]
    fn the_pitch_of_a_sung_note_is_found() {
        for f in [110.0, 220.0, 441.0, 880.0] {
            let x: Vec<f32> = (0..2048).map(|i| {
                let ph = std::f32::consts::TAU * f * i as f32 / 44_100.0;
                0.4 * ph.sin() + 0.2 * (2.0 * ph).sin() + 0.1 * (3.0 * ph).sin()
            }).collect();
            let p = pitch(&x, 44_100.0).unwrap();
            assert!((p - f).abs() / f < 0.01, "{f}: {p}");
        }
        assert_eq!(pitch(&[0.0; 2048], 44_100.0), None);
        let noise = Osc::new(Wave::Noise, 1.0, 0.5).render(2048, 44_100.0);
        assert_eq!(pitch(&noise, 44_100.0), None);
    }

    #[test]
    fn notes_and_numbers() {
        assert_eq!(note_of(440.0), ("A4".to_string(), 0));
        assert_eq!(note_of(261.63).0, "C4");
        assert_eq!(note_of(445.0).1, 20);
        assert!((note_freq(60.0) - 261.63).abs() < 0.01);
        assert_eq!(fmt_hz(440.0), "440.0 Hz");
        assert_eq!(fmt_hz(1234.0), "1.23 kHz");
        assert_eq!(fmt_hz(20_000.0), "20.0 kHz");
        let b = log_bands(&spectrum(&Osc::new(Wave::Sine, 1000.0, 0.5).render(1024, 44_100.0)), 44_100.0, 60, 40.0, 16_000.0);
        assert_eq!(b.len(), 60);
        let top = b.iter().enumerate().fold((0, -100f32), |m, (i, v)| if *v > m.1 { (i, *v) } else { m }).0;
        // 1 kHz sits at log(1000/40)/log(400) of the axis.
        let want = ((1000f32 / 40.0).ln() / 400f32.ln() * 60.0) as usize;
        assert!(top.abs_diff(want) <= 1, "{top} {want}");
    }

    #[test]
    fn the_tone_page_steps_and_stays_in_range() {
        let mut t = ToneView::new();
        assert_eq!(t.freq(), 440.0);
        t.step_note(12.0);
        assert!((t.freq() - 880.0).abs() < 0.01);
        for _ in 0..200 {
            t.step_note(-1.0);
        }
        assert!(t.freq() >= 20.0);
        for _ in 0..20 {
            t.step_level(1);
        }
        assert_eq!(t.level(), 1.0);
        t.next_wave(1);
        assert_eq!(t.wave, Wave::Saw);
        t.next_wave(-2);
        assert_eq!(t.wave, Wave::Pink);
        // Without an audio device it says so instead of playing.
        t.start();
        assert!(!t.playing);
        assert!(t.err.is_some());
    }

    #[test]
    fn the_input_meters_follow_the_sound() {
        let mut v = InputView::new();
        let now = Instant::now();
        let s = v.mock_block(0.1);
        v.feed(&s, now);
        assert!(v.peak > 0.05 && v.peak <= 1.0);
        assert!(v.max >= v.peak);
        let s = v.mock_block(0.1);
        v.feed(&s, now + Duration::from_secs(1));
        v.analyse(60, 0.1);
        assert_eq!(v.bands.len(), 60);
        assert!(v.pitch.is_some(), "the mock voice is pitched");
    }

    #[test]
    fn arecord_lists_become_cards() {
        let (rows, note) = list_cards(true);
        assert!(note.is_none());
        assert!(rows.iter().any(|r| r.input) && rows.iter().any(|r| !r.input));
    }
}
