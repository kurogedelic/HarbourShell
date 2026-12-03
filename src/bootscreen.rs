//! Harbour's loading screen: the "Harbour" wordmark, a progress bar, a line saying what is loading,
//! and the version and device at the bottom (320 x 170), in the current theme's colours.
//!
//! Harbour shows it on the Cardputer's panel from the moment its display is open until the first
//! home frame, filling the bar as it finishes its real loading steps (fonts, apps, keyboard,
//! dictionary). The picture is rendered once into a [`BootPack`]: the background (wordmark, empty
//! bar, version) and one strip per stage line, kept as colour roles so any theme can colour it.
//! A frame is the background with the bar filled to a fraction and one stage line.

use crate::font::FontSystem;
use crate::gfx::{Canvas, Color, Rect, Surface};

pub const W: usize = 320;
pub const H: usize = 170;
/// How far the wordmark (assets/images/splash.png, drawn for the middle of the screen) is moved up
/// to leave room for the bar under it.
pub const MARK_DY: i32 = -8;
/// The bar: a 1 px frame, filled from the left.
pub const BAR: (i32, i32, u32, u32) = (100, 100, 120, 9);
/// Where the stage line is drawn (centred in this band).
pub const LABEL: (i32, i32, u32, u32) = (40, 113, 240, 14);
/// The version and device lines (unchanged from the first boot picture).
pub const VERSION_Y: i32 = 136;
pub const DEVICE_Y: i32 = 150;

/// What is loading, in the order Harbour does it; the index is the strip's index in a pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Fonts = 0,
    Apps = 1,
    Input = 2,
    Dictionary = 3,
}

impl Stage {
    pub const ALL: [Stage; 4] = [Stage::Fonts, Stage::Apps, Stage::Input, Stage::Dictionary];

    pub fn label(self) -> &'static str {
        match self {
            Stage::Fonts => "Loading fonts",
            Stage::Apps => "Loading apps",
            Stage::Input => "Starting the keyboard",
            Stage::Dictionary => "Loading the dictionary",
        }
    }
}

/// The theme colours the boot screen uses.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub bg: Color,
    pub fg: Color,
    pub muted: Color,
}

/// The parts of the picture that do not move: wordmark (`mark`: RGBA, `mw` x `mh`, every opaque
/// pixel in the ink colour, moved up by `MARK_DY`), version and device lines and the empty bar.
pub fn draw_base(c: &mut Canvas, fs: &FontSystem, colors: Colors, mark: Option<(&[u8], usize, usize)>, version: &str) {
    c.set_draw_color(colors.bg);
    c.clear();
    c.set_draw_color(colors.fg);
    if let Some((px, mw, mh)) = mark {
        let dy = MARK_DY;
        for y in 0..mh {
            for x in 0..mw {
                if px[(y * mw + x) * 4 + 3] > 127 {
                    let _ = c.fill_rect(Rect::new(x as i32, y as i32 + dy, 1, 1));
                }
            }
        }
    }
    let device = "for M5Stack Cardputer Zero";
    for (text, y, col) in [(version, VERSION_Y, colors.muted), (device, DEVICE_Y, colors.fg)] {
        let tw = fs.measure_display_text(text);
        fs.draw_display_text(c, (W as i32 - tw) / 2, y, text, col);
    }
    c.set_draw_color(colors.fg);
    let (x, y, w, h) = BAR;
    let _ = c.draw_rect(Rect::new(x, y, w, h));
}

/// The background and the stage strips, ready to be put together into frames. They are kept as
/// colour roles (background, ink, muted), not colours: the boot screen has only those three, so one
/// pack serves every theme and the picture follows the theme Harbour is set to.
#[derive(Clone, Debug, PartialEq)]
pub struct BootPack {
    /// One role per pixel (`ROLE_*`), `W` x `H`.
    pub base: Vec<u8>,
    /// One strip (`LABEL` sized, roles) per [`Stage`], in `Stage::ALL` order.
    pub labels: Vec<Vec<u8>>,
    /// RGB565 for each role.
    pub palette: [u16; 3],
}

pub const ROLE_BG: u8 = 0;
pub const ROLE_FG: u8 = 1;
pub const ROLE_MUTED: u8 = 2;

/// Colours to tell the roles apart while drawing (any three distinct ones would do).
const ROLE_COLORS: Colors = Colors { bg: Color::RGB(255, 255, 255), fg: Color::RGB(0, 0, 0), muted: Color::RGB(255, 0, 0) };

/// `c` as the RGB565 value a `Surface` stores.
pub fn rgb565(c: Color) -> u16 {
    let mut one = Canvas::new(Surface::new(1, 1));
    one.set_draw_color(c);
    one.clear();
    pixels(&one)[0]
}

