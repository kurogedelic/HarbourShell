//! The top screen of Interceptor, Devices and MIDI: the app's four tools in a row, a picture and a
//! name each. Return (or a double click) opens the chosen tool with its pages as tabs; Esc there
//! comes back here. The last row tells what the chosen tool holds, or why it is not available.

use super::*;

const BTN_W: i32 = 36;
const BTN_H: i32 = 36;
/// The hand-drawn tool pictures (`assets/images/tools/*.png`) are this size, 6 px inside the button
/// (checked by the tests; a picture of another size is still drawn, centred and cut to the button).
#[cfg(test)]
const PICTURE: u32 = 24;
/// Picture, 4 px gap, name row.
const BLOCK_H: i32 = BTN_H + 4 + ROW;
/// The widest cell (four of them fill the 320 px screen).
const CELL_W_MAX: i32 = 76;

/// The last row: what the chosen tool holds.
pub(super) fn home_note_row() -> Rect {
    Rect::new(grid::MARGIN, body_end() - 4 - ROW, (grid::sw() - 2 * grid::MARGIN) as u32, ROW as u32)
}

/// Where tool `i` of `n` sits: (picture button, name row). The cells share the width, centred, and
/// the block is centred between the menu strip and the last row.
pub(super) fn home_cell(i: usize, n: usize) -> (Rect, Rect) {
    let cell_w = ((grid::sw() - 2 * grid::MARGIN) / n.max(1) as i32).min(CELL_W_MAX);
    let x0 = (grid::sw() - cell_w * n as i32) / 2 + cell_w * i as i32;
    let y0 = grid::BAR_H + (home_note_row().y() - grid::BAR_H - BLOCK_H) / 2;
    (Rect::new(x0 + (cell_w - BTN_W) / 2, y0, BTN_W as u32, BTN_H as u32), Rect::new(x0, y0 + BTN_H + 4, cell_w as u32, ROW as u32))
}

/// The asset key of a tool's hand-drawn picture: `assets/images/tools/<app>-<tool>.png`, for
/// example `tools/interceptor-network`. Without the file the built-in glyph is drawn.
pub fn picture_key(side: Side, name: &str) -> String {
    format!("tools/{}-{}", side.title().to_lowercase(), name.to_lowercase())
}

/// A tool's name in the current language. The table keys carry the app ("Interceptor: Capture")
/// because the same word means something else elsewhere (Camera's Capture, Music's Play).
pub(super) fn tool_name(side: Side, name: &str) -> String {
    let key = format!("{}: {}", side.title(), name);
    let t = i18n::tr_s(&key);
    if t == key {
        name.to_string()
    } else {
        t
    }
}

impl Interceptor {
    pub(super) fn draw_home(&self, c: &mut Canvas, assets: &AssetStore, ctx: &Ctx, p: &Pal) {
        let groups = self.side.groups();
        for (i, g) in groups.iter().enumerate() {
            let (btn, label) = home_cell(i, groups.len());
            let sel = i == self.home_cur;
            let off = g.pages.is_empty();
            let st = widgets::BtnState { pressed: sel, disabled: off, ..Default::default() };
            match assets.get(&picture_key(self.side, g.name)) {
                Some(img) => widgets::draw_image_button(c, ctx.tm, btn, img, st),
                None => widgets::draw_icon_button(c, ctx.tm, btn, g.glyph, st),
            }
            let name = chrome::fit_text(ctx.fs, &tool_name(self.side, g.name), label.width() as i32 - 6);
            let x = label.x() + (label.width() as i32 - ctx.fs.measure_text(&name)) / 2;
            widgets::draw_label_plate(c, ctx.fs, ctx.tm, label, x, &name, sel, if off { p.faint } else { p.ink });
        }
        let Some(g) = groups.get(self.home_cur) else { return };
        let running = self.running_pages(g);
        let note = if g.pages.is_empty() {
            i18n::tr_s(g.note)
        } else if running.is_empty() {
            g.labels.join(" / ")
        } else {
            // A run the user started keeps going here (it would lose its log if it stopped): say so.
            format!("{} {}", i18n::tr_s("Running:"), running.join(" / "))
        };
        let r = home_note_row();
        let note = chrome::fit_text(ctx.fs, &note, r.width() as i32);
        let x = r.x() + (r.width() as i32 - ctx.fs.measure_text(&note)) / 2;
        // The "Running:" row can be chosen (Down) and opened like a tool.
        let sel = self.home_running && !running.is_empty();
        widgets::draw_label_plate(c, ctx.fs, ctx.tm, r, x, &note, sel, if sel { p.ink } else { p.faint });
    }

