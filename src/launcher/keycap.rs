//! Key caps: a key drawn as on the Cardputer's keyboard, a black plate with small white letters
//! ("↩OK", "ESC", "DEL⬅", "␣", "▲▼", "shift"...). Used for the keys shown at the foot of a screen;
//! any screen can draw one with [`draw`] (and [`label`] for the text of a key).

use crate::gfx::{Canvas, Color, Rect};
use crate::ui;

/// The text on a key cap for a key as Help spells it ("Return", "Up / Down", "Ctrl", a letter):
/// short and in the Cardputer's own printing (letters are drawn with [`mini`]).
pub fn label(key: &str) -> String {
    match key {
        // The Cardputer's key is printed "↩ OK".
        "Return" => "↩OK".into(),
        // As printed on the Cardputer: "DEL" with a left arrow, the modifiers in lower case.
        "Backspace" => "DEL⬅".into(),
        "Shift" => "shift".into(),
        "Ctrl" => "ctrl".into(),
        "Alt" => "alt".into(),
        "Fn" => "fn".into(),
        "Sym" => "sym".into(),
        // The space bar's mark: a line with both ends turned up.
        "Space" => "␣".into(),
        // The arrows as printed on the Cardputer's F X Z C keys.
        "Up / Down" => "▲▼".into(),
        "Left / Right" => "◀▶".into(),
        "Up" => "▲".into(),
        "Down" => "▼".into(),
        "Left" => "◀".into(),
        "Right" => "▶".into(),
        "Arrows" => "▲▼◀▶".into(),
        "PageUp" => "PGUP".into(),
        "PageDown" => "PGDN".into(),
        "Delete" => "DEL".into(),
        k => k.to_uppercase(),
    }
}

/// Whether `token` names a key of the keyboard (drawn as a key cap) rather than a word.
pub fn is_key(token: &str) -> bool {
    const NAMED: &[&str] = &[
        "Return", "Esc", "Tab", "Shift", "Ctrl", "Alt", "Fn", "Sym", "Space", "Backspace", "Delete", "Up", "Down", "Left", "Right", "PageUp", "PageDown", "Home", "End", "Arrows",
    ];
    if NAMED.contains(&token) {
        return true;
    }
    let mut cs = token.chars();
    match (cs.next(), cs.next(), cs.next()) {
        // One letter, digit or sign: "R", "1", "[".
        // ("/", "+" and "," alone are the separators of "Tab / Shift+Tab", not keys.)
        (Some(c), None, _) => c.is_ascii_graphic() && !"/+,".contains(c) && label(token).chars().all(|l| mini::glyph(l).is_some()),
        // F1 .. F12, and "0-9".
        (Some('F'), Some(d), _) if d.is_ascii_digit() && token[1..].parse::<u8>().map_or(false, |n| (1..=12).contains(&n)) => true,
        _ => matches!(token, "0-9" | "1-9" | "1-4"),
    }
}

/// The pieces of a key description as Help writes it ("Ctrl+Tab", "Esc (hold)", "Tab / Shift+Tab",
/// "Fn + キー"): keys become caps, the rest stays text. Separators are their own text pieces.
pub fn split(text: &str) -> Vec<(bool, String)> {
    let mut out: Vec<(bool, String)> = Vec::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut Vec<(bool, String)>| {
        if !word.is_empty() {
            out.push((is_key(word), std::mem::take(word)));
        }
    };
    for ch in text.chars() {
        if ch == ' ' || (ch == '+' && !word.is_empty()) || ch == ',' || ch == '、' {
            flush(&mut word, &mut out);
            out.push((false, ch.to_string()));
        } else {
            word.push(ch);
        }
    }
    flush(&mut word, &mut out);
    // A key followed by "/" or "+" with spaces around: keep the sign, drop the spaces next to caps.
    out.retain(|(k, t)| *k || !t.is_empty());
    out
}

/// Draw a key description with its keys as caps and its words as text in `ink`; `x` is the left
/// end, `max_w` the room (what does not fit is left out). Returns the width used.
pub fn draw_keys(c: &mut Canvas, fs: &crate::font::FontSystem, x: i32, row: Rect, text: &str, plate: Color, letters: Color, ink: Color, max_w: i32) -> i32 {
    let ty = crate::launcher::widgets::text_origin(row.y(), row.height() as i32);
    let mut cx = x;
    let parts = split(text);
    for (i, (key, t)) in parts.iter().enumerate() {
        let w = if *key { width(&label(t)) } else if t == " " { 2 } else { fs.measure_text(t) };
        if cx + w - x > max_w {
            break;
        }
        if *key {
            draw(c, cx, row, &label(t), plate, letters);
        } else if t != " " {
            fs.draw_text(c, cx, ty, t, ink);
        }
        cx += w;
        // One pixel between two caps that touch.
        if *key && parts.get(i + 1).map_or(false, |(k, _)| *k) {
            cx += 1;
        }
    }
    cx - x
}

