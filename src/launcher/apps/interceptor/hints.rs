//! The keys of Interceptor, Devices and MIDI, in one table per page and state: the footer shows
//! the ones that matter right now, Help lists them all. A key that does nothing on a page is not in
//! its table (so neither the footer nor Help offers it).

use super::*;
use crate::launcher::keycap;

/// One key and what it does here. `key` is the Help spelling ("Return", "Up / Down", a letter);
/// the footer draws it as a key cap ([`keycap::label`]).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Hint {
    pub key: &'static str,
    pub does: &'static str,
    /// Shown in the footer (the page's own actions and the way out); the generic moves are Help only.
    pub footer: bool,
    /// A shorter text for the footer when `does` would push the hint out of the row.
    pub short: Option<&'static str>,
}

impl Hint {
    const fn short(mut self, s: &'static str) -> Self {
        self.short = Some(s);
        self
    }

    /// "Back to the tools" / "Back to the device" are "Back" in the footer.
    fn short_if_long(self) -> Self {
        if self.does.starts_with("Back ") {
            self.short("Back")
        } else {
            self
        }
    }
}

const fn f(key: &'static str, does: &'static str) -> Hint {
    Hint { key, does, footer: true, short: None }
}

const fn h(key: &'static str, does: &'static str) -> Hint {
    Hint { key, does, footer: false, short: None }
}

