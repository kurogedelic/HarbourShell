//! MIDI's Play and Library tools.
//!
//! * **Play** sends to one destination ([`seq::Out`]): the Cardputer's keyboard as two octaves of
//!   piano (Return turns it on, Esc off; a key held is a note held), and the controls a test needs:
//!   channel, velocity, program change, any controller and its value, pitch bend. Notes coming in
//!   (from a keyboard on the Listen side) light the same piano.
//! * **SysEx** is a library of `.syx` files in Documents/SysEx: send one, record what arrives into
//!   new files, and ask the devices who they are (the universal Identity Request).

use super::*;
use seq::Out;
use std::path::PathBuf;

// ===================================================================== Play

/// The rows of the Play page's left column.
pub(super) const PLAY_ROWS: [&str; 8] = ["To", "Channel", "Octave", "Velocity", "Program", "Controller", "Value", "Bend"];

pub(super) struct PlayView {
    pub out: Option<Out>,
    pub err: Option<String>,
    /// Writable ports ("20:0", name) and the chosen one.
    pub dests: Vec<(String, String)>,
    pub dest_idx: usize,
    pub dests_loaded: bool,
    pub ch: u8,
    pub vel: u8,
    /// The lower row's C is C(octave): Z = C3 at first, Q an octave up.
    pub octave: i32,
    pub program: u8,
    pub cc: u8,
    pub cc_val: u8,
    pub bend: i32,
    pub row: usize,
    /// Repeats of the J / K being held: the steps grow the longer it is held.
    pub held_n: u32,
    /// The keyboard plays notes (Return on, Esc off).
    pub keys: bool,
    /// Key held -> the note it started.
    pub held: Vec<(Keycode, u8)>,
    /// What was sent last, newest last (at most 3).
    pub log: VecDeque<String>,
}

impl PlayView {
    pub fn new() -> Self {
        PlayView { out: None, err: None, dests: Vec::new(), dest_idx: 0, dests_loaded: false, ch: 0, vel: 100, octave: 3, program: 0, cc: 1, cc_val: 0, bend: 0, row: 0, held_n: 0, keys: false, held: Vec::new(), log: VecDeque::new() }
    }

    pub fn dest_name(&self) -> String {
        self.dests.get(self.dest_idx).map_or_else(|| "-".into(), |d| d.1.clone())
    }

    /// The notes played now.
    pub fn sounding(&self) -> impl Iterator<Item = u8> + '_ {
        self.held.iter().map(|h| h.1)
    }
}

/// The note a key plays, `base` being the lower row's C: Z S X D C V G B H N J M , L . ; / and an
/// octave up Q 2 W 3 E R 5 T 6 Y 7 U I 9 O 0 P (the usual tracker layout).
pub(super) fn key_note(key: Keycode, base: i32) -> Option<u8> {
    const LOW: [Keycode; 17] = [
        Keycode::Z, Keycode::S, Keycode::X, Keycode::D, Keycode::C, Keycode::V, Keycode::G, Keycode::B, Keycode::H, Keycode::N, Keycode::J, Keycode::M,
        Keycode::Comma, Keycode::L, Keycode::Period, Keycode::Semicolon, Keycode::Slash,
    ];
    const HIGH: [Keycode; 17] = [
        Keycode::Q, Keycode::Num2, Keycode::W, Keycode::Num3, Keycode::E, Keycode::R, Keycode::Num5, Keycode::T, Keycode::Num6, Keycode::Y, Keycode::Num7, Keycode::U,
        Keycode::I, Keycode::Num9, Keycode::O, Keycode::Num0, Keycode::P,
    ];
    let i = LOW.iter().position(|k| *k == key).map(|i| i as i32).or_else(|| HIGH.iter().position(|k| *k == key).map(|i| i as i32 + 12))?;
    let n = base + i;
    (0..=127).contains(&n).then_some(n as u8)
}

/// A message in words: "Note on C4 100", "CC 1 = 64", "Program 5", "Bend +2048".
pub(super) fn describe(bytes: &[u8]) -> String {
    let Some(&st) = bytes.first() else { return String::new() };
    let d = |i: usize| bytes.get(i).copied().unwrap_or(0);
    let ch = (st & 15) + 1;
    match st & 0xF0 {
        0x90 if d(2) > 0 => format!("{ch}: Note on {} {}", note_name(d(1)), d(2)),
        0x80 | 0x90 => format!("{ch}: Note off {}", note_name(d(1))),
        0xB0 => format!("{ch}: CC {} = {}", d(1), d(2)),
        0xC0 => format!("{ch}: Program {}", d(1) as u32 + 1),
        0xE0 => format!("{ch}: Bend {:+}", ((d(2) as i32) << 7 | d(1) as i32) - 8192),
        0xF0 => format!("SysEx {} bytes", bytes.len()),
        _ => hex_str(bytes, 6),
    }
}