/// The key caps' letters: 3 x 5 (arrows 5 x 5), one pixel apart. Rows top to bottom, '#' is ink.
pub mod mini {
    pub const H: i32 = 5;

    pub fn glyph(ch: char) -> Option<&'static [&'static str; 5]> {
        Some(match ch {
            'A' => &[".#.", "#.#", "###", "#.#", "#.#"],
            'B' => &["##.", "#.#", "##.", "#.#", "##."],
            'C' => &[".##", "#..", "#..", "#..", ".##"],
            'D' => &["##.", "#.#", "#.#", "#.#", "##."],
            'E' => &["###", "#..", "##.", "#..", "###"],
            'F' => &["###", "#..", "##.", "#..", "#.."],
            'G' => &[".##", "#..", "#.#", "#.#", ".##"],
            'H' => &["#.#", "#.#", "###", "#.#", "#.#"],
            'I' => &["###", ".#.", ".#.", ".#.", "###"],
            'J' => &["..#", "..#", "..#", "#.#", ".#."],
            'K' => &["#.#", "#.#", "##.", "#.#", "#.#"],
            'L' => &["#..", "#..", "#..", "#..", "###"],
            'M' => &["#.#", "###", "###", "#.#", "#.#"],
            'N' => &["##.", "#.#", "#.#", "#.#", "#.#"],
            'O' => &[".#.", "#.#", "#.#", "#.#", ".#."],
            'P' => &["##.", "#.#", "##.", "#..", "#.."],
            'Q' => &[".#.", "#.#", "#.#", "##.", ".##"],
            'R' => &["##.", "#.#", "##.", "#.#", "#.#"],
            'S' => &[".##", "#..", ".#.", "..#", "##."],
            'T' => &["###", ".#.", ".#.", ".#.", ".#."],
            'U' => &["#.#", "#.#", "#.#", "#.#", "###"],
            'V' => &["#.#", "#.#", "#.#", "#.#", ".#."],
            'W' => &["#.#", "#.#", "###", "###", "#.#"],
            'X' => &["#.#", "#.#", ".#.", "#.#", "#.#"],
            'Y' => &["#.#", "#.#", ".#.", ".#.", ".#."],
            'Z' => &["###", "..#", ".#.", "#..", "###"],
            '0' => &["###", "#.#", "#.#", "#.#", "###"],
            '1' => &[".#.", "##.", ".#.", ".#.", "###"],
            '2' => &["##.", "..#", ".#.", "#..", "###"],
            '3' => &["##.", "..#", ".#.", "..#", "##."],
            '4' => &["#.#", "#.#", "###", "..#", "..#"],
            '5' => &["###", "#..", "##.", "..#", "##."],
            '6' => &[".##", "#..", "###", "#.#", "###"],
            '7' => &["###", "..#", ".#.", ".#.", ".#."],
            '8' => &["###", "#.#", "###", "#.#", "###"],
            '9' => &["###", "#.#", "###", "..#", "##."],
            '/' => &["..#", "..#", ".#.", "#..", "#.."],
            '-' => &["...", "...", "###", "...", "..."],
            '+' => &["...", ".#.", "###", ".#.", "..."],
            '[' => &["##", "#.", "#.", "#.", "##"],
            ']' => &["##", ".#", ".#", ".#", "##"],
            ',' => &["..", "..", "..", ".#", "#."],
            '.' => &[".", ".", ".", ".", "#"],
            '=' => &["...", "###", "...", "###", "..."],
            '↑' => &["..#..", ".###.", "#.#.#", "..#..", "..#.."],
            '↓' => &["..#..", "..#..", "#.#.#", ".###.", "..#.."],
            '←' => &["..#..", ".#...", "#####", ".#...", "..#.."],
            '→' => &["..#..", "...#.", "#####", "...#.", "..#.."],
            '↩' => &["....#", "....#", ".#..#", "#####", ".#..."],
            '⬅' => &["..#..", ".##..", "#####", ".##..", "..#.."],
            // Lower case, for the modifier keys (sym shift fn ctrl alt).
            'a' => &["...", "##.", ".##", "#.#", "###"],
            'c' => &["...", "...", ".##", "#..", ".##"],
            'f' => &[".##", "#..", "###", "#..", "#.."],
            'h' => &["#..", "#..", "##.", "#.#", "#.#"],
            'i' => &[".#.", "...", "##.", ".#.", "###"],
            'l' => &["##.", ".#.", ".#.", ".#.", "###"],
            'm' => &["...", "...", "###", "###", "#.#"],
            'n' => &["...", "...", "##.", "#.#", "#.#"],
            'r' => &["...", "...", "#.#", "##.", "#.."],
            's' => &["...", ".##", "#..", "..#", "##."],
            't' => &[".#.", "###", ".#.", ".#.", "..#"],
            'y' => &["...", "#.#", "#.#", ".##", "##."],
            '␣' => &["..............", "..............", "#............#", "#............#", "##############"],
            '▲' => &[".....", "..#..", ".###.", "#####", "....."],
            '▼' => &[".....", "#####", ".###.", "..#..", "....."],
            '◀' => &["..#", ".##", "###", ".##", "..#"],
            '▶' => &["#..", "##.", "###", "##.", "#.."],
            _ => return None,
        })
    }

    /// Width of `text` (an unknown character takes a 3 px blank).
    pub fn width(text: &str) -> i32 {
        let ws: Vec<i32> = text.chars().map(|c| glyph(c).map_or(3, |g| g[0].len() as i32)).collect();
        ws.iter().sum::<i32>() + (ws.len() as i32 - 1).max(0)
    }

    pub fn draw(c: &mut crate::gfx::Canvas, x: i32, y: i32, text: &str, color: crate::gfx::Color) {
        c.set_draw_color(color);
        let mut x = x;
        for ch in text.chars() {
            let w = match glyph(ch) {
                Some(g) => {
                    for (dy, row) in g.iter().enumerate() {
                        for (dx, b) in row.bytes().enumerate() {
                            if b == b'#' {
                                let _ = c.draw_point((x + dx as i32, y + dy as i32));
                            }
                        }
                    }
                    g[0].len() as i32
                }
                None => 3,
            };
            x += w + 1;
        }
    }
}

