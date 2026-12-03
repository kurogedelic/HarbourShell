//! Device cards of Wi-Fi, BT, BLE and USB (the LAN card is in `lan.rs`): Return on a row opens
//! what is known of it on the left and what can be done with it on the right, the same shape as
//! the LAN card. Up / Down choose an action, Return does it, Esc closes the card.

use super::*;

/// What a card can do. Each page offers the ones that make sense for its device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    /// Wi-Fi: the channel view, the network's channel among its neighbours.
    ChannelLoad,
    /// Wi-Fi: scan again.
    WifiScan,
    /// BT: connect / disconnect a paired device.
    BtConnect,
    /// USB: open the device's serial port on the Serial page.
    OpenSerial,
}

/// The text of an action (the BT one says what it will do).
pub(super) fn act_label(a: Act, connected: bool) -> &'static str {
    a.label(connected)
}

impl Act {
    fn label(self, connected: bool) -> &'static str {
        match self {
            Act::ChannelLoad => "Channel load",
            Act::WifiScan => "Scan again",
            Act::BtConnect if connected => "Disconnect",
            Act::BtConnect => "Connect",
            Act::OpenSerial => "Open in Serial",
        }
    }
}

/// One card: a title, a state on the right of the header, rows of facts, actions.
pub(super) struct Card {
    pub title: String,
    pub state: String,
    pub rows: Vec<(&'static str, String)>,
    pub acts: Vec<Act>,
    /// The BT device is connected (the BT action's label).
    pub connected: bool,
}

/// The pages that have cards (LAN has its own).
pub(super) fn has_cards(page: usize) -> bool {
    matches!(page, PAGE_WIFI | PAGE_BT | PAGE_BLE | PAGE_USB)
}

/// The tty a USB device brings (`/dev/ttyACM0`, `/dev/ttyUSB0`), found under its sysfs folder.
pub(super) fn usb_tty(root: &Path, name: &str) -> Option<String> {
    fn walk(dir: &Path, depth: usize) -> Option<String> {
        for e in std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok()) {
            let n = e.file_name().to_string_lossy().to_string();
            if (n.starts_with("ttyACM") || n.starts_with("ttyUSB")) && n.len() > 6 {
                return Some(format!("/dev/{n}"));
            }
            // Interfaces ("1-1:1.0") and their tty folders, not the parent hub's other devices.
            if depth > 0 && (n.contains(':') || n == "tty") && e.path().is_dir() {
                if let Some(t) = walk(&e.path(), depth - 1) {
                    return Some(t);
                }
            }
        }
        None
    }
    walk(&root.join(name), 3)
}

impl Interceptor {
    /// The card of the row under the cursor (None: no row there).
    pub(super) fn card(&self) -> Option<Card> {
        let i = self.cur[self.page];
        match self.page {
            PAGE_WIFI => {
                let n = self.ports.wifi.get(i)?;
                let band = if n.chan > 14 { "5 GHz" } else { "2.4 GHz" };
                Some(Card {
                    title: if n.ssid.is_empty() { i18n::tr_s("(hidden)") } else { n.ssid.clone() },
                    state: if n.in_use { i18n::tr_s("connected") } else { String::new() },
                    rows: vec![
                        ("Signal", format!("{}%", n.signal)),
                        ("Channel", format!("{}  {band}", n.chan)),
                        ("Security", n.security.clone()),
                        ("BSSID", if n.bssid.is_empty() { "-".into() } else { mask_addr(&n.bssid, self.mask) }),
                        ("Same channel", format!("{}", self.ports.wifi.iter().filter(|o| o.chan == n.chan).count().saturating_sub(1))),
                    ],
                    acts: vec![Act::ChannelLoad, Act::WifiScan],
                    connected: false,
                })
            }
            PAGE_BT => {
                let d = self.bt_devs.get(i)?;
                let yes = |b: bool| i18n::tr_s(if b { "yes" } else { "no" });
                Some(Card {
                    title: d.name.clone(),
                    state: i18n::tr_s(if d.connected { "connected" } else { "not connected" }),
                    rows: vec![
                        ("Address", mask_addr(&d.addr, self.mask)),
                        ("Kind", if d.icon.is_empty() { "-".into() } else { d.icon.clone() }),
                        ("Paired", yes(d.paired)),
                        ("Trusted", yes(d.trusted)),
                    ],
                    acts: vec![Act::BtConnect],
                    connected: d.connected,
                })
            }
            PAGE_BLE => {
                let d = *self.ble.sorted().get(i)?;
                let addr = mask_addr(&d.addr, self.mask);
                let maker = d.mfr_id.map(|id| company(id).map(|s| s.to_string()).unwrap_or_else(|| format!("{id:04X}"))).unwrap_or_else(|| "-".into());
                // The maker's data in full, over the rows the list has no room for.
                let hex = hex_str(&d.mfr, 64);
                let mut rows = vec![
                    ("Address", addr.clone()),
                    ("Signal", d.rssi.map_or("-".into(), |r| format!("{r} dBm"))),
                    ("Maker", maker),
                ];
                let words: Vec<&str> = hex.split(' ').filter(|w| !w.is_empty()).collect();
                for (k, chunk) in words.chunks(8).enumerate().take(3) {
                    rows.push((if k == 0 { "Data" } else { "" }, chunk.join(" ")));
                }
                Some(Card { title: d.name.clone().unwrap_or(addr), state: String::new(), rows, acts: vec![], connected: false })
            }
            PAGE_USB => {
                let (d, _) = self.usb_rows().get(i)?.clone();
                let tty = usb_tty(Path::new(&self.usb_root), &d.name);
                Some(Card {
                    title: if d.name.starts_with("usb") { i18n::tr_s(&format!("Root hub {}", d.name)) } else { d.label() },
                    state: d.speed_label(),
                    rows: vec![
                        ("ID", format!("{:04x}:{:04x}", d.vid, d.pid)),
                        ("Maker", d.manufacturer.clone().unwrap_or_else(|| "-".into())),
                        ("Product", d.product.clone().unwrap_or_else(|| "-".into())),
                        ("Port", d.name.clone()),
                        ("Bus / dev", format!("{} / {}", d.busnum, d.devnum)),
                        ("Serial", tty.clone().map_or("-".into(), |t| t.trim_start_matches("/dev/").to_string())),
                    ],
                    acts: if tty.is_some() { vec![Act::OpenSerial] } else { vec![] },
                    connected: false,
                })
            }
            _ => None,
        }
    }