fn palette(colors: Colors) -> [u16; 3] {
    [rgb565(colors.bg), rgb565(colors.fg), rgb565(colors.muted)]
}

fn roles(c: &Canvas) -> Vec<u8> {
    let [_, fg, muted] = palette(ROLE_COLORS);
    pixels(c)
        .into_iter()
        .map(|v| match v {
            v if v == fg => ROLE_FG,
            v if v == muted => ROLE_MUTED,
            _ => ROLE_BG,
        })
        .collect()
}

impl BootPack {
    /// Draw the pack with `fs`'s display font, coloured with `colors`.
    pub fn render(fs: &FontSystem, colors: Colors, mark: Option<(&[u8], usize, usize)>, version: &str) -> BootPack {
        let mut c = Canvas::new(Surface::new(W as u32, H as u32));
        draw_base(&mut c, fs, ROLE_COLORS, mark, version);
        let base = roles(&c);
        let (_, _, lw, lh) = LABEL;
        let mut labels = Vec::new();
        for s in Stage::ALL {
            let mut lc = Canvas::new(Surface::new(lw, lh));
            lc.set_draw_color(ROLE_COLORS.bg);
            lc.clear();
            let tw = fs.measure_display_text(s.label());
            fs.draw_display_text(&mut lc, (lw as i32 - tw) / 2, 0, s.label(), ROLE_COLORS.muted);
            labels.push(roles(&lc));
        }
        BootPack { base, labels, palette: palette(colors) }
    }

    /// The same pack in other colours (a theme).
    pub fn with_colors(mut self, colors: Colors) -> BootPack {
        self.palette = palette(colors);
        self
    }

    /// The frame for `fraction` (0..=1) of the bar and the line for `stage`, RGB565.
    pub fn frame(&self, fraction: f32, stage: Stage) -> Vec<u16> {
        let mut r = self.base.clone();
        let (lx, ly, lw, lh) = LABEL;
        if let Some(strip) = self.labels.get(stage as usize) {
            for y in 0..lh as usize {
                let d = (ly as usize + y) * W + lx as usize;
                r[d..d + lw as usize].copy_from_slice(&strip[y * lw as usize..(y + 1) * lw as usize]);
            }
        }
        let filled = fill_width(fraction);
        let (bx, by, _, bh) = BAR;
        for y in by + 1..by + bh as i32 - 1 {
            let d = y as usize * W + bx as usize + 1;
            r[d..d + filled].fill(ROLE_FG);
        }
        r.into_iter().map(|v| self.palette[(v as usize).min(2)]).collect()
    }

    /// The bar's fill colour (RGB565).
    pub fn fill(&self) -> u16 {
        self.palette[ROLE_FG as usize]
    }

    /// The frame as little-endian bytes (what a display's `present` takes).
    pub fn frame_bytes(&self, fraction: f32, stage: Stage) -> Vec<u8> {
        self.frame(fraction, stage).iter().flat_map(|v| v.to_le_bytes()).collect()
    }

}

/// The colours of the theme in `path` (a theme YAML), as the boot screen uses them.
pub fn theme_colors(path: &str) -> Option<Colors> {
    let tm = crate::theme::ThemeManager::new(crate::theme::Theme::load_from_yaml(path).ok()?);
    Some(Colors { bg: tm.get_color("background"), fg: tm.get_color("foreground"), muted: tm.get_color("muted") })
}

/// The theme file Harbour uses with the settings in `config` (its config.json): `HARBOUR_THEME`,
/// else the Theme setting and its Invert switch (relative to Harbour's folder).
pub fn configured_theme(config: &std::path::Path) -> String {
    if let Ok(t) = std::env::var("HARBOUR_THEME") {
        return t;
    }
    let c = crate::system::config::Config::load(config.to_path_buf());
    crate::launcher::settings::theme_path(c.get_int("harbour_theme", 0), c.get_int("harbour_theme_invert", 0) == 1)
}

/// Filled pixels inside the bar's frame for `fraction`.
pub fn fill_width(fraction: f32) -> usize {
    let inner = BAR.2 as usize - 2;
    let f = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
    (f * inner as f32).round() as usize
}

fn pixels(c: &Canvas) -> Vec<u16> {
    let s = c.surface();
    (0..s.height()).flat_map(|y| s.row(y)[..s.width() as usize].to_vec()).collect()
}

