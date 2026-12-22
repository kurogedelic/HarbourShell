//! The 32 colours web pages and their pictures are shown in when the theme is Multicolor.
//!
//! 28 of them are the colours the built-in icons are drawn with, so a page sits next to the icons
//! without a second palette on the screen; four vivid ones (the last row) are added because pages
//! use them and the icons do not. A picture is reduced once to one byte per pixel that holds both
//! its palette colour and its four-tone grey (`tone`), so changing the appearance needs no new
//! download or decoding.

use crate::gfx::{Canvas, Color, Rect};
use crate::launcher::apps::imageviewer::{luma, Picture};
use crate::launcher::apps::tone;

pub const COLOURS: usize = 32;

pub const PALETTE: [u32; COLOURS] = [
    0x000000, 0x303030, 0x555555, 0x808080, 0xB8B8B8, 0xDDDDDD, 0xF4F4F4, 0xFFFFFF, //
    0x294B78, 0x426BA8, 0x8068A6, 0x513C70, 0xC8BCE2, 0xBDD8EF, 0xA5D6D7, 0x4297A0, //
    0x315B3A, 0x579653, 0xB9D5A5, 0xF5DE88, 0xD4A23A, 0x806020, 0x8D4821, 0xD6783A, //
    0xF0B97E, 0xEFA8A0, 0xBD3838, 0x792C30, 0xF8E030, 0x4CC040, 0x2C48D0, 0xD850A0,
];

/// The colour of a link the page does not colour itself, and the one for dark backgrounds.
pub const LINK: u8 = 30;
pub const LINK_ON_DARK: u8 = 13;
/// `<mark>`.
pub const MARK: u8 = 28;

fn rgb(v: u32) -> [i32; 3] {
    [(v >> 16) as i32 & 255, (v >> 8) as i32 & 255, v as i32 & 255]
}

pub fn colour(i: u8) -> Color {
    let [r, g, b] = rgb(PALETTE[i as usize % COLOURS]);
    Color::RGB(r as u8, g as u8, b as u8)
}

/// The palette colour nearest to (r, g, b); green counts most, as the eye does.
pub fn nearest(r: i32, g: i32, b: i32) -> u8 {
    let mut best = (i32::MAX, 0);
    for (i, &p) in PALETTE.iter().enumerate() {
        let [pr, pg, pb] = rgb(p);
        let d = 2 * (r - pr) * (r - pr) + 4 * (g - pg) * (g - pg) + 3 * (b - pb) * (b - pb);
        if d < best.0 {
            best = (d, i as u8);
        }
    }
    best.1
}

/// `want` if it can be read on `bg`, else the first of `others` that can, else black or white.
pub fn readable(want: Color, bg: Color, others: &[Color]) -> Color {
    let l = |c: Color| luma(c.r, c.g, c.b) as i32;
    let ok = |c: &Color| (l(*c) - l(bg)).abs() >= 90;
    std::iter::once(&want).chain(others).copied().find(|c| ok(c)).unwrap_or(if l(bg) > 127 { Color::RGB(0, 0, 0) } else { Color::RGB(255, 255, 255) })
}

const NAMES: [(&str, u32); 48] = [
    ("black", 0x000000), ("white", 0xFFFFFF), ("gray", 0x808080), ("grey", 0x808080), ("silver", 0xC0C0C0), ("red", 0xFF0000),
    ("maroon", 0x800000), ("yellow", 0xFFFF00), ("olive", 0x808000), ("lime", 0x00FF00), ("green", 0x008000), ("aqua", 0x00FFFF),
    ("cyan", 0x00FFFF), ("teal", 0x008080), ("blue", 0x0000FF), ("navy", 0x000080), ("fuchsia", 0xFF00FF), ("magenta", 0xFF00FF),
    ("purple", 0x800080), ("orange", 0xFFA500), ("pink", 0xFFC0CB), ("brown", 0xA52A2A), ("gold", 0xFFD700), ("beige", 0xF5F5DC),
    ("ivory", 0xFFFFF0), ("lightblue", 0xADD8E6), ("skyblue", 0x87CEEB), ("darkblue", 0x00008B), ("darkred", 0x8B0000), ("darkgreen", 0x006400),
    ("lightgreen", 0x90EE90), ("lightyellow", 0xFFFFE0), ("lightgrey", 0xD3D3D3), ("lightgray", 0xD3D3D3), ("darkgray", 0xA9A9A9), ("darkgrey", 0xA9A9A9),
    ("dimgray", 0x696969), ("whitesmoke", 0xF5F5F5), ("gainsboro", 0xDCDCDC), ("crimson", 0xDC143C), ("tomato", 0xFF6347), ("salmon", 0xFA8072),
    ("royalblue", 0x4169E1), ("steelblue", 0x4682B4), ("firebrick", 0xB22222), ("indigo", 0x4B0082), ("violet", 0xEE82EE), ("khaki", 0xF0E68C),
];

