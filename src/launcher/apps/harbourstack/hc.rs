//! Reads a real HyperCard 2.x stack file (the data fork, see StackFormat.md by Pierre Lorenzi):
//! the stack's size and script, backgrounds and cards in order, and their buttons, fields, text
//! and scripts.
//!
//! Not read: the pictures (bitmaps), icons, fonts and text styles, HyperCard 1.x stacks (their
//! block layout differs), Private Access (password) stacks, and OSA (AppleScript) scripts, which
//! are left empty. A file in MacBinary / BinHex / StuffIt wrapping must be unpacked first.

use super::stack::{Background, Card, Id, Part, PartKind, Stack};

type R<T> = Result<T, String>;

const MAC_ROMAN_HIGH: [char; 128] = [
    'Ä', 'Å', 'Ç', 'É', 'Ñ', 'Ö', 'Ü', 'á', 'à', 'â', 'ä', 'ã', 'å', 'ç', 'é', 'è', 'ê', 'ë', 'í', 'ì', 'î', 'ï', 'ñ', 'ó', 'ò', 'ô', 'ö', 'õ', 'ú', 'ù', 'û', 'ü', '†', '°', '¢', '£', '§', '•', '¶', 'ß', '®', '©', '™', '´', '¨', '≠', 'Æ', 'Ø', '∞', '±', '≤', '≥', '¥', 'µ', '∂', '∑', '∏', 'π', '∫', 'ª', 'º', 'Ω', 'æ', 'ø', '¿', '¡', '¬', '√', 'ƒ', '≈', '∆', '«', '»', '…', '\u{a0}', 'À', 'Ã', 'Õ', 'Œ', 'œ', '–', '—', '“', '”', '‘', '’', '÷', '◊', 'ÿ', 'Ÿ', '⁄', '€', '‹', '›', 'ﬁ', 'ﬂ', '‡', '·', '‚', '„', '‰', 'Â', 'Ê', 'Á', 'Ë', 'È', 'Í', 'Î', 'Ï', 'Ì', 'Ó', 'Ô', ' ', 'Ò', 'Ú', 'Û', 'Ù', 'ı', 'ˆ', '˜', '¯', '˘', '˙', '˚', '¸', '˝', '˛', 'ˇ',
];

/// Mac OS Roman bytes to text; a carriage return (the Mac line end) becomes a newline.
pub fn mac_roman(b: &[u8]) -> String {
    b.iter()
        .map(|&c| match c {
            b'\r' => '\n',
            0..=0x7f => c as char,
            _ => MAC_ROMAN_HIGH[c as usize - 0x80],
        })
        .collect()
}

struct Data<'a>(&'a [u8]);

impl Data<'_> {
    fn u8(&self, o: usize) -> R<u8> {
        self.0.get(o).copied().ok_or_else(|| format!("the file ends early (at {o})"))
    }
    fn u16(&self, o: usize) -> R<u16> {
        Ok(u16::from_be_bytes([self.u8(o)?, self.u8(o + 1)?]))
    }
    fn i16(&self, o: usize) -> R<i16> {
        Ok(self.u16(o)? as i16)
    }
    fn u32(&self, o: usize) -> R<u32> {
        Ok(((self.u16(o)? as u32) << 16) | self.u16(o + 2)? as u32)
    }
    fn i32(&self, o: usize) -> R<i32> {
        Ok(self.u32(o)? as i32)
    }
    fn tag(&self, o: usize) -> R<[u8; 4]> {
        Ok([self.u8(o)?, self.u8(o + 1)?, self.u8(o + 2)?, self.u8(o + 3)?])
    }
    /// A null-terminated string at `o`, ending at `limit` at the latest: (text, offset after NUL).
    fn cstr(&self, o: usize, limit: usize) -> R<(Vec<u8>, usize)> {
        let end = limit.min(self.0.len());
        if o > end {
            return Err("a string starts past the end of its block".into());
        }
        let n = self.0[o..end].iter().position(|&b| b == 0);
        match n {
            Some(n) => Ok((self.0[o..o + n].to_vec(), o + n + 1)),
            None => Ok((self.0[o..end].to_vec(), end)),
        }
    }
}