/// How far along Harbour's loading (process start to first home frame) each stage starts, 0..1.
/// From a cold boot on a Cardputer Zero: the display is open 1.3 s after the process starts, fonts
/// take 0.2 s, apps and images 0.7 s, the system backend and keyboard 1.3 s, the dictionary 1.7 s.
pub fn harbour_share(stage: Stage) -> f32 {
    match stage {
        Stage::Fonts => 0.25,
        Stage::Apps => 0.32,
        Stage::Input => 0.45,
        Stage::Dictionary => 0.70,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors() -> Colors {
        Colors { bg: Color::RGB(255, 255, 255), fg: Color::RGB(0, 0, 0), muted: Color::RGB(128, 128, 128) }
    }

    fn pack() -> BootPack {
        // No display font: the lines fall back to the built-in text font, which is enough here.
        let mut fs = FontSystem::new();
        fs.load_font(crate::font::load_mplus_f12r());
        let mark = vec![0u8, 0, 0, 255].repeat(4);
        BootPack::render(&fs, colors(), Some((&mark, 2, 2)), "Version 0.0.0")
    }

    fn filled_in_row(px: &[u16], fill: u16) -> usize {
        let y = (BAR.1 + BAR.3 as i32 / 2) as usize;
        (BAR.0 as usize + 1..BAR.0 as usize + BAR.2 as usize - 1).filter(|&x| px[y * W + x] == fill).count()
    }

    #[test]
    fn the_bar_fills_with_the_fraction() {
        let p = pack();
        assert_eq!(filled_in_row(&p.frame(0.0, Stage::Fonts), p.fill()), 0);
        assert_eq!(filled_in_row(&p.frame(0.5, Stage::Fonts), p.fill()), (BAR.2 as usize - 2) / 2);
        assert_eq!(filled_in_row(&p.frame(1.0, Stage::Fonts), p.fill()), BAR.2 as usize - 2);
        assert_eq!(filled_in_row(&p.frame(7.0, Stage::Fonts), p.fill()), BAR.2 as usize - 2);
        assert_eq!(filled_in_row(&p.frame(f32::NAN, Stage::Fonts), p.fill()), 0);
    }

    #[test]
    fn the_bar_has_a_one_pixel_frame_and_stays_inside_it() {
        let p = pack();
        let px = p.frame(1.0, Stage::Fonts);
        let (x, y, w, h) = (BAR.0 as usize, BAR.1 as usize, BAR.2 as usize, BAR.3 as usize);
        // The frame is ink all round; outside it, the background.
        for i in 0..w {
            assert_eq!(px[y * W + x + i], p.fill());
            assert_eq!(px[(y + h - 1) * W + x + i], p.fill());
            assert_ne!(px[(y - 1) * W + x + i], p.fill());
            assert_ne!(px[(y + h) * W + x + i], p.fill());
        }
        assert_ne!(px[(y + 2) * W + x - 1], p.fill());
        assert_ne!(px[(y + 2) * W + x + w], p.fill());
    }

    #[test]
    fn each_stage_has_its_own_line() {
        let p = pack();
        let frames: Vec<Vec<u16>> = Stage::ALL.iter().map(|&s| p.frame(0.3, s)).collect();
        for (i, a) in frames.iter().enumerate() {
            for b in &frames[i + 1..] {
                assert_ne!(a, b);
            }
        }
        // Only the line's band and the bar differ from the background.
        let a = p.frame(0.0, Stage::Input);
        for y in 0..H {
            for x in 0..W {
                let in_label = (LABEL.1 as usize..(LABEL.1 + LABEL.3 as i32) as usize).contains(&y);
                if !in_label {
                    assert_eq!(a[y * W + x], p.palette[p.base[y * W + x] as usize], "({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn one_pack_takes_any_theme() {
        let p = pack();
        let green = Colors { bg: Color::RGB(0xB1, 0xC5, 0x94), fg: Color::RGB(0x0C, 0x15, 0x11), muted: Color::RGB(0x40, 0x60, 0x40) };
        let g = p.clone().with_colors(green);
        let (a, b) = (p.frame(0.5, Stage::Apps), g.frame(0.5, Stage::Apps));
        // Same shapes, other colours: wherever one frame has its ink, so has the other.
        for i in 0..W * H {
            assert_eq!(a[i] == p.fill(), b[i] == g.fill(), "pixel {i}");
        }
        assert_eq!(b[0], rgb565(green.bg));
        assert!(b.iter().any(|&v| v == rgb565(green.muted)), "the stage line is in the muted colour");
    }

    #[test]
    fn every_theme_gives_boot_colours() {
        let root = env!("CARGO_MANIFEST_DIR");
        for i in 0..crate::launcher::settings::THEMES.len() as i64 {
            for inv in [false, true] {
                let path = format!("{root}/{}", crate::launcher::settings::theme_path(i, inv));
                let c = theme_colors(&path).unwrap_or_else(|| panic!("{path}"));
                assert_ne!(rgb565(c.bg), rgb565(c.fg), "{path}");
            }
        }
    }

    #[test]
    fn harbours_steps_go_forward() {
        let mut last = 0.0;
        for s in Stage::ALL {
            assert!(harbour_share(s) > last);
            last = harbour_share(s);
        }
        assert!(last < 1.0);
    }


}