impl Interceptor {
    /// Every key of the current page and state, most important first. The footer keeps a prefix of
    /// the footer ones (and always the way out); Help shows them all.
    pub(super) fn hints(&self) -> Vec<Hint> {
        if self.group.is_none() {
            if self.home_running {
                return vec![f("Return", "Go to that tab"), f("Up", "Back to the tools").short("Back")];
            }
            let mut v = vec![f("Return", "Open the tool"), f("Left / Right", "Choose a tool")];
            if self.first_running_page(self.home_cur).is_some() {
                v.push(f("Down", "Go to what is running").short("Running"));
            }
            v.push(h("1-4", "Open that tool"));
            return v;
        }
        // On the tab strip: choose a tab, go in, or leave. The page's own keys wait until inside.
        if self.tabs_focus() {
            return vec![
                f("Return", "Go in"),
                f("Left / Right", "Choose a tab").short("Tabs"),
                h("Down", "Go in"),
                h("1-9", "Go to that tab"),
                f("Esc", self.esc_does()).short_if_long(),
            ];
        }
        // Typing: only the keys that end the line work, everything else is text.
        if self.page == PAGE_SER && self.ports.serial.is_open() {
            return vec![f("Return", "Send the line"), h("Backspace", "Delete a character"), f("Esc", "Back to the tools").short_if_long()];
        }
        if self.page == PAGE_LAN && self.lan.pscan.edit.is_some() {
            return vec![f("Return", "Use the range"), h("Backspace", "Delete a character"), f("Esc", "Cancel")];
        }
        if self.page == PAGE_LAN && self.lan.name_edit.is_some() {
            return vec![f("Return", "Use the name"), h("Backspace", "Delete a character"), f("Esc", "Cancel")];
        }
        if self.page == PAGE_PING && self.ping.edit.is_some() {
            return vec![f("Return", "Ping this address"), h("Backspace", "Delete a character"), f("Esc", "Cancel")];
        }
        if self.page == PAGE_PLAY && self.play.keys {
            return vec![f("Z-M Q-I", "Notes"), f("- / =", "Octave"), h("[ / ]", "Velocity"), h("Backspace", "All notes off"), f("Esc", "Stop playing")];
        }
        let mut v = Vec::new();
        if self.paused {
            v.push(f("Space", "Move the screen again").short("Unfreeze"));
        }
        // Finding: the find field is drawn in the footer; these are its keys.
        if self.find.is_some() {
            return vec![f("Return", "Keep this row"), h("Up / Down", "Next / previous match"), h("Backspace", "Delete a character"), f("Esc", "Cancel")];
        }
        // An open device card: its action, choosing among several, and the way back.
        if self.card_open && cards::has_cards(self.page) {
            let mut v: Vec<Hint> = self.card_hints().into_iter().map(|(k, d)| if k == "Return" { f(k, d) } else { f(k, d).short("Choose") }).collect();
            v.push(f("Esc", "Back"));
            return v;
        }
        // A page that needs a package does nothing else until it is there: offer the install only.
        if self.ports.missing_package(self.page).is_some() {
            v.push(f("Return", "Install the package"));
            v.push(f("Esc", self.esc_does()).short_if_long());
            return v;
        }
        v.extend(match self.page {
            PAGE_ETH => vec![f("N", "Next interface")],
            PAGE_OSC => vec![f("N", "Next port"), f("V", "Log / table")],
            PAGE_DEV => vec![f("Return", "Open / close a node")],
            PAGE_WIFI if self.card().is_some() && !self.wifi_chan => vec![f("Return", "Open the device"), f("R", "Scan again"), f("V", "List / channel load")],
            PAGE_WIFI => vec![f("R", "Scan again"), f("V", "List / channel load")],
            PAGE_BT | PAGE_BLE | PAGE_USB if self.card().is_some() => vec![f("Return", "Open the device")],
            PAGE_SENSOR => vec![
                f("L", if self.sensor.running { "Stop logging" } else { "Start logging" }),
                f("N", "Next sensor"),
                f("G", "Open the CSV in Graph"),
                h("Return", "Start / stop logging"),
            ],
            PAGE_LAN if !self.lan.accepted => vec![f("Return", "Accept and scan")],
            PAGE_LAN if self.lan.detail => vec![
                f("Return", lan::CARD_ACTS[self.lan.act.min(lan::CARD_ACTS.len() - 1)].label(self.lan.pscan.running)),
                f("Up / Down", "Choose an action").short("Choose"),
                f("P", "Ping this device"),
                f("N", "Next port set / type a range"),
            ],
            PAGE_LAN => vec![f("Return", "Open the device"), f("P", "Ping this device"), f("R", "Scan again")],
            PAGE_PING => vec![f("Return", if self.ping.running { "Stop" } else { "Start" }), f("N", "Next target"), f("T", "Type an address")],
            PAGE_GROVE => vec![f("Return", "5V on / off")],
            PAGE_SER => vec![f("Return", "Open the port"), f("N", "Next port"), f("V", "Text / hex")],
            PAGE_I2C if self.i2c_detail => {
                let mut v = Vec::new();
                if self.sensor_src_of_selected().is_some() {
                    v.push(f("L", "Start logging in Sensor").short("Log it"));
                }
                v.push(f("Esc", "Back"));
                return v;
            }
            PAGE_I2C => {
                let mut v = vec![];
                if !self.ports.i2c.found.is_empty() {
                    v.push(f("Return", "Show who it may be").short("Who"));
                }
                v.extend([f("R", "Scan again"), f("N", "Next bus")]);
                if self.sensor_src_of_selected().is_some() {
                    v.push(f("L", "Start logging in Sensor").short("Log it"));
                }
                v
            }
            PAGE_TONE => vec![
                f("Return", if self.tone.playing { "Stop" } else { "Play" }),
                f("J / K", "Change"),
                f("N", "Next wave"),
                f("E", if self.tone.sweep.is_some() { "Stop the sweep" } else { "Sweep" }),
                h("Shift+J / K", "Pitch an octave down / up"),
                h("A", "Back to A4 (440 Hz)"),
            ],
            PAGE_INPUT => vec![f("V", "Waveform / spectrum"), f("N", "Next input"), h("Backspace", "Forget the loudest")],
            PAGE_TUNER => vec![f("J / K", "A4 reference"), f("N", "Next input"), h("A", "A4 back to 440 Hz")],
            PAGE_PLAY => vec![
                f("Return", "Play with the keys").short("Keys"),
                f("J / K", "Change"),
                f("N", "Next destination"),
                h("Backspace", "All notes off"),
            ],
            PAGE_SYSEX => vec![
                f("Return", "Send this file").short("Send"),
                f("L", if self.sysex.recording { "Stop logging SysEx" } else { "Start logging SysEx" }).short(if self.sysex.recording { "Stop" } else { "Record" }),
                f("I", "Ask who is there").short("Who"),
                f("N", "Next destination"),
                h("R", "Look again"),
            ],
            PAGE_CARDS => vec![f("Return", "Listen to this input").short("Listen"), f("R", "Look again")],
            PAGE_CONNS if self.capture.detail => vec![f("P", "Ping this address").short("Ping"), f("Esc", "Back to the list").short("Back")],
            PAGE_CONNS => vec![f("Return", "Open the connection").short("Open"), f("P", "Ping this address").short("Ping"), f("T", "Type: TCP / UDP / all").short("Type")],
            PAGE_GPIO => vec![f("N", "Next chip")],
            PAGE_W1 => {
                let mut v = vec![f("R", "Read again")];
                if self.sensor_src_of_selected().is_some() {
                    v.push(f("L", "Start logging in Sensor").short("Log it"));
                }
                v
            }
            _ => vec![],
        });
        if !self.paused {
            v.push(h("Space", "Freeze the screen"));
        }
        if !matches!(self.page, PAGE_INPUT | PAGE_TUNER) {
            // Play's Up / Down choose a control row: the same words.
            v.push(h("Up / Down", "Choose a row"));
        }
        if self.tab_pages().len() > 1 {
            v.push(h("Tab", "Next tab"));
            v.push(h("1-9", "Go to that tab"));
        }
        if self.can_clear() {
            v.push(h("Backspace", "Clear the page"));
        }
        if self.table().is_some_and(|t| !t.rows.is_empty()) {
            v.push(h("/", "Find a row"));
            v.push(h("S", "Save the list as CSV"));
        }
        v.push(h("M", "Mask addresses"));
        // The footer says only "Back" (where to is in Help): the page's own keys need the room.
        v.push(f("Esc", self.esc_does()).short_if_long());
        v
    }