/// Pitch bend -8192..8191 as its three bytes.
pub(super) fn bend_bytes(ch: u8, v: i32) -> [u8; 3] {
    let u = (v.clamp(-8192, 8191) + 8192) as u16;
    [0xE0 | (ch & 15), (u & 0x7F) as u8, (u >> 7) as u8]
}

// =================================================================== SysEx

#[derive(Clone, Debug, PartialEq)]
pub(super) struct SyxFile {
    pub name: String,
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

impl SyxFile {
    pub fn messages(&self) -> Vec<Vec<u8>> {
        split_sysex(&self.bytes)
    }
}

pub(super) struct SysexView {
    pub files: Vec<SyxFile>,
    pub loaded: bool,
    /// Incoming SysEx is saved as files.
    pub recording: bool,
    /// An incoming message not finished yet (ALSA hands long ones over in pieces).
    pub partial: Vec<u8>,
    pub note: Option<String>,
    /// Messages still to send (one a tick, so a long dump does not stall the screen).
    pub queue: VecDeque<Vec<u8>>,
    pub received: u32,
}

impl SysexView {
    pub fn new() -> Self {
        SysexView { files: Vec::new(), loaded: false, recording: false, partial: Vec::new(), note: None, queue: VecDeque::new(), received: 0 }
    }
}

/// Where the library lives: Documents/SysEx (`HARBOUR_SYSEX_DIR` overrides).
pub(super) fn sysex_dir() -> PathBuf {
    match std::env::var_os("HARBOUR_SYSEX_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => crate::launcher::fileops::user_dir(crate::launcher::fileops::UserDir::Documents).join("SysEx"),
    }
}

/// The F0 .. F7 messages in `b` (bytes outside one are dropped; an unfinished last one too).
pub(super) fn split_sysex(b: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut cur: Option<Vec<u8>> = None;
    for &x in b {
        match x {
            0xF0 => cur = Some(vec![x]),
            0xF7 => {
                if let Some(mut m) = cur.take() {
                    m.push(x);
                    out.push(m);
                }
            }
            _ => {
                if let Some(m) = cur.as_mut() {
                    m.push(x);
                }
            }
        }
    }
    out
}

/// The hex bytes `aseqdump` prints after "System exclusive".
pub(super) fn parse_sysex_line(line: &str) -> Option<Vec<u8>> {
    let rest = line.split("System exclusive").nth(1)?;
    let v: Vec<u8> = rest.split_whitespace().filter_map(|t| u8::from_str_radix(t, 16).ok()).collect();
    (!v.is_empty()).then_some(v)
}

/// Who made it, from the manufacturer id after F0 (one byte, or 00 and two more).
pub(super) fn maker(msg: &[u8]) -> Option<&'static str> {
    let id: u32 = match msg.get(1)? {
        0 => 0x10000 | (*msg.get(2)? as u32) << 8 | *msg.get(3)? as u32,
        &b => b as u32,
    };
    Some(match id {
        0x7E => "Universal (non-real time)",
        0x7F => "Universal (real time)",
        0x7D => "Non-commercial",
        0x01 => "Sequential",
        0x04 => "Moog",
        0x06 => "Lexicon",
        0x07 => "Kurzweil",
        0x0F => "Ensoniq",
        0x10 => "Oberheim",
        0x18 => "E-mu",
        0x40 => "Kawai",
        0x41 => "Roland",
        0x42 => "Korg",
        0x43 => "Yamaha",
        0x44 => "Casio",
        0x47 => "Akai",
        0x12029 => "Novation",
        0x12032 => "Behringer",
        0x12033 => "Clavia",
        0x1203C => "Elektron",
        0x1206B => "Arturia",
        0x12076 => "Teenage Engineering",
        0x12109 => "Native Instruments",
        _ => return None,
    })
}

/// The universal Identity Request, to every device.
pub(super) const IDENTITY_REQUEST: [u8; 6] = [0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7];