/// A key cap: a black plate (corners cut) with the key in small white letters, 2 px of plate
/// around them. The plate is ink, the letters are the paper, on every theme.
pub const PAD_X: i32 = 3;
/// Height of a key cap (centred in a row by [`draw`]).
pub const H: i32 = mini::H + 4;
/// Width of the key cap for `text` (a [`label`]).
pub fn width(text: &str) -> i32 {
    mini::width(text) + 2 * PAD_X
}

/// Draw the key cap for `text` (a [`label`]) at `x`, centred in `row`; returns its rectangle.
/// Usually `plate` is the ink and `letters` the paper, so it reads as a black key with white letters.
pub fn draw(c: &mut Canvas, x: i32, row: Rect, text: &str, plate: Color, letters: Color) -> Rect {
    let r = Rect::new(x, row.y() + (row.height() as i32 - H) / 2, width(text) as u32, H as u32);
    // Plate with its four corner pixels left out.
    ui::fill_rect(c, Rect::new(r.x() + 1, r.y(), r.width() - 2, r.height()), plate);
    ui::fill_rect(c, Rect::new(r.x(), r.y() + 1, r.width(), r.height() - 2), plate);
    mini::draw(c, r.x() + PAD_X, r.y() + 2, text, letters);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_cap_can_be_drawn_in_the_small_letters() {
        for key in ["Return", "Backspace", "Up / Down", "Left / Right", "Esc", "Space", "Shift", "Ctrl", "Alt", "Fn", "Sym"].into_iter().chain(["A", "B", "D", "E", "G", "H", "I", "M", "N", "P", "R", "S", "T", "V"]) {
            let t = label(key);
            assert!(t.chars().all(|c| mini::glyph(c).is_some()), "{key}: {t}");
        }
        for g in ('A'..='Z').chain('0'..='9').filter_map(mini::glyph) {
            assert!(g.iter().all(|r| r.len() == g[0].len() && r.bytes().all(|b| b == b'#' || b == b'.')));
        }
        assert_eq!(mini::width("ESC"), 11);
        let keys = |t: &str| split(t).into_iter().filter(|(k, _)| *k).map(|(_, t)| t).collect::<Vec<_>>();
        assert_eq!(keys("Ctrl+Shift+Space"), ["Ctrl", "Shift", "Space"]);
        assert_eq!(keys("Tab / Shift+Tab"), ["Tab", "Shift", "Tab"]);
        assert_eq!(keys("Esc (長押し)"), ["Esc"]);
        assert_eq!(keys("Fn + キー"), ["Fn"]);
        assert_eq!(keys("F X Z C"), ["F", "X", "Z", "C"]);
        assert_eq!(keys("V / click the cover"), ["V"]);
        assert_eq!(keys("[ / ]"), ["[", "]"]);
        assert!(keys("Click").is_empty() && keys("Letters").is_empty());
        for key in ["Shift", "Ctrl", "Alt", "Fn", "Sym"] {
            let t = label(key);
            assert!(t.chars().all(|c| c.is_lowercase() && mini::glyph(c).is_some()), "{key}: {t}");
        }
    }
}