    /// What Esc does now (the last footer hint, never dropped).
    fn esc_does(&self) -> &'static str {
        match self.page {
            PAGE_LAN if self.lan.scanning || self.lan.pscan.running => "Stop",
            PAGE_LAN if self.lan.detail => "Back",
            _ if self.back_to.is_some_and(|pg| pg != self.page) => "Back to the device",
            _ if !self.tabs_focus() && self.tab_pages().len() > 1 => "Back to the tabs",
            _ if self.side.groups().len() > 1 => "Back to the tools",
            _ => "Back",
        }
    }
}

/// The footer: one row under the body, every page and the top screen.
pub(super) const FOOTER_H: i32 = ROW;

/// Settings > Display > "Key hints: Off" takes the footer's row away (the pages get it back).
/// The other choices keep it: these three apps always show their keys there.
pub(super) fn footer_off() -> bool {
    crate::launcher::keyhints::mode() == crate::launcher::keyhints::Mode::Off
}

/// The rows the footer takes now.
pub(super) fn footer_h() -> i32 {
    if footer_off() { 0 } else { FOOTER_H }
}

pub(super) fn footer_rect() -> Rect {
    Rect::new(LIST_X, body_end(), list_w().max(0) as u32 + grid::scroll_w() as u32 + 4, footer_h() as u32)
}

/// Pixels between a key cap and its text, and between two hints.
const CAP_GAP: i32 = 3;
const HINT_GAP: i32 = 8;

/// Width of one hint in the footer: the cap and what it does.
fn hint_w(fs: &crate::font::FontSystem, cap_text: &str, does: &str) -> i32 {
    keycap::width(cap_text) + CAP_GAP + fs.measure_text(does)
}

impl Interceptor {
    /// The footer's hints that fit, in order: the page's actions from the left, the way out (the
    /// last hint) on the right. Hints that do not fit are dropped from the end of the list first.
    pub(super) fn footer_hints(&self, fs: &crate::font::FontSystem) -> (Vec<(String, String)>, Option<(String, String)>) {
        let all: Vec<(String, String)> = self.hints().into_iter().filter(|h| h.footer).map(|h| (keycap::label(h.key), i18n::tr_s(h.short.unwrap_or(h.does)))).collect();
        let (left, last) = match all.split_last() {
            Some((l, rest)) if l.0 == "ESC" => (rest.to_vec(), Some(l.clone())),
            _ => (all.clone(), None),
        };
        let room = footer_rect().width() as i32;
        let mut used = last.as_ref().map_or(0, |(k, d)| hint_w(fs, k, d) + HINT_GAP);
        let mut keep = Vec::new();
        for (k, d) in left {
            let w = hint_w(fs, &k, &d);
            if used + w > room {
                break;
            }
            used += w + HINT_GAP;
            keep.push((k, d));
        }
        (keep, last)
    }

    pub(super) fn draw_footer(&self, c: &mut Canvas, ctx: &Ctx, p: &Pal) {
        // Off from the menu: nothing, except a find being typed, which goes over the page's
        // header row (its text has to be somewhere).
        let r = match (footer_off(), self.find.is_some()) {
            (false, _) => footer_rect(),
            (true, true) => {
                let h = row_rect(0);
                ui::fill_rect(c, h, p.bg);
                h
            }
            (true, false) => return,
        };
        if let Some(fd) = &self.find {
            // The find field: "/" as a key cap, what is typed, and a word when nothing matches.
            let ty = widgets::text_origin(r.y(), r.height() as i32);
            let cr = keycap::draw(c, r.x(), r, "/", p.ink, p.bg);
            let esc = keycap::label("Esc");
            let back = i18n::tr_s("Cancel");
            let ew = hint_w(ctx.fs, &esc, &back);
            let x = cr.right() + CAP_GAP;
            let miss = if fd.missed { format!("  {}", i18n::tr_s("no match")) } else { String::new() };
            let room = r.right() - ew - HINT_GAP - x;
            let shown = super::netpages::tail_fit(ctx.fs, &format!("{}_", fd.text), room - ctx.fs.measure_text(&miss));
            ctx.fs.draw_text(c, x, ty, &shown, p.ink);
            ctx.fs.draw_text(c, x + ctx.fs.measure_text(&shown), ty, &miss, p.faint);
            let ex = r.right() - ew;
            let er = keycap::draw(c, ex, r, &esc, p.ink, p.bg);
            ctx.fs.draw_text(c, er.right() + CAP_GAP, ty, &back, p.faint);
            return;
        }
        let (left, last) = self.footer_hints(ctx.fs);
        let ty = widgets::text_origin(r.y(), r.height() as i32);
        let one = |c: &mut Canvas, x: i32, k: &str, d: &str| {
            let cr = keycap::draw(c, x, r, k, p.ink, p.bg);
            ctx.fs.draw_text(c, cr.right() + CAP_GAP, ty, d, p.faint);
        };
        let mut x = r.x();
        for (k, d) in &left {
            one(c, x, k, d);
            x += hint_w(ctx.fs, k, d) + HINT_GAP;
        }
        if let Some((k, d)) = &last {
            one(c, r.right() - hint_w(ctx.fs, k, d), k, d);
        }
    }
}