    /// Return on a list row of a page with cards: open it.
    pub(super) fn card_open(&mut self) -> bool {
        if !has_cards(self.page) || self.card().is_none() || (self.page == PAGE_WIFI && self.wifi_chan) {
            return false;
        }
        self.card_open = true;
        self.card_act = 0;
        self.card_note = None;
        true
    }

    /// Keys while a card is open. Always handled (the list behind does not move).
    pub(super) fn card_key(&mut self, key: Keycode) -> AppAction {
        let n = self.card().map_or(0, |c| c.acts.len());
        match arrow_alias(key) {
            Keycode::Escape => {
                self.card_open = false;
                self.card_note = None;
            }
            Keycode::Up if n > 0 => self.card_act = (self.card_act + n - 1) % n,
            Keycode::Down if n > 0 => self.card_act = (self.card_act + 1) % n,
            Keycode::Return => self.card_do(),
            _ => {}
        }
        AppAction::None
    }

    /// The chosen action of the open card.
    pub(super) fn card_do(&mut self) {
        let Some(card) = self.card() else { return };
        let Some(&act) = card.acts.get(self.card_act) else { return };
        match act {
            Act::ChannelLoad => {
                self.card_open = false;
                self.wifi_chan = true;
            }
            Act::WifiScan => {
                self.card_open = false;
                self.last_page_started = None;
                self.worker = None;
            }
            Act::BtConnect => {
                let Some(d) = self.bt_devs.get(self.cur[PAGE_BT]).cloned() else { return };
                let verb = if d.connected { "disconnect" } else { "connect" };
                self.card_note = Some(if d.connected { "Disconnecting..." } else { "Connecting..." }.into());
                if !self.mock {
                    // bluetoothctl takes a few seconds; the BT page's own refresh shows the result.
                    std::thread::spawn(move || {
                        let _ = run_capture("bluetoothctl", &[verb, &d.addr]);
                    });
                } else if let Some(m) = self.bt_devs.get_mut(self.cur[PAGE_BT]) {
                    m.connected = !m.connected;
                }
            }
            Act::OpenSerial => {
                let Some((d, _)) = self.usb_rows().get(self.cur[PAGE_USB]).cloned() else { return };
                let Some(tty) = usb_tty(Path::new(&self.usb_root), &d.name) else { return };
                self.ports.serial.want_path = Some(tty);
                self.set_page(PAGE_SER);
                self.back_to = Some(PAGE_USB);
            }
        }
    }

    /// The card of the page in front, LAN card's shape: facts left, actions right.
    pub(super) fn draw_card(&mut self, c: &mut Canvas, ctx: &Ctx, p: &Pal) {
        let Some(card) = self.card() else {
            self.card_open = false;
            return;
        };
        let state = self.card_note.clone().unwrap_or(card.state.clone());
        header_band(c, ctx, p, 0, &card.title, &state);
        // Without actions the facts take the whole width.
        let act_x = if card.acts.is_empty() { LIST_X + list_w() } else { LIST_X + list_w() - CARD_ACTS_W };
        let info_w = act_x - LIST_X;
        let label_w = 64;
        for i in 0..(body_rows() - 1) as usize {
            let mut row = row_rect(1 + i as i32);
            row.set_width(info_w as u32);
            zebra(c, p, row, i);
            let Some((k, v)) = card.rows.get(i) else { continue };
            if !k.is_empty() {
                ctx.fs.draw_text(c, row.x() + 4, row.y() + 1, &i18n::tr_s(k), p.faint);
            }
            let v = chrome::fit_text(ctx.fs, v, info_w - label_w - 8);
            let w = ctx.fs.measure_text(&v);
            ctx.fs.draw_text(c, row.right() - 4 - w, row.y() + 1, &v, p.ink);
        }
        if card.acts.is_empty() {
            return;
        }
        vsep(c, p, act_x, 1);
        for (i, a) in card.acts.iter().enumerate() {
            let mut row = row_rect(1 + i as i32);
            row.set_x(act_x + 1);
            row.set_width((LIST_X + list_w() - act_x - 1).max(0) as u32);
            let (fg, _) = row_style(c, ctx, p, row, i, i == self.card_act);
            text_row(c, ctx, row.x() + 4, row.y(), row.width() as i32 - 8, a.label(card.connected), fg);
        }
    }