/// An Identity Reply in words: "Roland, family 0x0213, model 0x0001, version 1.0.0.0".
pub(super) fn identity(msg: &[u8]) -> Option<String> {
    if msg.len() < 15 || msg[0] != 0xF0 || msg[1] != 0x7E || msg[3] != 0x06 || msg[4] != 0x02 {
        return None;
    }
    let body = &msg[5..msg.len() - 1];
    let (mk, rest) = if body.first() == Some(&0) {
        (maker(&[0xF0, 0, *body.get(1)?, *body.get(2)?]), body.get(3..)?)
    } else {
        (maker(&[0xF0, body[0]]), &body[1..])
    };
    if rest.len() < 8 {
        return None;
    }
    let fam = rest[0] as u16 | (rest[1] as u16) << 7;
    let model = rest[2] as u16 | (rest[3] as u16) << 7;
    Some(format!("{}, family {:#06x}, model {:#06x}, version {}.{}.{}.{}", mk.unwrap_or("Unknown maker"), fam, model, rest[4], rest[5], rest[6], rest[7]))
}

fn load_sysex(dir: &Path) -> Vec<SyxFile> {
    let mut v: Vec<SyxFile> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("syx")))
                .filter_map(|p| {
                    let bytes = std::fs::read(&p).ok()?;
                    Some(SyxFile { name: p.file_name()?.to_string_lossy().into_owned(), path: p, bytes })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    v
}

fn mock_sysex() -> Vec<SyxFile> {
    let f = |name: &str, bytes: Vec<u8>| SyxFile { name: name.into(), path: PathBuf::from(name), bytes };
    let mut juno = vec![0xF0, 0x41, 0x30, 0x00];
    juno.extend((0..18).map(|i| (i * 7 % 128) as u8));
    juno.push(0xF7);
    let mut dx = vec![0xF0, 0x43, 0x00, 0x09, 0x20, 0x00];
    dx.extend((0..4096).map(|i| (i * 13 % 100) as u8));
    dx.push(0xF7);
    vec![
        f("DX7 bank E.PIANO.syx", dx),
        f("Identity request.syx", IDENTITY_REQUEST.to_vec()),
        f("Juno-106 strings.syx", juno),
    ]
}

/// A size in words: "6 bytes", "4.1 KB".
fn size(n: usize) -> String {
    if n < 1024 {
        format!("{n} B")
    } else {
        format!("{:.1} KB", n as f32 / 1024.0)
    }
}

// =================================================================== pages

impl Interceptor {
    /// Writable ports, once a visit (N looks again when it wraps).
    pub(super) fn play_dests_load(&mut self) {
        if self.play.dests_loaded {
            return;
        }
        self.play.dests_loaded = true;
        self.play.dests = if self.mock {
            vec![("20:0".into(), "Arturia KeyStep 32".into()), ("14:0".into(), "Midi Through".into()), ("128:0".into(), "rtpmidid: Network Export".into())]
        } else {
            seq::parse_aconnect_o(&run_capture("aconnect", &["-o"]).unwrap_or_default())
        };
        // A device plugged in later is listed first only if nothing was chosen.
        let want = self.play.out.as_ref().and_then(|o| o.dest.clone());
        self.play.dest_idx = want.and_then(|w| self.play.dests.iter().position(|d| d.0 == w)).unwrap_or(0);
    }

    /// The sender, opened and connected to the chosen port.
    fn play_out(&mut self) -> Option<&mut Out> {
        if self.play.out.is_none() {
            match if self.mock { Ok(Out::mock()) } else { Out::open() } {
                Ok(o) => self.play.out = Some(o),
                Err(e) => {
                    self.play.err = Some(e);
                    return None;
                }
            }
        }
        let want = self.play.dests.get(self.play.dest_idx).map(|d| d.0.clone());
        let out = self.play.out.as_mut()?;
        if let Some(w) = want {
            if out.dest.as_deref() != Some(&w) {
                if let Err(e) = out.connect(&w) {
                    self.play.err = Some(e);
                }
            }
        }
        self.play.out.as_mut()
    }

    pub(super) fn midi_send(&mut self, bytes: &[u8]) {
        if self.play.dests.is_empty() {
            self.play_dests_load();
        }
        let r = match self.play_out() {
            Some(o) => o.send(bytes),
            None => return,
        };
        match r {
            Ok(()) => {
                self.play.err = None;
                if self.play.log.len() == 3 {
                    self.play.log.pop_front();
                }
                self.play.log.push_back(describe(bytes));
            }
            Err(e) => self.play.err = Some(e),
        }
    }

    pub(super) fn play_next_dest(&mut self) {
        self.play_dests_load();
        let n = self.play.dests.len();
        if n == 0 {
            self.play.dests_loaded = false;
            return;
        }
        self.play_all_off();
        self.play.dest_idx = (self.play.dest_idx + 1) % n;
        if self.play.dest_idx == 0 {
            // Back at the start: look for ports plugged in meanwhile.
            self.play.dests_loaded = false;
            self.play_dests_load();
        }
    }

    /// Every held note off, and "all notes off" on the channel.
    pub(super) fn play_all_off(&mut self) {
        let ch = self.play.ch;
        let held: Vec<u8> = self.play.sounding().collect();
        for n in held {
            self.midi_send(&[0x80 | ch, n, 0]);
        }
        self.play.held.clear();
        if self.play.out.is_some() {
            self.midi_send(&[0xB0 | ch, 123, 0]);
        }
    }

    /// One step of the chosen row's value (`d` = -1 / +1, x10 with Shift); controls send at once.
    fn play_change(&mut self, d: i32) {
        let pv = &mut self.play;
        let step = |v: i32, lo: i32, hi: i32| (v + d).clamp(lo, hi);
        match pv.row {
            0 => {
                if d > 0 {
                    self.play_next_dest();
                } else {
                    self.play_dests_load();
                    let n = self.play.dests.len().max(1);
                    self.play_all_off();
                    self.play.dest_idx = (self.play.dest_idx + n - 1) % n;
                }
            }
            1 => {
                let held = !pv.held.is_empty();
                if held {
                    self.play_all_off();
                }
                self.play.ch = step(self.play.ch as i32, 0, 15) as u8;
            }
            2 => {
                if !pv.held.is_empty() {
                    self.play_all_off();
                }
                self.play.octave = step(self.play.octave, -1, 8);
            }
            3 => pv.vel = step(pv.vel as i32, 1, 127) as u8,
            4 => {
                pv.program = step(pv.program as i32, 0, 127) as u8;
                let m = [0xC0 | pv.ch, pv.program];
                self.midi_send(&m);
            }
            5 => pv.cc = step(pv.cc as i32, 0, 127) as u8,
            6 => {
                pv.cc_val = step(pv.cc_val as i32, 0, 127) as u8;
                let m = [0xB0 | pv.ch, pv.cc, pv.cc_val];
                self.midi_send(&m);
            }
            _ => {
                pv.bend = (pv.bend + d * 512).clamp(-8192, 8191);
                let m = bend_bytes(pv.ch, pv.bend);
                self.midi_send(&m);
            }
        }
    }

    /// The Play page's keys. true when the key was its.
    pub(super) fn play_key(&mut self, key: Keycode, mods: Mod, repeat: bool) -> bool {
        let shift = mods.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        if self.play.keys {
            match key {
                Keycode::Escape | Keycode::Return | Keycode::KpEnter => {
                    self.play_all_off();
                    self.play.keys = false;
                }
                // (No letter is free here: they are notes. The Octave and Velocity rows change them
                // too; these are for a keyboard with symbols.)
                Keycode::Minus => self.play.octave = (self.play.octave - 1).max(-1),
                Keycode::Equals => self.play.octave = (self.play.octave + 1).min(8),
                Keycode::LeftBracket => self.play.vel = self.play.vel.saturating_sub(10).max(1),
                Keycode::RightBracket => self.play.vel = (self.play.vel + 10).min(127),
                Keycode::Backspace | Keycode::Delete => self.play_all_off(),
                // Tab and the menu still work; everything else that is not a note is ignored.
                Keycode::Tab => return false,
                k => {
                    if repeat {
                        return true;
                    }
                    if let Some(n) = key_note(k, 12 * (self.play.octave + 1)) {
                        if !self.play.held.iter().any(|h| h.0 == k) {
                            let (ch, vel) = (self.play.ch, self.play.vel);
                            self.midi_send(&[0x90 | ch, n, vel]);
                            self.play.held.push((k, n));
                        }
                    }
                }
            }
            return true;
        }
        match arrow_alias(key) {
            Keycode::Return | Keycode::KpEnter => {
                self.play_dests_load();
                self.play.keys = true;
            }
            Keycode::Up => self.play.row = (self.play.row + PLAY_ROWS.len() - 1) % PLAY_ROWS.len(),
            Keycode::Down => self.play.row = (self.play.row + 1) % PLAY_ROWS.len(),
            // J / K: less / more (letters only: symbols need SYM on the Cardputer). Held, the
            // steps grow; Shift: ten at a time.
            k @ (Keycode::J | Keycode::K | Keycode::Minus | Keycode::KpMinus | Keycode::Equals | Keycode::KpPlus) => {
                self.play.held_n = if repeat { self.play.held_n + 1 } else { 0 };
                let sign = if matches!(k, Keycode::J | Keycode::Minus | Keycode::KpMinus) { -1 } else { 1 };
                let mag = if shift { 10 } else { hold_step(self.play.held_n) };
                self.play_change(sign * mag);
            }
            Keycode::N => self.play_next_dest(),
            Keycode::Backspace | Keycode::Delete => self.play_all_off(),
            _ => return false,
        }
        true
    }

    /// A key let go: its note ends.
    pub(super) fn play_key_up(&mut self, key: Keycode) {
        if let Some(i) = self.play.held.iter().position(|h| h.0 == key) {
            let (_, n) = self.play.held.remove(i);
            let ch = self.play.ch;
            self.midi_send(&[0x80 | ch, n, 0]);
        }
    }

    pub(super) fn draw_play(&mut self, c: &mut Canvas, ctx: &Ctx, p: &Pal) {
        let pv = &self.play;
        let bend = if pv.bend == 0 { "0".to_string() } else { format!("{:+}", pv.bend) };
        let vals = [
            pv.dest_name(),
            format!("{}", pv.ch + 1),
            note_name((12 * (pv.octave + 1)).clamp(0, 127) as u8),
            format!("{}", pv.vel),
            format!("{}", pv.program as u32 + 1),
            format!("CC {}", pv.cc),
            format!("{}", pv.cc_val),
            bend,
        ];
        // The label column is as wide as the longest label (Japanese ones are wider).
        let lw = (PLAY_ROWS.iter().map(|k| ctx.fs.measure_text(&i18n::tr_s(k))).max().unwrap_or(0) + 10).clamp(54, 84);
        // More rows than fit on the small screen: the list follows the chosen row.
        let vis = body_rows().max(1) as usize;
        let first = if pv.keys { 0 } else { pv.row.saturating_sub(vis - 1) };
        for (i, (k, v)) in PLAY_ROWS.iter().zip(vals.iter()).enumerate().skip(first) {
            let n = (i - first) as i32;
            if n >= body_rows() {
                break;
            }
            let mut row = row_rect(n);
            row.set_width(ETH_COL_W as u32);
            let sel = !pv.keys && pv.row == i && !self.tabs_focus();
            let (fg, faint) = if sel { (p.sel_fg, p.sel_fg) } else { (p.ink, p.faint) };
            if sel {
                ui::fill_rect(c, row, p.sel_bg);
            } else {
                zebra(c, p, row, i);
            }
            ctx.fs.draw_text(c, row.x() + 4, row.y() + 1, &chrome::fit_text(ctx.fs, &i18n::tr_s(k), lw - 6), faint);
            let v = chrome::fit_text(ctx.fs, v, ETH_COL_W - lw - 4);
            right_text(c, ctx, row.right() - 4, row.y(), &v, fg);
        }
        // Value and bend as small bars under their numbers.
        for (i, frac, centred) in [(6usize, pv.cc_val as f32 / 127.0, false), (7, (pv.bend + 8192) as f32 / 16383.0, true)] {
            if i >= first && ((i - first) as i32) < body_rows() {
                let r = row_rect((i - first) as i32);
                let bar = Rect::new(r.x() + lw, r.y() + 6, (ETH_COL_W - lw - 40).clamp(16, 40) as u32, 4);
                let ink = if !pv.keys && pv.row == i { p.sel_fg } else { p.ink };
                ui::draw_rect(c, bar, ink);
                if centred {
                    let x = bar.x() + (frac * (bar.width() as f32 - 1.0)) as i32;
                    ui::fill_rect(c, Rect::new(bar.x() + bar.width() as i32 / 2, bar.y() - 1, 1, 6), ink);
                    ui::fill_rect(c, Rect::new(x - 1, bar.y(), 3, 4), ink);
                } else {
                    ui::fill_rect(c, Rect::new(bar.x(), bar.y(), (frac * bar.width() as f32) as u32, 4), ink);
                }
            }
        }
        vsep(c, p, LIST_X + lw, 0);

        // The right side: a two-octave piano from the lower row's C.
        let gx = LIST_X + ETH_COL_W + 8;
        let gw = LIST_X + list_w() - 2 - gx;
        let head = if pv.keys {
            format!("{} {}", i18n::tr_s("Playing"), note_name((12 * (pv.octave + 1)).clamp(0, 127) as u8))
        } else {
            i18n::tr_s("Return: play")
        };
        ctx.fs.draw_text(c, gx, BODY_Y + 1, &head, p.faint);
        if let Some(e) = &pv.err {
            let e = chrome::fit_text(ctx.fs, e, gw - ctx.fs.measure_text(&head) - 8);
            right_text(c, ctx, gx + gw, BODY_Y, &e, p.faint);
        }
        let base = (12 * (pv.octave + 1)).clamp(0, 127 - 24) as u8;
        let whites: Vec<u8> = (base..=base + 24).filter(|n| !is_black(*n)).collect();
        let kw = (gw / whites.len() as i32).max(6);
        let x0 = gx + (gw - kw * whites.len() as i32) / 2;
        let ky = BODY_Y + ROW + 2;
        let kh = ROW * 3 - 2;
        let on = |n: u8| pv.sounding().any(|s| s == n);
        let heard = |n: u8| self.midi.held[n as usize & 127] > 0;
        for (i, &n) in whites.iter().enumerate() {
            let r = Rect::new(x0 + i as i32 * kw, ky, (kw + 1) as u32, kh as u32);
            ui::fill_rect(c, r, p.paper);
            if on(n) {
                ui::fill_rect(c, r, p.ink);
            } else if heard(n) {
                dither::fill(c, Rect::new(r.x() + 1, r.y() + 1, r.width() - 2, r.height() - 2), p.ink, Pattern::Half);
            }
            ui::draw_rect(c, r, p.ink);
        }
        let bw = (kw * 2 / 3).max(3);
        let mut wi = 0;
        for n in base..=base + 24 {
            if is_black(n) {
                let x = x0 + wi * kw - bw / 2;
                let r = Rect::new(x, ky, bw as u32, (kh * 3 / 5) as u32);
                ui::fill_rect(c, r, p.ink);
                if on(n) || heard(n) {
                    ui::fill_rect(c, Rect::new(r.x() + 1, r.y() + 1, r.width() - 2, r.height() - 2), p.paper);
                    if on(n) {
                        dither::fill(c, Rect::new(r.x() + 1, r.y() + 1, r.width() - 2, r.height() - 2), p.ink, Pattern::Quarter);
                    }
                }
            } else {
                wi += 1;
            }
        }
        // The keys that play the two Cs.
        if pv.keys {
            for (i, l) in [(0usize, "Z"), (7, "Q")] {
                let x = x0 + i as i32 * kw + 2;
                let col = if on(whites[i]) { p.paper } else { p.faint };
                ctx.fs.draw_text(c, x, ky + kh - 13, l, col);
            }
        }
        // What was sent last.
        for (i, l) in pv.log.iter().rev().enumerate() {
            let y = BODY_Y + ROW * (4 + i as i32) + 1;
            if BODY_Y + ROW * (5 + i as i32) > body_end() {
                break;
            }
            let t = chrome::fit_text(ctx.fs, l, gw);
            ctx.fs.draw_text(c, gx, y, &t, if i == 0 { p.ink } else { p.faint });
        }
    }

    // ------------------------------------------------------------- SysEx page

    pub(super) fn sysex_load(&mut self) {
        if self.sysex.loaded {
            return;
        }
        self.sysex.loaded = true;
        self.sysex.files = if self.mock { mock_sysex() } else { load_sysex(&sysex_dir()) };
    }

    pub(super) fn sysex_send_selected(&mut self) {
        let Some(f) = self.sysex.files.get(self.cur[PAGE_SYSEX]).cloned() else { return };
        let msgs = f.messages();
        if msgs.is_empty() {
            self.sysex.note = Some(format!("{}: {}", f.name, i18n::tr_s("no SysEx in it")));
            return;
        }
        self.play_dests_load();
        self.sysex.note = Some(format!("{} {} -> {}", i18n::tr_s("Sending"), f.name, self.play.dest_name()));
        self.sysex.queue.extend(msgs);
    }

    pub(super) fn sysex_identity(&mut self) {
        self.sysex.note = Some(i18n::tr_s("Asked who is there..."));
        self.midi_send(&IDENTITY_REQUEST);
    }

    pub(super) fn sysex_toggle_record(&mut self) {
        self.sysex.recording = !self.sysex.recording;
        self.sysex.note = Some(i18n::tr_s(if self.sysex.recording { "Recording: waiting for SysEx" } else { "Recording stopped" }));
    }

    /// A piece of incoming SysEx (from aseqdump): whole messages are kept, recorded or read.
    pub(super) fn sysex_in(&mut self, src: &str, chunk: &[u8]) {
        if chunk.first() == Some(&0xF0) {
            self.sysex.partial.clear();
        }
        self.sysex.partial.extend_from_slice(chunk);
        if self.sysex.partial.last() != Some(&0xF7) {
            return;
        }
        let msg = std::mem::take(&mut self.sysex.partial);
        self.sysex.received += 1;
        if let Some(who) = identity(&msg) {
            self.sysex.note = Some(format!("{src}: {who}"));
        } else {
            self.sysex.note = Some(format!("{src}: {} ({})", maker(&msg).unwrap_or("SysEx"), size(msg.len())));
        }
        if self.sysex.recording && !self.mock {
            let dir = sysex_dir();
            let name = format!("sysex-{}-{}.syx", chrono::Local::now().format("%Y%m%d-%H%M%S"), self.sysex.received);
            match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join(&name), &msg)) {
                Ok(()) => {
                    self.sysex.note = Some(format!("{} {name}", i18n::tr_s("Saved:")));
                    self.sysex.loaded = false;
                    self.sysex_load();
                }
                Err(e) => self.sysex.note = Some(e.to_string()),
            }
        }
    }

    /// One queued message a tick.
    pub(super) fn sysex_tick(&mut self) -> bool {
        let Some(m) = self.sysex.queue.pop_front() else { return false };
        self.midi_send(&m);
        if self.sysex.queue.is_empty() {
            if let Some(n) = self.sysex.note.take() {
                self.sysex.note = Some(n.replacen(&i18n::tr_s("Sending"), &i18n::tr_s("Sent"), 1));
            }
        }
        true
    }

    pub(super) fn sysex_key(&mut self, key: Keycode) -> bool {
        match arrow_alias(key) {
            Keycode::Return | Keycode::KpEnter => self.sysex_send_selected(),
            Keycode::L => self.sysex_toggle_record(),
            Keycode::I => self.sysex_identity(),
            Keycode::N => {
                self.play_next_dest();
                self.sysex.note = Some(format!("{} {}", i18n::tr_s("To"), self.play.dest_name()));
            }
            Keycode::R => {
                self.sysex.loaded = false;
                self.sysex_load();
            }
            _ => return false,
        }
        true
    }

    pub(super) fn draw_sysex(&mut self, c: &mut Canvas, ctx: &Ctx, p: &Pal) {
        self.sysex_load();
        let rows = (body_rows() - 1).max(1) as usize;
        let first = self.scroll[PAGE_SYSEX];
        let cur = self.cur[PAGE_SYSEX];
        if self.sysex.files.is_empty() {
            empty_note(c, ctx, p, 0, "No SysEx files yet.", "L records what arrives; or put .syx files in Documents/SysEx.");
        }
        for (i, f) in self.sysex.files.iter().enumerate().skip(first).take(rows) {
            let n = (i - first) as i32;
            let row = row_rect(n);
            let sel = i == cur;
            let (fg, faint) = if sel { (p.sel_fg, p.sel_fg) } else { (p.ink, p.faint) };
            if sel {
                ui::fill_rect(c, row, p.sel_bg);
            } else {
                zebra(c, p, row, n as usize);
            }
            let msgs = f.messages();
            let who = msgs.first().and_then(|m| maker(m)).unwrap_or("-");
            let right = format!("{}  {}", who, size(f.bytes.len()));
            let rw = ctx.fs.measure_text(&right);
            right_text(c, ctx, row.right() - 4, row.y(), &right, faint);
            let name = chrome::fit_text(ctx.fs, f.name.trim_end_matches(".syx"), row.width() as i32 - rw - 16);
            ctx.fs.draw_text(c, row.x() + 4, row.y() + 1, &name, fg);
        }
        // The last row: where it goes, and what happened last.
        let last = row_rect(body_rows() - 1);
        ui::fill_rect(c, last, p.paper);
        ui::fill_rect(c, Rect::new(last.x(), last.y(), last.width(), 1), p.ink);
        let mark = if self.sysex.recording { "● " } else { "" };
        let text = match &self.sysex.note {
            Some(n) => format!("{mark}{n}"),
            None => format!("{mark}{} {}", i18n::tr_s("To"), self.play.dest_name()),
        };
        let t = chrome::fit_text(ctx.fs, &text, last.width() as i32 - 8);
        ctx.fs.draw_text(c, last.x() + 4, last.y() + 2, &t, p.ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_is_two_octaves_of_piano() {
        assert_eq!(key_note(Keycode::Z, 48), Some(48));
        assert_eq!(key_note(Keycode::S, 48), Some(49));
        assert_eq!(key_note(Keycode::M, 48), Some(59));
        assert_eq!(key_note(Keycode::Q, 48), Some(60));
        assert_eq!(key_note(Keycode::I, 48), Some(72));
        assert_eq!(key_note(Keycode::Comma, 48), Some(60), "the lower row runs on into the next octave");
        assert_eq!(key_note(Keycode::A, 48), None);
        assert_eq!(key_note(Keycode::P, 120), None, "above 127");
    }

    #[test]
    fn messages_in_words() {
        assert_eq!(describe(&[0x90, 60, 100]), "1: Note on C4 100");
        assert_eq!(describe(&[0x91, 60, 0]), "2: Note off C4");
        assert_eq!(describe(&[0xB0, 1, 64]), "1: CC 1 = 64");
        assert_eq!(describe(&[0xC9, 4]), "10: Program 5");
        assert_eq!(describe(&bend_bytes(0, 2048)), "1: Bend +2048");
        assert_eq!(bend_bytes(0, 0), [0xE0, 0, 64]);
        assert_eq!(bend_bytes(0, 99999), [0xE0, 0x7F, 0x7F]);
    }

    #[test]
    fn sysex_is_split_read_and_named() {
        let b = [0x00, 0xF0, 0x41, 0x10, 0xF7, 0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7, 0xF0, 0x43];
        let m = split_sysex(&b);
        assert_eq!(m.len(), 2);
        assert_eq!(maker(&m[0]), Some("Roland"));
        assert_eq!(m[1], IDENTITY_REQUEST);
        assert_eq!(parse_sysex_line("  20:0   System exclusive          F0 7E 7F 06 01 F7"), Some(IDENTITY_REQUEST.to_vec()));
        assert_eq!(parse_sysex_line("  20:0   Note on   0, note 60"), None);
        // A Roland identity reply: family 0x0213 (13 02), model 0x0003, version 1.0.0.0.
        let reply = [0xF0, 0x7E, 0x10, 0x06, 0x02, 0x41, 0x13, 0x04, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0xF7];
        assert_eq!(identity(&reply).as_deref(), Some("Roland, family 0x0213, model 0x0003, version 1.0.0.0"));
        assert_eq!(maker(&[0xF0, 0x00, 0x20, 0x6B]), Some("Arturia"));
    }

    #[test]
    fn playing_sends_note_on_and_off_with_the_key() {
        let mut a = Interceptor::with_side(true, Side::Midi);
        a.set_page(PAGE_PLAY);
        assert!(a.play_key(Keycode::Return, Mod::NOMOD, false));
        assert!(a.play.keys);
        a.play_key(Keycode::Q, Mod::NOMOD, false);
        a.play_key(Keycode::Q, Mod::NOMOD, true); // auto-repeat: no second note
        assert_eq!(a.play.held.len(), 1);
        a.play_key_up(Keycode::Q);
        let sent = &a.play.out.as_ref().unwrap().sent;
        assert_eq!(sent, &vec![vec![0x90, 60, 100], vec![0x80, 60, 0]]);
        // Esc stops playing; the rows send controllers.
        a.play_key(Keycode::Escape, Mod::NOMOD, false);
        assert!(!a.play.keys);
        a.play.row = 6;
        a.play_key(Keycode::K, Mod::NOMOD, false);
        assert_eq!(a.play.out.as_ref().unwrap().sent.last().unwrap(), &vec![0xB0, 1, 1]);
        a.play.row = 4;
        a.play_key(Keycode::K, Mod::NOMOD, false);
        assert_eq!(a.play.out.as_ref().unwrap().sent.last().unwrap(), &vec![0xC0, 1]);
        // Octave is a row too; a held J takes bigger steps.
        a.play.row = 2;
        a.play_key(Keycode::J, Mod::NOMOD, false);
        assert_eq!(a.play.octave, 2);
        a.play.row = 3;
        for _ in 0..20 {
            a.play_key(Keycode::J, Mod::NOMOD, true);
        }
        assert!(a.play.vel < 100 - 20, "held: faster than one a repeat ({})", a.play.vel);
    }

    #[test]
    fn a_library_file_is_sent_one_message_a_tick() {
        let mut a = Interceptor::with_side(true, Side::Midi);
        a.set_page(PAGE_SYSEX);
        a.sysex_load();
        a.cur[PAGE_SYSEX] = 1; // Identity request.syx
        a.sysex_send_selected();
        assert!(a.sysex_tick());
        assert!(!a.sysex_tick());
        assert_eq!(a.play.out.as_ref().unwrap().sent.last().unwrap(), &IDENTITY_REQUEST.to_vec());
        // An answer comes back in two pieces.
        a.sysex_in("20:0", &[0xF0, 0x7E, 0x10, 0x06, 0x02, 0x43, 0x00, 0x41]);
        a.sysex_in("20:0", &[0x44, 0x01, 0x01, 0x00, 0x00, 0x00, 0xF7]);
        assert!(a.sysex.note.as_deref().unwrap().contains("Yamaha"), "{:?}", a.sysex.note);
    }
}