/// Block offsets by block ID, from the Master Block's slot tables.
fn index(d: &Data) -> R<std::collections::HashMap<i32, usize>> {
    let master = d.u32(0x18)? as usize;
    let tables = d.u32(0x20)? as usize + 1;
    if d.tag(master + 4)? != *b"MAST" {
        return Err("the master block is missing".into());
    }
    let mut map = std::collections::HashMap::new();
    for t in 0..tables {
        let base = master + t * 0x200;
        let first = if t == 0 { 0x20 } else { 0 };
        for o in (first..0x200).step_by(4) {
            let slot = d.u32(base + o)?;
            if slot == 0 {
                continue;
            }
            let id = ((t as u32) << 15 | ((o as u32 / 4) << 8) | (slot & 0xff)) as i32;
            map.insert(id, (slot >> 8) as usize * 0x20);
        }
    }
    Ok(map)
}

struct Parts {
    parts: Vec<Part>,
    /// (part id as stored: < 0 is a card part, text)
    contents: Vec<(i32, String)>,
    /// Offset after the parts and contents (where the name starts).
    end: usize,
}

fn read_parts(d: &Data, mut o: usize, count: usize, parts_size: usize, ncontents: usize, contents_size: usize, block_end: usize) -> R<Parts> {
    let parts_end = o + parts_size;
    let mut parts = Vec::new();
    for _ in 0..count {
        let size = d.u16(o)? as usize;
        if size < 0x20 || o + size > parts_end.max(o + size) || o + size > d.0.len() {
            return Err("a button or field has a wrong size".into());
        }
        let flags = d.u16(o + 4)?;
        let kind = if flags & 0x100 != 0 { PartKind::Button } else { PartKind::Field };
        let (top, left, bottom, right) = (d.i16(o + 6)? as i32, d.i16(o + 8)? as i32, d.i16(o + 10)? as i32, d.i16(o + 12)? as i32);
        let (name, after) = d.cstr(o + 0x1e, o + size)?;
        let mut script = String::new();
        if after + 1 < o + size && d.u8(after + 1)? != 0 {
            let (s, _) = d.cstr(after + 1, o + size)?;
            script = mac_roman(&s);
        }
        let mut p = Part::new(kind, d.u16(o + 2)? as Id, &mac_roman(&name), (left, top, (right - left).max(1), (bottom - top).max(1)));
        p.visible = flags & 0x80 == 0;
        p.locked = kind == PartKind::Field && flags & 1 != 0;
        p.style = d.u8(o + 0x0f)?;
        p.show_name = kind != PartKind::Button || d.u8(o + 0x0e)? & 0x80 != 0;
        p.script = script;
        parts.push(p);
        o += size + (size & 1);
    }
    let mut o = parts_end;
    let contents_end = o + contents_size;
    let mut contents = Vec::new();
    for _ in 0..ncontents {
        if o + 4 > contents_end.max(o + 4) || o + 4 > d.0.len() {
            break;
        }
        let id = d.i16(o)? as i32;
        let size = d.u16(o + 2)? as usize;
        let body = d.0.get(o + 4..o + 4 + size).ok_or("a text content runs past the file")?;
        let text = match body.first() {
            Some(0) => mac_roman(&body[1..]),
            Some(_) if body.len() >= 2 => {
                let runs = (((body[0] as usize) << 8 | body[1] as usize) & 0x7fff).min(body.len());
                mac_roman(&body[runs..])
            }
            _ => String::new(),
        };
        contents.push((id, text));
        o += 4 + size + (size & 1);
    }
    let _ = block_end;
    Ok(Parts { parts, contents, end: contents_end })
}

/// The compressed picture block `id` (0 = no picture), or `None` with a note when it is unreadable.
fn picture(d: &Data, at: &dyn Fn(i32, &[u8; 4]) -> R<usize>, id: i32, notes: &mut Vec<String>) -> Option<std::rc::Rc<Vec<u8>>> {
    if id == 0 {
        return None;
    }
    let read = || -> R<Vec<u8>> {
        let o = at(id, b"BMAP")?;
        let len = 0x40 + d.u32(o + 0x38)? as usize + d.u32(o + 0x3c)? as usize;
        d.0.get(o..o + len).map(|s| s.to_vec()).ok_or_else(|| "a picture runs past the end of the file".to_string())
    };
    match read() {
        Ok(v) => Some(std::rc::Rc::new(v)),
        Err(e) => {
            if notes.len() < 5 {
                notes.push(e);
            }
            None
        }
    }
}