    /// The first page of tool `g` with a run going (where the "Running:" row leads).
    pub(super) fn first_running_page(&self, g: usize) -> Option<usize> {
        let grp = self.side.groups().get(g)?;
        let label = *self.running_pages(grp).first()?;
        grp.labels.iter().position(|&l| l == label).map(|i| grp.pages[i])
    }

    /// Open the tab where the chosen tool's run goes on.
    fn open_running(&mut self) -> bool {
        match self.first_running_page(self.home_cur) {
            Some(pg) => {
                self.home_running = false;
                self.set_page(pg);
                true
            }
            None => false,
        }
    }

    /// Where the app was left (which tool, and each tool's tab), so it starts on that tool and
    /// each tool on its tab: `~/.config/harbour/<app>-place.txt`. Not under the mock.
    fn place_path(&self) -> Option<std::path::PathBuf> {
        if self.mock {
            return None;
        }
        Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(format!(".config/harbour/{}-place.txt", self.side.title().to_lowercase())))
    }

    pub(super) fn save_place(&self) {
        let Some(p) = self.place_path() else { return };
        // The tool open, or the one chosen on the top screen: the next start chooses it.
        let text = place_text(Some(self.group.unwrap_or(self.home_cur)), &self.group_page);
        if std::fs::read_to_string(&p).ok().as_deref() == Some(text.as_str()) {
            return;
        }
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, text);
    }

    pub(super) fn restore_place(&mut self) {
        let Some(text) = self.place_path().and_then(|p| std::fs::read_to_string(p).ok()) else { return };
        let (open, pages) = parse_place(&text, self.side.groups());
        for (g, pg) in pages.iter().enumerate() {
            if let Some(pg) = pg {
                self.group_page[g] = *pg;
            }
        }
        // The app always starts on its top screen (opening it must not walk into a page); the
        // tool left open is the one chosen, and Return opens it on the tab it was on.
        if let Some(g) = open.filter(|_| self.side.groups().len() > 1) {
            self.home_cur = g;
        }
    }

    /// The tab labels of `g`'s pages with a run the user started still going (Ping, Link log,
    /// sensor recording, LAN sweep or port scan). Nothing else works while the top screen is shown.
    pub(super) fn running_pages(&self, g: &Group) -> Vec<&'static str> {
        g.pages
            .iter()
            .zip(g.labels)
            .filter(|(&page, _)| match page {
                PAGE_PING => self.ping.running,
                PAGE_LINK => self.link.started,
                PAGE_SENSOR => self.sensor.running,
                PAGE_TONE => self.tone.playing,
                PAGE_LAN => self.lan.scanning || self.lan.pscan.running,
                _ => false,
            })
            .map(|(_, &l)| l)
            .collect()
    }

    pub(super) fn home_key(&mut self, key: Keycode, mods: Mod) -> AppAction {
        let n = self.side.groups().len();
        let k = arrow_alias(key);
        // Down goes to the "Running:" row of the chosen tool (when there is one), Up back.
        if self.home_running {
            match k {
                Keycode::Return => {
                    self.open_running();
                    return AppAction::None;
                }
                Keycode::Up | Keycode::Escape => {
                    self.home_running = false;
                    return AppAction::None;
                }
                Keycode::Down => return AppAction::None,
                _ => self.home_running = false,
            }
        } else if k == Keycode::Down && self.first_running_page(self.home_cur).is_some() {
            self.home_running = true;
            return AppAction::None;
        }
        // 1-4: open that tool at once (a tool that is not built is only chosen).
        if let Some(d) = digit(key).filter(|&d| d <= n) {
            self.home_cur = d - 1;
            self.open_group(d - 1);
            return AppAction::None;
        }
        match arrow_alias(key) {
            Keycode::Escape => return AppAction::Quit,
            Keycode::Return | Keycode::KpEnter => {
                self.open_group(self.home_cur);
            }
            Keycode::Left | Keycode::Up => self.home_cur = self.home_cur.saturating_sub(1),
            Keycode::Right | Keycode::Down => self.home_cur = (self.home_cur + 1).min(n - 1),
            Keycode::Tab if mods.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD) => self.home_cur = (self.home_cur + n - 1) % n,
            Keycode::Tab => self.home_cur = (self.home_cur + 1) % n,
            Keycode::Home => self.home_cur = 0,
            Keycode::End => self.home_cur = n - 1,
            _ => {}
        }
        AppAction::None
    }

    /// A click chooses a tool, a double click opens it.
    pub(super) fn home_pointer(&mut self, ev: PointerEvent) -> AppAction {
        if let PointerEvent::Down { x, y, button: 0, clicks } = ev {
            let n = self.side.groups().len();
            if contains_pt(home_note_row(), x, y) && self.first_running_page(self.home_cur).is_some() {
                self.home_running = true;
                self.open_running();
                return AppAction::None;
            }
            if let Some(i) = (0..n).find(|&i| {
                let (btn, label) = home_cell(i, n);
                contains_pt(btn, x, y) || contains_pt(label, x, y)
            }) {
                self.home_running = false;
                self.home_cur = i;
                if clicks >= 2 {
                    self.open_group(i);
                }
            }
        }
        AppAction::None
    }
}