/// A colour as pages write it (`#rgb`, `#rrggbb`, `rrggbb`, a name, `rgb(...)`), in the palette.
/// None for what is not a colour or cannot be seen (`transparent`, alpha 0).
pub fn parse(s: &str) -> Option<u8> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(&(_, v)) = NAMES.iter().find(|(n, _)| *n == s) {
        let [r, g, b] = rgb(v);
        return Some(nearest(r, g, b));
    }
    if let Some(args) = s.strip_prefix("rgba(").or_else(|| s.strip_prefix("rgb(")).and_then(|t| t.strip_suffix(')')) {
        let v: Vec<f32> = args
            .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
            .filter(|t| !t.is_empty())
            .map(|t| t.strip_suffix('%').map(|p| p.parse::<f32>().map(|p| p * 2.55)).unwrap_or_else(|| t.parse::<f32>()))
            .collect::<Result<_, _>>()
            .ok()?;
        if v.len() < 3 || v.get(3) == Some(&0.0) {
            return None;
        }
        let c = |i: usize| v[i].clamp(0.0, 255.0) as i32;
        return Some(nearest(c(0), c(1), c(2)));
    }
    let hex = s.strip_prefix('#').unwrap_or(&s);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    let v = match hex.len() {
        3 if s.starts_with('#') => ((n >> 8) & 15) * 0x110000 + ((n >> 4) & 15) * 0x1100 + (n & 15) * 0x11,
        6 => n,
        8 if n & 255 != 0 => n >> 8,
        _ => return None,
    };
    let [r, g, b] = rgb(v);
    Some(nearest(r, g, b))
}

/// (text colour, background) of a `style` attribute.
pub fn parse_style(style: &str) -> (Option<u8>, Option<u8>) {
    let (mut fg, mut bg) = (None, None);
    for d in style.split(';') {
        let Some((k, v)) = d.split_once(':') else { continue };
        let v = v.trim();
        let v = v.strip_suffix("!important").unwrap_or(v);
        match k.trim().to_ascii_lowercase().as_str() {
            "color" => fg = parse(v).or(fg),
            "background-color" => bg = parse(v).or(bg),
            // The shorthand: the whole value (`rgb(1, 2, 3)`), else any word of it.
            "background" => bg = parse(v).or_else(|| v.split_whitespace().find_map(parse)).or(bg),
            _ => {}
        }
    }
    (fg, bg)
}

/// A reduced picture: per pixel the palette colour (low 5 bits) and the grey tone (next 2).
pub struct Pix {
    pub w: i32,
    pub h: i32,
    px: Vec<u8>,
}

/// Reduce a picture with error diffusion, once to the 32 colours and once to the four tones.
pub fn build(p: &Picture) -> Pix {
    let (w, h) = (p.w as usize, p.h as usize);
    let mut px: Vec<u8> = tone::quantize(&tone::to_gray(p), w, h, tone::DEFAULT).iter().map(|t| t << 5).collect();
    // Errors of this row and the next, in 1/16 steps, one pixel of margin on both sides.
    let mut row = vec![[0i32; 3]; w + 2];
    let mut next = row.clone();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            // An error is kept within bounds: a colour the palette cannot reach must not smear.
            let v: [i32; 3] = std::array::from_fn(|k| (p.rgb[i * 3 + k] as i32 + (row[x + 1][k] / 16).clamp(-48, 48)).clamp(0, 255));
            let c = nearest(v[0], v[1], v[2]);
            px[i] |= c;
            let q = rgb(PALETTE[c as usize]);
            for k in 0..3 {
                let e = v[k] - q[k];
                row[x + 2][k] += e * 7;
                next[x][k] += e * 3;
                next[x + 1][k] += e * 5;
                next[x + 2][k] += e;
            }
        }
        std::mem::swap(&mut row, &mut next);
        next.fill([0; 3]);
    }
    Pix { w: p.w as i32, h: p.h as i32, px }
}