/// Parses a HyperCard 2.x stack from the bytes of its data fork.
pub fn read(bytes: &[u8]) -> R<Stack> {
    let d = Data(bytes);
    if bytes.len() < 0x700 || d.tag(4)? != *b"STAK" {
        return Err("This is not a HyperCard stack file (a packed .sit or .bin must be unpacked first)".into());
    }
    let version = d.u32(0x10)?;
    if version <= 8 {
        return Err(format!("HyperCard 1.x stacks (format {version}) are not supported yet"));
    }
    if d.u32(0x44)? != 0 {
        return Err("This stack has a password; it cannot be opened".into());
    }
    let map = index(&d)?;
    let at = |id: i32, tag: &[u8; 4]| -> R<usize> {
        let o = *map.get(&id).ok_or_else(|| format!("block {id} is not in the index"))?;
        if d.tag(o + 4)? != *tag {
            return Err(format!("block {id} is not a {}", String::from_utf8_lossy(tag)));
        }
        Ok(o)
    };

    let mut st = Stack::default();
    let (h, w) = (d.u16(0x1b8)? as i32, d.u16(0x1ba)? as i32);
    (st.w, st.h) = if h == 0 || w == 0 { (512, 342) } else { (w, h) };
    st.script = mac_roman(&d.cstr(0x600, bytes.len())?.0);
    st.name = "Stack".into();

    // Backgrounds, in order: first, then each one's "next" link.
    let mut bg_ids = Vec::new();
    let mut id = d.i32(0x28)?;
    let nbg = d.u32(0x24)? as usize;
    for _ in 0..nbg {
        let o = at(id, b"BKGD")?;
        bg_ids.push(id);
        let np = d.u16(o + 0x24)? as usize;
        let ps = d.u32(o + 0x28)? as usize;
        let nc = d.u16(o + 0x2c)? as usize;
        let cs = d.u32(o + 0x2e)? as usize;
        let size = d.u32(o)? as usize;
        let pp = read_parts(&d, o + 0x32, np, ps, nc, cs, o + size)?;
        let (name, after) = d.cstr(pp.end, bytes.len())?;
        let script = if d.u8(after).unwrap_or(0) != 0 { mac_roman(&d.cstr(after, bytes.len())?.0) } else { String::new() };
        let pic = picture(&d, &at, d.i32(o + 0x10)?, &mut st.notes);
        let mut bg = Background { id: id as Id, name: mac_roman(&name), parts: pp.parts, script, pic };
        for (cid, text) in pp.contents {
            if cid > 0 {
                if let Some(p) = bg.parts.iter_mut().find(|p| p.id as i32 == cid) {
                    p.text = text;
                }
            }
        }
        st.backgrounds.push(bg);
        id = d.i32(o + 0x1c)?;
    }
    if st.backgrounds.is_empty() {
        return Err("the stack has no background".into());
    }

    // Cards: the List Block names the Page Blocks, each of which names its cards.
    let list = at(d.i32(0x34)?, b"LIST")?;
    let npages = d.u32(list + 0x10)? as usize;
    let refsize = d.u16(list + 0x1c)? as usize;
    let mut card_ids = Vec::new();
    for i in 0..npages {
        let pid = d.i32(list + 0x30 + i * 6)?;
        let count = d.u16(list + 0x30 + i * 6 + 4)? as usize;
        let page = at(pid, b"PAGE")?;
        for k in 0..count {
            card_ids.push(d.i32(page + 0x18 + k * refsize)?);
        }
    }
    for cid in card_ids {
        let o = at(cid, b"CARD")?;
        let bgid = d.i32(o + 0x24)?;
        let bg = bg_ids.iter().position(|b| *b == bgid).ok_or("a card names a background that is not there")?;
        let np = d.u16(o + 0x28)? as usize;
        let ps = d.u32(o + 0x2c)? as usize;
        let nc = d.u16(o + 0x30)? as usize;
        let cs = d.u32(o + 0x32)? as usize;
        let size = d.u32(o)? as usize;
        let pp = read_parts(&d, o + 0x36, np, ps, nc, cs, o + size)?;
        let (name, after) = d.cstr(pp.end, bytes.len())?;
        let script = if d.u8(after).unwrap_or(0) != 0 { mac_roman(&d.cstr(after, bytes.len())?.0) } else { String::new() };
        let pic = picture(&d, &at, d.i32(o + 0x10)?, &mut st.notes);
        let mut card = Card { id: cid as Id, name: mac_roman(&name), bg, parts: pp.parts, script, pic, ..Default::default() };
        for (id, text) in pp.contents {
            if id < 0 {
                if let Some(p) = card.parts.iter_mut().find(|p| p.id as i32 == -id) {
                    p.text = text;
                }
            } else {
                card.bg_text.insert(id as Id, text);
            }
        }
        st.cards.push(card);
    }
    if st.cards.is_empty() {
        return Err("the stack has no card".into());
    }
    Ok(st)
}

