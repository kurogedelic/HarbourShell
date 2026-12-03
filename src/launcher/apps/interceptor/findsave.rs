//! Two things every list page does the same way:
//! * `/` finds: type, and the cursor goes to the first row holding the text (Up / Down: the
//!   previous / next one, Return keeps the row, Esc goes back to where it was).
//! * `S` saves what the page lists as a CSV file in the Documents folder (Files and Sheet open it).
//!
//! Both read the page through [`Interceptor::table`]: its rows in the order the cursor counts them.

use super::*;

/// The columns and rows of a page, in cursor order.
pub(super) struct Table {
    pub head: Vec<&'static str>,
    pub rows: Vec<Vec<String>>,
}

/// One CSV field: quoted when it holds a comma, a quote or a line break.
fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub(super) fn csv(t: &Table) -> String {
    let mut out = t.head.iter().map(|h| csv_field(h)).collect::<Vec<_>>().join(",") + "\n";
    for r in &t.rows {
        out += &(r.iter().map(|f| csv_field(f)).collect::<Vec<_>>().join(",") + "\n");
    }
    out
}

/// The first row at or after `from` (going round) that holds `q`, case left aside; `step` -1
/// searches backwards from `from`.
pub(super) fn find_row(t: &Table, q: &str, from: usize, step: isize) -> Option<usize> {
    let n = t.rows.len();
    if n == 0 || q.is_empty() {
        return None;
    }
    let q = q.to_lowercase();
    (0..n as isize).map(|k| (from as isize + k * step).rem_euclid(n as isize) as usize).find(|&i| t.rows[i].iter().any(|f| f.to_lowercase().contains(&q)))
}

/// A file name from the app and tab: `interceptor-lan-20261201-1710.csv`.
pub(super) fn file_name(app: &str, tab: &str, now: &chrono::DateTime<chrono::Local>) -> String {
    let slug = |s: &str| s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>();
    format!("{}-{}-{}.csv", slug(app), slug(tab), now.format("%Y%m%d-%H%M%S"))
}

/// The find being typed.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Find {
    pub text: String,
    /// The cursor before the find (Esc puts it back).
    pub from: usize,
    /// The last find found nothing.
    pub missed: bool,
}