    /// A click on an action row of the open card does it; true when it hit one.
    pub(super) fn card_click(&mut self, x: i32, y: i32) -> bool {
        let n = self.card().map_or(0, |c| c.acts.len());
        let act_x = LIST_X + list_w() - CARD_ACTS_W;
        if n == 0 || x < act_x || x >= LIST_X + list_w() {
            return false;
        }
        let r = (y - BODY_Y) / ROW - 1;
        if r < 0 || r as usize >= n {
            return false;
        }
        self.card_act = r as usize;
        self.card_do();
        true
    }

    /// The footer / Help keys of an open card.
    pub(super) fn card_hints(&self) -> Vec<(&'static str, &'static str)> {
        let Some(card) = self.card() else { return vec![] };
        let mut v = Vec::new();
        if let Some(a) = card.acts.get(self.card_act) {
            v.push(("Return", a.label(card.connected)));
            if card.acts.len() > 1 {
                v.push(("Up / Down", "Choose an action"));
            }
        }
        v
    }
}

const CARD_ACTS_W: i32 = 112;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_usb_device_finds_its_tty() {
        let root = std::env::temp_dir().join(format!("harbour-usb-sysfs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("1-1/1-1:1.0/tty/ttyACM0")).unwrap();
        std::fs::create_dir_all(root.join("1-2/1-2:1.0/ttyUSB3")).unwrap();
        std::fs::create_dir_all(root.join("1-3/1-3:1.0/net")).unwrap();
        assert_eq!(usb_tty(&root, "1-1").as_deref(), Some("/dev/ttyACM0"));
        assert_eq!(usb_tty(&root, "1-2").as_deref(), Some("/dev/ttyUSB3"));
        assert_eq!(usb_tty(&root, "1-3"), None);
        let _ = std::fs::remove_dir_all(root);
    }

    fn with_ctx<R>(f: impl FnOnce(&Ctx) -> R) -> R {
        let fs = crate::font::FontSystem::new();
        let tm = crate::theme::ThemeManager::new(crate::theme::Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = crate::system::mock::MockBackend::new();
        f(&Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() })
    }

    #[test]
    fn cards_open_do_their_action_and_close() {
        with_ctx(|ctx| {
            // Wi-Fi: the channel view from the card.
            let mut a = Interceptor::with_side(true, Side::Wireless);
            a.open_group(1);
            a.set_page(PAGE_WIFI);
            a.key(Keycode::Return, Mod::NOMOD, false, ctx);
            assert!(a.card_open);
            assert_eq!(a.hints()[0].does, "Channel load");
            a.key(Keycode::Return, Mod::NOMOD, false, ctx);
            assert!(!a.card_open && a.wifi_chan);
            // BT: connect / disconnect (the mock flips it).
            a.wifi_chan = false;
            a.set_page(PAGE_BT);
            let was = a.bt_devs[0].connected;
            a.key(Keycode::Return, Mod::NOMOD, false, ctx);
            a.key(Keycode::Return, Mod::NOMOD, false, ctx);
            assert_eq!(a.bt_devs[0].connected, !was);
            // Esc closes the card, the next Esc leaves as usual.
            a.key(Keycode::Escape, Mod::NOMOD, false, ctx);
            assert!(!a.card_open && a.group.is_some());
            // BLE: facts only; Return keeps the card, Esc closes it.
            a.set_page(PAGE_BLE);
            a.key(Keycode::Return, Mod::NOMOD, false, ctx);
            assert!(a.card_open);
            assert!(a.card().unwrap().acts.is_empty());
            assert_eq!(a.hints().iter().map(|h| h.key).collect::<Vec<_>>(), ["Esc"]);
            a.key(Keycode::Down, Mod::NOMOD, false, ctx);
            a.key(Keycode::Escape, Mod::NOMOD, false, ctx);
            assert!(!a.card_open);
            // Leaving the page closes the card.
            a.key(Keycode::Return, Mod::NOMOD, false, ctx);
            a.set_page(PAGE_WIFI);
            assert!(!a.card_open);
        });
    }
}