#[cfg(test)]
pub mod fixture {
    //! Builds a small stack file the way StackFormat.md lays it out, to test the reader.
    pub struct B(pub Vec<u8>);
    impl B {
        pub fn u8(&mut self, v: u8) {
            self.0.push(v);
        }
        pub fn u16(&mut self, v: u16) {
            self.0.extend(v.to_be_bytes());
        }
        pub fn u32(&mut self, v: u32) {
            self.0.extend(v.to_be_bytes());
        }
        pub fn put32(&mut self, o: usize, v: u32) {
            self.0[o..o + 4].copy_from_slice(&v.to_be_bytes());
        }
        pub fn put16(&mut self, o: usize, v: u16) {
            self.0[o..o + 2].copy_from_slice(&v.to_be_bytes());
        }
        pub fn pad(&mut self, to: usize) {
            while self.0.len() < to {
                self.0.push(0);
            }
        }
        pub fn align(&mut self, n: usize) {
            while self.0.len() % n != 0 {
                self.0.push(0);
            }
        }
    }

    pub struct P {
        pub id: u16,
        pub button: bool,
        pub hidden: bool,
        pub locked: bool,
        pub rect: (u16, u16, u16, u16), // top left bottom right
        pub name: &'static str,
        pub script: &'static str,
    }

    fn part(b: &mut B, p: &P) {
        let start = b.0.len();
        b.u16(0);
        b.u16(p.id);
        b.u16(if p.button { 0x100 } else { 0 } | if p.hidden { 0x80 } else { 0 } | if p.locked { 1 } else { 0 });
        for v in [p.rect.0, p.rect.1, p.rect.2, p.rect.3] {
            b.u16(v);
        }
        b.pad(start + 0x1e);
        b.0.extend(p.name.as_bytes());
        b.u8(0);
        if !p.script.is_empty() {
            b.u8(0);
            b.0.extend(p.script.replace('\n', "\r").as_bytes());
            b.u8(0);
        }
        b.align(2);
        let n = (b.0.len() - start) as u16;
        b.put16(start, n);
    }

    fn content(b: &mut B, id: i16, text: &str) {
        b.u16(id as u16);
        b.u16(text.len() as u16 + 1);
        b.u8(0);
        b.0.extend(text.as_bytes());
        b.align(2);
    }