impl Interceptor {
    /// The page's rows, as its cursor counts them (None: a page that lists nothing).
    pub(super) fn table(&self) -> Option<Table> {
        let yn = |b: bool| if b { "yes".to_string() } else { "no".to_string() };
        let t = match self.page {
            PAGE_LAN if self.lan.accepted && !self.lan.detail => Table {
                head: vec!["name", "address", "mac", "maker", "online", "new"],
                rows: self.lan.devices.iter().map(|d| vec![d.title(), d.ip.map_or(String::new(), |i| i.to_string()), d.mac.clone(), d.vendor(), yn(d.online), yn(d.new)]).collect(),
            },
            PAGE_WIFI if !self.wifi_chan => Table {
                head: vec!["ssid", "bssid", "channel", "signal", "security", "connected"],
                rows: self.ports.wifi.iter().map(|n| vec![n.ssid.clone(), n.bssid.clone(), n.chan.to_string(), n.signal.to_string(), n.security.clone(), yn(n.in_use)]).collect(),
            },
            PAGE_BT => Table {
                head: vec!["name", "address", "paired", "trusted", "connected"],
                rows: self.bt_devs.iter().map(|d| vec![d.name.clone(), d.addr.clone(), yn(d.paired), yn(d.trusted), yn(d.connected)]).collect(),
            },
            PAGE_BLE => Table {
                head: vec!["address", "name", "rssi", "maker", "data"],
                rows: self
                    .ble
                    .sorted()
                    .iter()
                    .map(|d| {
                        let maker = d.mfr_id.map(|id| company(id).map(|s| s.to_string()).unwrap_or_else(|| format!("{id:04X}"))).unwrap_or_default();
                        vec![d.addr.clone(), d.name.clone().unwrap_or_default(), d.rssi.map_or(String::new(), |r| r.to_string()), maker, hex_str(&d.mfr, 64)]
                    })
                    .collect(),
            },
            PAGE_USB => Table {
                head: vec!["port", "id", "maker", "product", "speed"],
                rows: self.usb_rows().iter().map(|(d, _)| vec![d.name.clone(), format!("{:04x}:{:04x}", d.vid, d.pid), d.manufacturer.clone().unwrap_or_default(), d.product.clone().unwrap_or_default(), d.speed_label()]).collect(),
            },
            PAGE_I2C if !self.i2c_detail => {
                let bus = self.ports.i2c.buses.get(self.ports.i2c.bus).cloned().unwrap_or_default();
                Table {
                    head: vec!["bus", "address", "may be", "kernel driver"],
                    rows: self
                        .ports
                        .i2c
                        .found
                        .iter()
                        .map(|(a, used)| vec![bus.clone(), format!("0x{a:02X}"), self.ports.i2c.kernel.get(a).cloned().or_else(|| i2cdb::summary(*a)).unwrap_or_default(), yn(*used)])
                        .collect(),
                }
            }
            PAGE_IR if self.log_page() => Table {
                head: vec!["code", "button", "remotes", "edges"],
                rows: self
                    .ir_log
                    .iter()
                    .map(|f| {
                        let n = f.name();
                        vec![f.decoded.clone(), n.as_ref().map_or(String::new(), |n| n.button.clone()), n.as_ref().map_or(String::new(), |n| n.remotes.clone()), f.edges.len().to_string()]
                    })
                    .collect(),
            },
            PAGE_OSC if !self.osc.table_view => Table {
                head: vec!["ms", "from", "address", "arguments"],
                rows: self.osc.log.iter().map(|l| vec![l.ms.to_string(), l.src.clone(), l.addr.clone(), l.args.clone()]).collect(),
            },
            PAGE_MIDI => Table {
                head: vec!["source", "channel", "kind", "detail"],
                rows: self.midi.log.iter().map(|(src, m)| vec![src.clone(), m.channel().map_or(String::new(), |c| (c + 1).to_string()), m.kind().to_string(), m.detail()]).collect(),
            },
            PAGE_CONNS if !self.capture.detail => Table {
                head: vec!["type", "state", "local", "local port", "peer", "peer port", "service", "program", "sent", "received", "systemd service"],
                rows: self
                    .capture
                    .shown()
                    .iter()
                    .map(|c| {
                        let s = &c.s;
                        let n = |v: Option<u64>| v.map_or(String::new(), |v| v.to_string());
                        vec![(if s.tcp { "tcp" } else { "udp" }).to_string(), s.state.clone(), s.local.clone(), s.lport.to_string(), s.peer.clone(), s.pport.to_string(), conn_service(s), s.prog.clone().unwrap_or_default(), n(s.sent), n(s.recv), s.unit.clone().unwrap_or_default()]
                    })
                    .collect(),
            },
            PAGE_OPEN => Table {
                head: vec!["type", "port", "service", "reach", "address", "program"],
                rows: self.capture.open.iter().map(|o| vec![(if o.tcp { "tcp" } else { "udp" }).to_string(), o.port.to_string(), service(o.port), o.reach.to_string(), o.local.clone(), o.prog.clone().unwrap_or_default()]).collect(),
            },
            PAGE_MIDI_PORTS => Table { head: vec!["port"], rows: self.midi.ports.iter().map(|p| vec![p.clone()]).collect() },
            PAGE_SER => Table { head: vec!["line"], rows: self.ports.serial.log.iter().map(|l| vec![l.render(self.ports.serial.hex)]).collect() },
            _ => return None,
        };
        Some(t)
    }

    /// `/`: start finding on a page with rows.
    pub(super) fn find_open(&mut self) -> bool {
        if self.table().map_or(true, |t| t.rows.is_empty()) {
            return false;
        }
        self.find = Some(Find { text: String::new(), from: self.cur[self.page], missed: false });
        true
    }

    /// Go to the row the find text is in, from `start` in `step`'s direction.
    fn find_go(&mut self, start: usize, step: isize) {
        let Some(f) = self.find.clone() else { return };
        let Some(t) = self.table() else { return };
        match find_row(&t, &f.text, start, step) {
            Some(i) => {
                self.select_row(i);
                if let Some(f) = self.find.as_mut() {
                    f.missed = false;
                }
            }
            None => {
                if let Some(f) = self.find.as_mut() {
                    f.missed = !f.text.is_empty();
                }
            }
        }
    }

    /// Typed characters of the find.
    pub(super) fn find_text(&mut self, text: &str) {
        let Some(f) = self.find.as_mut() else { return };
        f.text.extend(text.chars().filter(|c| !c.is_control()));
        let from = f.from;
        self.find_go(from, 1);
    }

    /// Keys while finding: every key that types is text, so the raw key is matched.
    pub(super) fn find_key(&mut self, key: Keycode) {
        let cur = self.cur[self.page];
        match key {
            Keycode::Return | Keycode::KpEnter => self.find = None,
            Keycode::Escape => {
                if let Some(f) = self.find.take() {
                    self.select_row(f.from);
                }
            }
            Keycode::Backspace => {
                if let Some(f) = self.find.as_mut() {
                    f.text.pop();
                }
                let from = self.find.as_ref().map_or(0, |f| f.from);
                self.find_go(from, 1);
            }
            Keycode::Down => self.find_go(cur + 1, 1),
            Keycode::Up => self.find_go(cur + self.table().map_or(0, |t| t.rows.len()).saturating_sub(1), -1),
            _ => {}
        }
    }