/// The place file: `open=<tool or ->` and `pages=<page of each tool>`.
pub(super) fn place_text(open: Option<usize>, pages: &[usize; 4]) -> String {
    format!("open={}\npages={}\n", open.map_or("-".to_string(), |g| g.to_string()), pages.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(","))
}

/// Read a place file back; anything that does not fit the app's tools is left out.
pub(super) fn parse_place(text: &str, groups: &[Group]) -> (Option<usize>, [Option<usize>; 4]) {
    let mut open = None;
    let mut pages = [None; 4];
    for l in text.lines() {
        if let Some(v) = l.strip_prefix("open=") {
            open = v.trim().parse::<usize>().ok().filter(|&g| groups.get(g).is_some_and(|grp| !grp.pages.is_empty()));
        } else if let Some(v) = l.strip_prefix("pages=") {
            for (g, pg) in v.split(',').enumerate().take(4) {
                pages[g] = pg.trim().parse::<usize>().ok().filter(|pg| groups.get(g).is_some_and(|grp| grp.pages.contains(pg)));
            }
        }
    }
    (open, pages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::{load_mplus_f12r, FontSystem};
    use crate::gfx::{PixelFormat, Source};
    use crate::system::mock::MockBackend;
    use crate::theme::{Theme, ThemeManager};

    fn press(a: &mut Interceptor, key: Keycode) {
        let fs = FontSystem::new();
        let tm = ThemeManager::new(Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = MockBackend::new();
        let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
        a.key(key, Mod::NOMOD, false, &ctx);
    }

    const THEMES: [&str; 4] = ["theme-paper", "theme-black-invert", "theme-mobile", "theme-terminal"];

    #[test]
    fn the_top_screen_is_painted_and_shows_the_choice_in_every_theme() {
        let (w, h) = (320usize, 170usize);
        let mut canvas = Canvas::new(crate::gfx::Surface::new(w as u32, h as u32));
        let mut assets = AssetStore::new().unwrap();
        let mut fs = FontSystem::new();
        fs.load_font(load_mplus_f12r());
        let sys = MockBackend::new();
        grid::with_surface((w as i32, h as i32), || {
            for theme in THEMES {
                let tm = ThemeManager::new(Theme::load_from_yaml(&format!("assets/themes/{theme}.yaml")).unwrap());
                let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
                let sb = Color::from_rgb565(tm.get_color("select_bg").to_rgb565());
                for side in [Side::Wireless, Side::Hardware, Side::Midi] {
                    for cur in 0..4 {
                        let mut app = Interceptor::with_side(true, side);
                        app.home_cur = cur;
                        canvas.set_draw_color(Color::RGB(255, 0, 255));
                        canvas.clear();
                        app.draw(&mut canvas, &mut assets, &ctx);
                        let px = canvas.read_pixels(None, PixelFormat::Rgb24).unwrap();
                        let at = |x: i32, y: i32| {
                            let i = (y as usize * w + x as usize) * 3;
                            (px[i], px[i + 1], px[i + 2])
                        };
                        let who = format!("{theme} / {side:?} / {cur}");
                        let r = chrome::app_rect();
                        for y in r.y()..r.bottom() {
                            for x in r.x()..r.right() {
                                assert_ne!(at(x, y), (255, 0, 255), "{who}: unpainted at {x},{y}");
                            }
                        }
                        // Only the chosen tool's name sits on the selection plate.
                        for i in 0..4 {
                            let (_, label) = home_cell(i, 4);
                            let plate = (label.x()..label.right()).any(|x| at(x, label.y() + 1) == (sb.r, sb.g, sb.b));
                            assert_eq!(plate, i == cur, "{who}: plate under tool {i}");
                        }
                    }
                }
            }
        });
    }

    #[test]
    fn the_chosen_running_row_sits_on_the_selection_plate() {
        let (w, h) = (320usize, 170usize);
        let mut canvas = Canvas::new(crate::gfx::Surface::new(w as u32, h as u32));
        let mut assets = AssetStore::new().unwrap();
        let mut fs = FontSystem::new();
        fs.load_font(load_mplus_f12r());
        let sys = MockBackend::new();
        grid::with_surface((w as i32, h as i32), || {
            for theme in THEMES {
                let tm = ThemeManager::new(Theme::load_from_yaml(&format!("assets/themes/{theme}.yaml")).unwrap());
                let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
                let sb = Color::from_rgb565(tm.get_color("select_bg").to_rgb565());
                let r = home_note_row();
                for chosen in [false, true] {
                    let mut a = Interceptor::with_side(true, Side::Wireless);
                    a.ping.running = true;
                    a.home_running = chosen;
                    a.draw(&mut canvas, &mut assets, &ctx);
                    let px = canvas.read_pixels(Some(r), PixelFormat::Rgb24).unwrap();
                    let plate = px.chunks(3).any(|c| (c[0], c[1], c[2]) == (sb.r, sb.g, sb.b));
                    assert_eq!(plate, chosen, "{theme}: plate under the Running row");
                }
            }
        });
    }

    #[test]
    fn the_top_screen_names_the_runs_that_keep_going() {
        let mut a = Interceptor::with_side(true, Side::Wireless);
        let net = &a.side.groups()[0];
        assert!(a.running_pages(net).is_empty());
        a.ping.running = true;
        a.link.started = true;
        assert_eq!(a.running_pages(&a.side.groups()[0]), vec!["Ping", "Link"]);
        let mut d = Interceptor::with_side(true, Side::Hardware);
        d.sensor.running = true;
        assert_eq!(d.running_pages(&d.side.groups()[2]), vec!["Sensor"]);
        assert!(d.running_pages(&d.side.groups()[1]).is_empty());
    }

    #[test]
    fn the_running_row_leads_to_the_run() {
        let mut a = Interceptor::with_side(true, Side::Wireless);
        press(&mut a, Keycode::Down);
        assert!(!a.home_running, "nothing runs: Down only moves along the tools");
        a.home_cur = 0;
        a.ping.running = true;
        assert_eq!(a.hints().iter().find(|h| h.key == "Down").map(|h| h.does), Some("Go to what is running"));
        press(&mut a, Keycode::Down);
        assert!(a.home_running);
        assert_eq!(a.hints()[0].does, "Go to that tab");
        press(&mut a, Keycode::Up);
        assert!(!a.home_running && a.group.is_none());
        press(&mut a, Keycode::Down);
        press(&mut a, Keycode::Return);
        assert_eq!((a.group, a.page), (Some(0), PAGE_PING));
        // A click on the row does the same.
        a.go_home();
        let r = home_note_row();
        a.home_pointer(PointerEvent::Down { x: r.x() + r.width() as i32 / 2, y: r.y() + 4, button: 0, clicks: 1 });
        assert_eq!(a.page, PAGE_PING);
    }

    #[test]
    fn the_place_is_read_back_and_checked() {
        let groups = Side::Wireless.groups();
        let text = place_text(Some(1), &[PAGE_PING, PAGE_BLE, PAGE_OSC, 0]);
        assert_eq!(parse_place(&text, groups), (Some(1), [Some(PAGE_PING), Some(PAGE_BLE), Some(PAGE_OSC), None]));
        assert_eq!(parse_place("open=-\npages=99,x", groups), (None, [None; 4]));
        assert_eq!(parse_place("open=3", groups).0, Some(3), "Capture");
        assert_eq!(parse_place(&place_text(None, &[PAGE_BLE, 0, 0, 0]), groups).1[0], None, "a page of another tool");
    }

    #[test]
    fn every_tool_has_a_24_px_drawing() {
        let assets = AssetStore::new().unwrap();
        for side in [Side::Wireless, Side::Hardware, Side::Midi] {
            for g in side.groups() {
                let key = picture_key(side, g.name);
                let img = assets.get(&key).unwrap_or_else(|| panic!("assets/images/{key}.png is missing"));
                assert_eq!((img.width(), img.height()), (PICTURE, PICTURE), "{key}: draw it at {PICTURE} x {PICTURE}");
                let ink = (0..img.height() as i32).flat_map(|y| (0..img.width() as i32).map(move |x| (x, y))).filter(|&(x, y)| widgets::is_ink(img.rgba(x, y))).count();
                assert!(ink > 0, "{key} is blank");
            }
        }
    }

    /// No page draws into the footer's row: what is there is exactly the footer itself.
    #[test]
    fn every_page_leaves_the_footer_row_to_the_footer() {
        let (w, h) = (320usize, 170usize);
        let mut canvas = Canvas::new(crate::gfx::Surface::new(w as u32, h as u32));
        let mut assets = AssetStore::new().unwrap();
        let mut fs = FontSystem::new();
        fs.load_font(load_mplus_f12r());
        let sys = MockBackend::new();
        grid::with_surface((w as i32, h as i32), || {
            let tm = ThemeManager::new(Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
            let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
            let p = Pal {
                ink: tm.get_color("foreground"),
                paper: tm.get_color("widget_face_active"),
                faint: widgets::secondary_ink(&tm),
                alt: tm.get_color("surface_alt"),
                band: tm.get_color("line"),
                bg: tm.get_color("home_bg"),
                sel_bg: tm.get_color("select_bg"),
                sel_fg: tm.get_color("select_fg"),
            };
            let fr = super::super::hints::footer_rect();
            let grab = |canvas: &mut Canvas| canvas.read_pixels(Some(fr), PixelFormat::Rgb24).unwrap();
            for side in [Side::Wireless, Side::Hardware, Side::Midi] {
                for g in 0..side.groups().len() {
                    let pages: Vec<Option<usize>> = std::iter::once(None).chain(side.groups()[g].pages.iter().map(|&p| Some(p))).collect();
                    // Each page, plus its other views (Wi-Fi channels, OSC table, a LAN device).
                    let states: Vec<(Option<usize>, u8)> = pages.iter().flat_map(|&pg| [(pg, 0u8), (pg, 1)]).collect();
                    for (page, variant) in states {
                        let mut app = Interceptor::with_side(true, side);
                        if let Some(pg) = page {
                            app.open_group(g);
                            app.set_page(pg);
                            for _ in 0..3 {
                                app.tick(&ctx);
                            }
                            if variant == 1 {
                                match pg {
                                    PAGE_WIFI => app.wifi_chan = true,
                                    PAGE_OSC => app.osc.table_view = true,
                                    PAGE_LAN => {
                                        app.lan_accept(&ctx);
                                        app.tick(&ctx);
                                        app.lan.detail = !app.lan.devices.is_empty();
                                    }
                                    PAGE_BT | PAGE_BLE | PAGE_USB => {
                                        app.card_open();
                                    }
                                    _ => {}
                                }
                            }
                        }
                        canvas.set_draw_color(p.bg);
                        canvas.clear();
                        app.draw(&mut canvas, &mut assets, &ctx);
                        let whole = grab(&mut canvas);
                        canvas.set_draw_color(p.bg);
                        canvas.clear();
                        app.draw_footer(&mut canvas, &ctx, &p);
                        let footer_only = grab(&mut canvas);
                        let who = format!("{side:?} / {}", page.map_or("top screen", |pg| TABS[pg]));
                        assert!(whole == footer_only, "{who}: something else is drawn in the footer row");
                    }
                }
            }
        });
    }

    #[test]
    fn a_click_chooses_and_a_double_click_opens() {
        let down = |x: i32, y: i32, clicks: u8| PointerEvent::Down { x, y, button: 0, clicks };
        let mut a = Interceptor::with_side(true, Side::Wireless);
        let (btn, label) = home_cell(2, 4);
        a.home_pointer(down(btn.x() + 4, btn.y() + 4, 1));
        assert_eq!((a.home_cur, a.group), (2, None));
        a.home_pointer(down(label.x() + 2, label.y() + 2, 2));
        assert_eq!((a.group, a.page), (Some(2), PAGE_OSC));
        // The fourth tool opens the same way.
        let mut a = Interceptor::with_side(true, Side::Wireless);
        let (btn, _) = home_cell(3, 4);
        a.home_pointer(down(btn.x() + 4, btn.y() + 4, 2));
        assert_eq!((a.home_cur, a.group), (3, Some(3)));
        // Between the cells nothing happens.
        a.home_pointer(down(2, grid::BAR_H + 2, 1));
        assert_eq!(a.home_cur, 3);
        // The cells stay inside the screen and a wide window.
        for sw in [320, 640] {
            grid::with_surface((sw, 170), || {
                let (first, _) = home_cell(0, 4);
                let (_, last) = home_cell(3, 4);
                assert!(first.x() >= 0 && last.right() <= sw, "{sw}");
                assert!(home_cell(0, 4).1.bottom() <= home_note_row().y(), "{sw}");
            });
        }
    }
}