    /// Two backgrounds' worth is not needed: one background, two cards.
    pub fn build() -> Vec<u8> {
        // Block ids: table 0, slot index n (n >= 8) -> id = n << 8 | low.
        let id = |n: u32, low: u32| ((n << 8) | low) as i32;
        let (stak, list, page, bkgd, card1, card2, bmap) = (-1i32, id(8, 0x11), id(9, 0x22), id(10, 0x33), id(11, 0x44), id(12, 0x55), id(13, 0x66));
        let mut f = B(vec![]);
        // Stack block, 0x600 bytes of fields then the script.
        f.pad(0x600);
        f.0[4..8].copy_from_slice(b"STAK");
        f.0[8..12].copy_from_slice(&(stak as u32).to_be_bytes());
        f.put32(0x10, 10);
        f.put32(0x24, 1);
        f.put32(0x28, bkgd as u32);
        f.put32(0x2c, 2);
        f.put32(0x30, card1 as u32);
        f.put32(0x34, list as u32);
        f.put16(0x1b8, 200);
        f.put16(0x1ba, 300);
        f.0.extend(b"on openStack\rend openStack\r\0");
        f.pad(0x700);
        // Master block: one table of 0x200 bytes.
        f.align(0x20);
        let master = f.0.len();
        f.put32(0x18, master as u32);
        f.put32(0x20, 0);
        f.pad(master + 0x200);
        f.0[master + 4..master + 8].copy_from_slice(b"MAST");
        let mut offsets: Vec<(i32, usize)> = vec![];
        let mut block = |f: &mut B, tag: &[u8; 4], id: i32, body: &dyn Fn(&mut B, usize)| {
            f.align(0x20);
            let start = f.0.len();
            f.pad(start + 0x10);
            f.0[start + 4..start + 8].copy_from_slice(tag);
            f.0[start + 8..start + 12].copy_from_slice(&(id as u32).to_be_bytes());
            body(f, start);
            let size = (f.0.len() - start) as u32;
            f.put32(start, size);
            offsets.push((id, start));
        };
        // LIST: 1 page, card reference of 6 bytes (id + flags + 1 hash byte).
        block(&mut f, b"LIST", list, &|f, s| {
            f.pad(s + 0x30);
            f.put32(s + 0x10, 1);
            f.put32(s + 0x14, 0x800);
            f.put32(s + 0x18, 2);
            f.put16(s + 0x1c, 6);
            f.u32(page as u32);
            f.u16(2);
        });
        block(&mut f, b"PAGE", page, &|f, s| {
            f.pad(s + 0x18);
            for c in [card1, card2] {
                f.u32(c as u32);
                f.u8(0);
                f.u8(0);
            }
        });
        // BKGD: one background field "title" (id 1) with text, no script.
        block(&mut f, b"BKGD", bkgd, &|f, s| {
            f.pad(s + 0x32);
            f.put32(s + 0x1c, 0);
            let p0 = f.0.len();
            part(f, &P { id: 1, button: false, hidden: false, locked: true, rect: (4, 8, 24, 190), name: "title", script: "" });
            let ps = f.0.len() - p0;
            let c0 = f.0.len();
            content(f, 1, "Hello\rWorld");
            let cs = f.0.len() - c0;
            f.0.extend(b"Main\0");
            f.0.extend(b"on mouseUp\rend mouseUp\0");
            f.put16(s + 0x24, 1);
            f.put32(s + 0x28, ps as u32);
            f.put16(s + 0x2c, 1);
            f.put32(s + 0x2e, cs as u32);
        });
        let card = |f: &mut B, s: usize, name: &str, parts: &[P], texts: &[(i16, &str)], script: &str| {
            f.pad(s + 0x36);
            f.put32(s + 0x24, bkgd as u32);
            let p0 = f.0.len();
            for p in parts {
                part(f, p);
            }
            let ps = f.0.len() - p0;
            let c0 = f.0.len();
            for (i, t) in texts {
                content(f, *i, t);
            }
            let cs = f.0.len() - c0;
            f.0.extend(name.as_bytes());
            f.u8(0);
            if !script.is_empty() {
                f.0.extend(script.replace('\n', "\r").as_bytes());
                f.u8(0);
            }
            f.put16(s + 0x28, parts.len() as u16);
            f.put32(s + 0x2c, ps as u32);
            f.put16(s + 0x30, texts.len() as u16);
            f.put32(s + 0x32, cs as u32);
        };
        // A picture for the first card: a black top row over a white (mask) card.
        block(&mut f, b"BMAP", bmap, &|f, s| {
            let b = crate::launcher::apps::harbourstack::bitmap::tests::block(300, 200, Some((&[0, 0, 200, 300], &[])), Some((&[0, 0, 1, 300], &[0x82])));
            f.pad(s);
            f.0.truncate(s);
            f.0.extend(&b);
            f.0[s + 4..s + 8].copy_from_slice(b"BMAP");
            f.0[s + 8..s + 12].copy_from_slice(&(bmap as u32).to_be_bytes());
        });
        block(&mut f, b"CARD", card1, &|f, s| {
            f.pad(s + 0x14);
            f.put32(s + 0x10, bmap as u32);
            card(
                f,
                s,
                "First",
                &[P { id: 1, button: true, hidden: false, locked: false, rect: (100, 200, 130, 280), name: "Next", script: "on mouseUp\n  go next\nend mouseUp" }],
                &[(1, "Card one title")],
                "",
            )
        });
        block(&mut f, b"CARD", card2, &|f, s| {
            card(
                f,
                s,
                "Second",
                &[P { id: 1, button: true, hidden: true, locked: false, rect: (100, 20, 130, 100), name: "Back", script: "on mouseUp\n  go previous\nend mouseUp" }, P { id: 2, button: false, hidden: false, locked: false, rect: (40, 8, 90, 190), name: "note", script: "" }],
                &[(-2, "caf"), (1, "Card two")],
                "on openCard\n  put 1 into x\nend openCard",
            )
        });
        for (id, start) in &offsets {
            let t = (*id as u32 >> 15) as usize;
            let o = (((*id as u32) >> 8) & 0x7f) as usize * 4;
            let slot = master + t * 0x200 + o;
            f.put32(slot, ((*start as u32 / 0x20) << 8) | (*id as u32 & 0xff));
        }
        f.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::apps::harbourstack::stack::ObjId;

    /// Reads every stack file under `$HARBOUR_HC_DIR` and reports how many open (not run by default:
    /// `HARBOUR_HC_DIR=/some/folder cargo test --lib hc_folder -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn hc_folder() {
        use crate::launcher::apps::harbourstack::HarbourStackApp;
        fn walk(d: &std::path::Path, v: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, v);
                } else {
                    v.push(p);
                }
            }
        }
        let Some(dir) = std::env::var_os("HARBOUR_HC_DIR") else { return };
        let mut files = vec![];
        walk(std::path::Path::new(&dir), &mut files);
        files.sort();
        let int_env = |k: &str, d: usize| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        let mut all: Vec<crate::launcher::apps::harbourstack::stack::Stack> = vec![];
        let (mut ok, mut bad, mut script_errs, mut cards) = (0, 0, 0, 0);
        for f in files {
            let Ok(b) = std::fs::read(&f) else { continue };
            if b.len() < 0x700 || &b[4..8] != b"STAK" {
                continue;
            }
            match read(&b) {
                Ok(s) => {
                    ok += 1;
                    cards += s.cards.len();
                    all.push(s.clone());
                    let a = HarbourStackApp::new(s);
                    let errs = a.world().script_errors();
                    script_errs += errs.len();
                    println!("OK   {:3} cards {:3} script notes  {}", a.world().stack.cards.len(), errs.len(), f.display());
                    for e in errs.iter().take(2) {
                        println!("       {e}");
                    }
                }
                Err(e) => {
                    bad += 1;
                    println!("FAIL {}: {e}", f.display());
                }
            }
        }
        println!("opened {ok}, failed {bad}, cards {cards}, script parse notes {script_errs}");
        // Pictures: decode every one; HARBOUR_HC_ASCII=<n> prints the n-th picture found as text.
        let want: usize = int_env("HARBOUR_HC_ASCII", usize::MAX);
        let (mut pics, mut pic_bad, mut seen) = (0, 0, 0);
        for s in &all {
            for b in s.backgrounds.iter().map(|b| &b.pic).chain(s.cards.iter().map(|c| &c.pic)).flatten() {
                match crate::launcher::apps::harbourstack::bitmap::decode(b) {
                    Ok(bm) => {
                        pics += 1;
                        if seen == want {
                            for y in (0..bm.h).step_by(6) {
                                let line: String = (0..bm.w).step_by(3).map(|x| match bm.px(x, y) { 2 => '#', 1 => '.', _ => ' ' }).collect();
                                println!("PIC {line}");
                            }
                        }
                        seen += 1;
                    }
                    Err(e) => {
                        pic_bad += 1;
                        println!("PICFAIL {e}");
                    }
                }
            }
        }
        println!("pictures decoded {pics}, failed {pic_bad}, notes {:?}", all.iter().flat_map(|s| s.notes.iter()).take(3).collect::<Vec<_>>());
        let mut hist: std::collections::HashMap<String, usize> = Default::default();
        for f in &all {
            for o in f.objects() {
                let src = f.script_of(o);
                for e in crate::launcher::apps::harbourstack::parse::parse_script(src).errors {
                    let line = src.lines().nth(e.line as usize - 1).unwrap_or("").trim().to_string();
                    *hist.entry(format!("{} | {}", e.msg, line)).or_default() += 1;
                }
            }
        }
        let mut h: Vec<_> = hist.into_iter().collect();
        h.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (k, n) in h.iter().take(int_env("HARBOUR_HC_TOP", 60)) {
            println!("HIST {n:4}  {k}");
        }
        assert_eq!(bad, 0);
    }

    #[test]
    fn mac_roman_text_and_line_ends() {
        assert_eq!(mac_roman(b"a\rb"), "a\nb");
        assert_eq!(mac_roman(&[0x8e, 0xc2, 0xad]), "é¬≠");
    }

    #[test]
    fn reads_a_stack_laid_out_like_the_spec() {
        let s = read(&fixture::build()).unwrap();
        assert_eq!((s.w, s.h), (300, 200));
        assert!(s.script.contains("on openStack\n"));
        assert_eq!(s.backgrounds.len(), 1);
        assert_eq!(s.backgrounds[0].name, "Main");
        assert_eq!(s.backgrounds[0].parts[0].name, "title");
        assert!(s.backgrounds[0].parts[0].locked);
        assert_eq!(s.cards.len(), 2);
        assert_eq!(s.cards[0].name, "First");
        let b = &s.cards[0].parts[0];
        assert_eq!((b.x, b.y, b.w, b.h), (200, 100, 80, 30));
        assert!(b.script.contains("go next"));
        assert_eq!(s.cards[1].name, "Second");
        assert!(!s.cards[1].parts[0].visible);
        assert!(s.cards[1].script.contains("openCard"));
        // The background field holds a different text on each card; the card field its own.
        assert_eq!(s.field_text(0, ObjId::BgPart(0, 0)), "Card one title");
        assert_eq!(s.field_text(1, ObjId::BgPart(0, 0)), "Card two");
        assert_eq!(s.backgrounds[0].parts[0].text, "Hello\nWorld");
        assert_eq!(s.cards[1].parts[1].text, "caf");
    }

    #[test]
    fn a_card_picture_is_found_and_decoded() {
        let s = read(&fixture::build()).unwrap();
        assert!(s.cards[0].pic.is_some() && s.cards[1].pic.is_none() && s.backgrounds[0].pic.is_none());
        assert!(s.notes.is_empty(), "{:?}", s.notes);
        let bm = super::super::bitmap::decode(s.cards[0].pic.as_ref().unwrap()).unwrap();
        assert_eq!((bm.w, bm.h), (300, 200));
        assert_eq!(bm.px(10, 0), 2, "black top row");
        assert_eq!(bm.px(10, 1), 1, "white below it");
    }

    #[test]
    fn the_stack_from_a_file_runs_its_scripts() {
        use crate::launcher::apps::harbourstack::HarbourStackApp;
        let a = HarbourStackApp::new(read(&fixture::build()).unwrap());
        assert!(a.world().script_errors().is_empty(), "{:?}", a.world().script_errors());
    }

    #[test]
    fn open_path_takes_a_hypercard_file_and_a_text_file() {
        use crate::launcher::app::LauncherApp;
        let d = std::env::temp_dir().join(format!("hc-open-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("Stack");
        std::fs::write(&f, fixture::build()).unwrap();
        let mut a = crate::launcher::apps::harbourstack::make();
        a.open_path(&f).unwrap();
        assert_eq!(a.describe(), "HarbourStack \"Stack\" card 1 of 2 (\"First\")");
    }

    #[test]
    fn refuses_other_files_with_a_reason() {
        assert!(read(&[0u8; 100]).unwrap_err().contains("not a HyperCard"));
        let mut f = fixture::build();
        f[0x13] = 8;
        assert!(read(&f).unwrap_err().contains("1.x"));
        let mut f = fixture::build();
        f[0x47] = 1;
        assert!(read(&f).unwrap_err().contains("password"));
    }

    #[test]
    fn a_damaged_file_is_an_error_not_a_panic() {
        let f = fixture::build();
        for cut in [0x700usize, 0x800, 0x900, f.len() - 5] {
            let _ = read(&f[..cut.min(f.len())]);
        }
        let mut g = f.clone();
        for i in (0x700..g.len()).step_by(7) {
            g[i] ^= 0xa5;
        }
        let _ = read(&g);
    }
}