    /// `S`: the page's rows as a CSV in Documents; the toast says where (or why not).
    pub(super) fn save_page(&self, ctx: &Ctx) -> AppAction {
        let Some(t) = self.table().filter(|t| !t.rows.is_empty()) else {
            return AppAction::Toast(i18n::tr_s("Nothing to save on this page"));
        };
        let name = file_name(self.side.title(), TABS[self.page], &ctx.now);
        if self.mock {
            return AppAction::Toast(format!("{} {name}", i18n::tr_s("Saved (demo):")));
        }
        let dir = crate::launcher::fileops::user_dir(crate::launcher::fileops::UserDir::Documents);
        let path = dir.join(&name);
        match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, csv(&t))) {
            Ok(()) => AppAction::Toast(format!("{} Documents/{name}", i18n::tr_s("Saved:"))),
            Err(e) => AppAction::Toast(format!("{} {e}", i18n::tr_s("Could not save:"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(rows: &[&[&str]]) -> Table {
        Table { head: vec!["a", "b"], rows: rows.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect() }
    }

    #[test]
    fn csv_quotes_what_needs_it() {
        let x = t(&[&["plain", "a,b"], &["say \"hi\"", "two\nlines"]]);
        assert_eq!(csv(&x), "a,b\nplain,\"a,b\"\n\"say \"\"hi\"\"\",\"two\nlines\"\n");
    }

    #[test]
    fn find_goes_round_both_ways_and_ignores_case() {
        let x = t(&[&["router", "192.168.3.1"], &["kitchen-pi", "192.168.3.20"], &["Yuki-iPhone", ".31"], &["PS5", ".50"]]);
        assert_eq!(find_row(&x, "IPHONE", 0, 1), Some(2));
        assert_eq!(find_row(&x, "192.168", 2, 1), Some(0), "round to the top");
        assert_eq!(find_row(&x, "192.168", 0, -1), Some(0));
        assert_eq!(find_row(&x, "192.168", 3, -1), Some(1));
        assert_eq!(find_row(&x, "nothing", 0, 1), None);
        assert_eq!(find_row(&x, "", 0, 1), None);
    }

    #[test]
    fn the_file_name_says_app_tab_and_time() {
        use chrono::TimeZone;
        let now = chrono::Local.with_ymd_and_hms(2026, 12, 1, 17, 10, 5).unwrap();
        assert_eq!(file_name("Interceptor", "Wi-Fi", &now), "interceptor-wi-fi-20261201-171005.csv");
    }

    fn with_ctx<R>(f: impl FnOnce(&Ctx) -> R) -> R {
        let fs = crate::font::FontSystem::new();
        let tm = crate::theme::ThemeManager::new(crate::theme::Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = crate::system::mock::MockBackend::new();
        f(&Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() })
    }

    #[test]
    fn slash_finds_a_row_and_esc_goes_back() {
        with_ctx(|ctx| {
            let mut a = Interceptor::with_side(true, Side::Wireless);
            a.open_group(1);
            a.set_page(PAGE_WIFI);
            a.key(Keycode::Slash, Mod::NOMOD, false, ctx);
            assert!(a.find.is_some());
            assert_eq!(a.hints().iter().map(|h| h.key).collect::<Vec<_>>(), ["Return", "Up / Down", "Backspace", "Esc"]);
            // F and X are letters here, not Up / Down.
            a.key(Keycode::F, Mod::NOMOD, false, ctx);
            a.text("edu", ctx);
            let i = a.ports.wifi.iter().position(|n| n.ssid == "eduroam").unwrap();
            assert_eq!(a.cur[PAGE_WIFI], i);
            a.text("zzz", ctx);
            assert!(a.find.as_ref().unwrap().missed);
            a.key(Keycode::Escape, Mod::NOMOD, false, ctx);
            assert_eq!((a.find.is_none(), a.cur[PAGE_WIFI], a.group.is_some()), (true, 0, true));
            // Return keeps the row found.
            a.key(Keycode::Slash, Mod::NOMOD, false, ctx);
            a.text("harbour", ctx);
            let first = a.cur[PAGE_WIFI];
            a.key(Keycode::Down, Mod::NOMOD, false, ctx);
            assert_ne!(a.cur[PAGE_WIFI], first, "Down: the next match");
            a.key(Keycode::Return, Mod::NOMOD, false, ctx);
            assert!(a.find.is_none() && a.ports.wifi[a.cur[PAGE_WIFI]].ssid.contains("harbour"));
            // S in the mock says where it would go and writes nothing.
            assert!(matches!(a.key(Keycode::S, Mod::NOMOD, false, ctx), AppAction::Toast(m) if m.contains("interceptor-wi-fi-")));
            // A page without rows has neither.
            a.set_page(PAGE_IR);
            a.ir_log.clear();
            a.key(Keycode::Slash, Mod::NOMOD, false, ctx);
            assert!(a.find.is_none());
        });
    }
}