impl Pix {
    /// Draw at (ox, oy), only the rows inside `view`: in the palette, or in the tones of `ramp`.
    pub fn draw(&self, c: &mut Canvas, ox: i32, oy: i32, view: Rect, ramp: Option<&[Color; tone::TONES]>) {
        let key = |b: u8| if ramp.is_some() { b >> 5 } else { b & 31 };
        let w = self.w as usize;
        for y in (view.y() - oy).max(0)..(view.bottom() - oy).min(self.h) {
            let line = &self.px[y as usize * w..(y as usize + 1) * w];
            let mut start = 0;
            for x in 1..=w {
                if x == w || key(line[x]) != key(line[start]) {
                    let k = key(line[start]);
                    c.set_draw_color(ramp.map_or_else(|| colour(k), |r| r[k as usize]));
                    let _ = c.fill_rect(Rect::new(ox + start as i32, oy + y, (x - start) as u32, 1));
                    start = x;
                }
            }
        }
    }

    #[cfg(test)]
    pub fn colour_at(&self, x: i32, y: i32) -> u8 {
        self.px[(y * self.w + x) as usize] & 31
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(rgb: [u8; 3], w: u32, h: u32) -> Picture {
        Picture { w, h, rgb: rgb.repeat((w * h) as usize) }
    }

    #[test]
    fn the_palette_has_32_different_colours_and_each_is_its_own_nearest() {
        for (i, &p) in PALETTE.iter().enumerate() {
            let [r, g, b] = rgb(p);
            assert_eq!(nearest(r, g, b) as usize, i, "{p:06x}");
        }
    }

    #[test]
    fn colours_are_read_the_way_pages_write_them() {
        assert_eq!(parse("#fff"), Some(7));
        assert_eq!(parse(" White "), Some(7));
        assert_eq!(parse("000000"), Some(0));
        assert_eq!(parse("rgb(255, 255, 255)"), Some(7));
        assert_eq!(parse("rgb(0 0 0 / 0.5)"), Some(0));
        assert_eq!(parse("#0000ff"), Some(LINK));
        assert_eq!(parse("red"), parse("#ff0000"));
        for none in ["transparent", "rgba(0,0,0,0)", "inherit", "", "#12", "url(x.png)", "add"] {
            assert_eq!(parse(none), None, "{none}");
        }
        assert_eq!(parse_style("color:#000;background: url(a.png) #fff no-repeat"), (Some(0), Some(7)));
        assert_eq!(parse_style("background:rgb(0, 0, 0)"), (None, Some(0)));
        assert_eq!(parse_style("border-color:red;font-size:9px"), (None, None));
    }

    #[test]
    fn text_is_kept_readable() {
        let (black, white) = (Color::RGB(0, 0, 0), Color::RGB(255, 255, 255));
        assert_eq!(readable(black, white, &[]), black);
        assert_eq!(readable(black, colour(8), &[]), white, "black on dark blue");
        assert_eq!(readable(colour(LINK), black, &[colour(LINK_ON_DARK)]), colour(LINK_ON_DARK));
    }

    #[test]
    fn a_picture_keeps_flat_palette_colours_and_the_mean_of_the_others() {
        let p = build(&flat([0xBD, 0x38, 0x38], 9, 5));
        assert!((0..5).all(|y| (0..9).all(|x| p.colour_at(x, y) == 26)));
        let p = build(&flat([200, 200, 200], 32, 32));
        let mean: i32 = (0..32 * 32).map(|i| rgb(PALETTE[p.colour_at(i % 32, i / 32) as usize])[1]).sum::<i32>() / 1024;
        assert!((mean - 200).abs() <= 4, "{mean}");
    }
}
