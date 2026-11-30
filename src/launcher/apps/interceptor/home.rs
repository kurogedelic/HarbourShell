//! The top screen of Interceptor, Devices and MIDI: the app's four tools in a row, a picture and a
//! name each. Return (or a double click) opens the chosen tool with its pages as tabs; Esc there
//! comes back here. The last row tells what the chosen tool holds, or why it is not available.

use super::*;

const BTN_W: i32 = 44;
const BTN_H: i32 = 36;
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
    pub(super) fn draw_home(&self, c: &mut Canvas, ctx: &Ctx, p: &Pal) {
        let groups = self.side.groups();
        for (i, g) in groups.iter().enumerate() {
            let (btn, label) = home_cell(i, groups.len());
            let sel = i == self.home_cur;
            let off = g.pages.is_empty();
            widgets::draw_icon_button(c, ctx.tm, btn, g.glyph, widgets::BtnState { pressed: sel, disabled: off, ..Default::default() });
            let name = chrome::fit_text(ctx.fs, &tool_name(self.side, g.name), label.width() as i32 - 6);
            let x = label.x() + (label.width() as i32 - ctx.fs.measure_text(&name)) / 2;
            widgets::draw_label_plate(c, ctx.fs, ctx.tm, label, x, &name, sel, if off { p.faint } else { p.ink });
        }
        let Some(g) = groups.get(self.home_cur) else { return };
        let note = if g.pages.is_empty() { i18n::tr_s(g.note) } else { g.labels.join(" / ") };
        let r = home_note_row();
        let note = chrome::fit_text(ctx.fs, &note, r.width() as i32);
        let x = r.x() + (r.width() as i32 - ctx.fs.measure_text(&note)) / 2;
        widgets::draw_row_text(c, ctx.fs, ctx.tm, r, x, &note, false, p.faint);
    }

    pub(super) fn home_key(&mut self, key: Keycode, mods: Mod) -> AppAction {
        let n = self.side.groups().len();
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
            Keycode::Space => self.paused = !self.paused,
            _ => {}
        }
        AppAction::None
    }

    /// A click chooses a tool, a double click opens it.
    pub(super) fn home_pointer(&mut self, ev: PointerEvent) -> AppAction {
        if let PointerEvent::Down { x, y, button: 0, clicks } = ev {
            let n = self.side.groups().len();
            if let Some(i) = (0..n).find(|&i| {
                let (btn, label) = home_cell(i, n);
                contains_pt(btn, x, y) || contains_pt(label, x, y)
            }) {
                self.home_cur = i;
                if clicks >= 2 {
                    self.open_group(i);
                }
            }
        }
        AppAction::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::{load_mplus_f12r, FontSystem};
    use crate::gfx::PixelFormat;
    use crate::system::mock::MockBackend;
    use crate::theme::{Theme, ThemeManager};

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
    fn a_click_chooses_and_a_double_click_opens() {
        let down = |x: i32, y: i32, clicks: u8| PointerEvent::Down { x, y, button: 0, clicks };
        let mut a = Interceptor::with_side(true, Side::Wireless);
        let (btn, label) = home_cell(2, 4);
        a.home_pointer(down(btn.x() + 4, btn.y() + 4, 1));
        assert_eq!((a.home_cur, a.group), (2, None));
        a.home_pointer(down(label.x() + 2, label.y() + 2, 2));
        assert_eq!((a.group, a.page), (Some(2), PAGE_OSC));
        // A tool that is not built only gets chosen.
        let mut a = Interceptor::with_side(true, Side::Wireless);
        let (btn, _) = home_cell(3, 4);
        a.home_pointer(down(btn.x() + 4, btn.y() + 4, 2));
        assert_eq!((a.home_cur, a.group), (3, None));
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
