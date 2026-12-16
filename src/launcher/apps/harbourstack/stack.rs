//! HarbourStack's stack model (stack, backgrounds, cards, buttons, fields) and Harbour's own
//! plain-text stack format (`.hstack`).
//!
//! ```text
//! # a comment
//! stack "Demo" 320 154
//! background "Main"
//! card "One"
//! button "Next" 10 100 60 20
//! script:
//! on mouseUp
//!   go next
//! end mouseUp
//! endscript
//! field "msg" 8 8 200 24 locked text "Hello"
//! ```
//!
//! A `script:` ... `endscript` block belongs to the object named just before it (the stack, a
//! background, a card, a button or a field). Buttons and fields after `background` are background
//! parts; after `card` they are card parts. `bgtext "field" "text"` (after `card`) sets what a
//! background field holds on that card.

use std::collections::HashMap;

pub type Id = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartKind {
    Button,
    Field,
}

#[derive(Clone, Debug)]
pub struct Part {
    pub id: Id,
    pub kind: PartKind,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub visible: bool,
    pub locked: bool,
    /// A button shown pressed (`set the hilite of ... to true`).
    pub hilite: bool,
    /// A button's picture: a PNG file name, looked for next to the stack file (see [`icon_path`]).
    pub icon: String,
    /// HyperCard's look: 0 transparent, 1 opaque, 2 rectangle, 3 round rect, 4 shadow, 5 check box,
    /// 6 radio, 7 scrolling, 8 standard, 9 default, 10 oval, 11 popup; 255 = not set (our text format).
    pub style: u8,
    /// A button shows its name.
    pub show_name: bool,
    /// A field's contents (for a background field: the default, see [`Card::bg_text`]).
    pub text: String,
    pub script: String,
}

impl Part {
    pub fn new(kind: PartKind, id: Id, name: &str, r: (i32, i32, i32, i32)) -> Self {
        Part { id, kind, name: name.into(), x: r.0, y: r.1, w: r.2, h: r.3, visible: true, locked: false, hilite: false, icon: String::new(), style: 255, show_name: true, text: String::new(), script: String::new() }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Background {
    pub id: Id,
    pub name: String,
    pub parts: Vec<Part>,
    pub script: String,
    /// The picture block (still compressed), see [`super::bitmap`].
    pub pic: Option<std::rc::Rc<Vec<u8>>>,
}

#[derive(Clone, Debug, Default)]
pub struct Card {
    pub id: Id,
    pub name: String,
    pub bg: usize,
    pub parts: Vec<Part>,
    pub script: String,
    /// The picture block (still compressed), see [`super::bitmap`].
    pub pic: Option<std::rc::Rc<Vec<u8>>>,
    /// What this card's copy of each background field holds, by part id.
    pub bg_text: HashMap<Id, String>,
}

#[derive(Clone, Debug)]
pub struct Stack {
    pub name: String,
    pub w: i32,
    pub h: i32,
    pub script: String,
    pub backgrounds: Vec<Background>,
    pub cards: Vec<Card>,
    /// Things the file reader left out or could not read (shown once when the stack opens).
    pub notes: Vec<String>,
    /// The folder the stack file is in (where icons are looked for).
    pub dir: Option<std::path::PathBuf>,
}

impl Default for Stack {
    fn default() -> Self {
        Stack { name: "Untitled".into(), w: 320, h: 154, script: String::new(), backgrounds: vec![], cards: vec![], notes: vec![], dir: None }
    }
}

/// An icon name is a plain file name: no folders, so a stack cannot reach other files.
pub fn icon_name_ok(n: &str) -> bool {
    !n.is_empty() && !n.contains(['/', '\\', ':']) && !n.starts_with('.')
}

/// Where the icon `name` of a stack in `dir` is: `dir/name`, else `dir/icons/name`.
pub fn icon_path(dir: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    if !icon_name_ok(name) {
        return None;
    }
    [dir.join(name), dir.join("icons").join(name)].into_iter().find(|p| p.is_file())
}

/// What a script is attached to; the key of every lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjId {
    Stack,
    Bg(usize),
    Card(usize),
    CardPart(usize, usize),
    BgPart(usize, usize),
}

impl Stack {
    pub fn part(&self, o: ObjId) -> Option<&Part> {
        match o {
            ObjId::CardPart(c, p) => self.cards.get(c)?.parts.get(p),
            ObjId::BgPart(b, p) => self.backgrounds.get(b)?.parts.get(p),
            _ => None,
        }
    }

    pub fn part_mut(&mut self, o: ObjId) -> Option<&mut Part> {
        match o {
            ObjId::CardPart(c, p) => self.cards.get_mut(c)?.parts.get_mut(p),
            ObjId::BgPart(b, p) => self.backgrounds.get_mut(b)?.parts.get_mut(p),
            _ => None,
        }
    }

    pub fn script_of(&self, o: ObjId) -> &str {
        match o {
            ObjId::Stack => &self.script,
            ObjId::Bg(b) => self.backgrounds.get(b).map_or("", |x| &x.script),
            ObjId::Card(c) => self.cards.get(c).map_or("", |x| &x.script),
            _ => self.part(o).map_or("", |p| &p.script),
        }
    }

    /// Every object that can have a script.
    pub fn objects(&self) -> Vec<ObjId> {
        let mut v = vec![ObjId::Stack];
        for (b, bg) in self.backgrounds.iter().enumerate() {
            v.push(ObjId::Bg(b));
            v.extend((0..bg.parts.len()).map(|p| ObjId::BgPart(b, p)));
        }
        for (c, card) in self.cards.iter().enumerate() {
            v.push(ObjId::Card(c));
            v.extend((0..card.parts.len()).map(|p| ObjId::CardPart(c, p)));
        }
        v
    }

    /// The text a field shows on card `card` (a background field keeps one text per card).
    pub fn field_text(&self, card: usize, o: ObjId) -> String {
        match o {
            ObjId::BgPart(_, _) => {
                let id = self.part(o).map_or(0, |p| p.id);
                match self.cards.get(card).and_then(|c| c.bg_text.get(&id)) {
                    Some(t) => t.clone(),
                    None => self.part(o).map(|p| p.text.clone()).unwrap_or_default(),
                }
            }
            _ => self.part(o).map(|p| p.text.clone()).unwrap_or_default(),
        }
    }

    pub fn set_field_text(&mut self, card: usize, o: ObjId, text: String) {
        match o {
            ObjId::BgPart(_, _) => {
                if let (Some(id), Some(c)) = (self.part(o).map(|p| p.id), self.cards.get_mut(card)) {
                    c.bg_text.insert(id, text);
                }
            }
            _ => {
                if let Some(p) = self.part_mut(o) {
                    p.text = text;
                }
            }
        }
    }

    /// The message-passing chain of an object while card `cur` is showing: itself, the card, the
    /// background, the stack.
    pub fn chain(&self, o: ObjId, cur: usize) -> Vec<ObjId> {
        let bg_of = |c: usize| self.cards.get(c).map_or(0, |x| x.bg);
        match o {
            ObjId::Stack => vec![ObjId::Stack],
            ObjId::Bg(_) => vec![o, ObjId::Stack],
            ObjId::Card(c) => vec![o, ObjId::Bg(bg_of(c)), ObjId::Stack],
            ObjId::CardPart(c, _) => vec![o, ObjId::Card(c), ObjId::Bg(bg_of(c)), ObjId::Stack],
            ObjId::BgPart(b, _) => vec![o, ObjId::Card(cur), ObjId::Bg(b), ObjId::Stack],
        }
    }
}

// ------------------------------------------------------------------ text format

fn tokens(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let cs: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i].is_whitespace() {
            i += 1;
        } else if cs[i] == '"' {
            i += 1;
            let mut s = String::new();
            loop {
                match cs.get(i) {
                    None => return Err("unterminated string".into()),
                    Some('"') => break,
                    Some('\\') => {
                        i += 1;
                        match cs.get(i) {
                            Some('n') => s.push('\n'),
                            Some(c) => s.push(*c),
                            None => return Err("unterminated string".into()),
                        }
                    }
                    Some(c) => s.push(*c),
                }
                i += 1;
            }
            i += 1;
            out.push(format!("\"{s}"));
        } else {
            let st = i;
            while i < cs.len() && !cs[i].is_whitespace() {
                i += 1;
            }
            out.push(cs[st..i].iter().collect());
        }
    }
    Ok(out)
}

fn quoted(t: &str) -> Option<&str> {
    t.strip_prefix('"')
}

#[derive(Clone, Copy)]
enum Cur {
    Stack,
    Bg,
    Card,
    Part(bool, usize),
}

impl Stack {
    /// Reads the `.hstack` text format. An error names the line.
    pub fn from_text(src: &str) -> Result<Stack, String> {
        let mut st = Stack::default();
        let mut cur = Cur::Stack;
        let mut next_id: Id = 1;
        let mut lines = src.lines().enumerate();
        while let Some((n, raw)) = lines.next() {
            let at = |m: String| format!("line {}: {m}", n + 1);
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "script:" {
                let mut body = String::new();
                let mut closed = false;
                for (_, l) in lines.by_ref() {
                    if l.trim() == "endscript" {
                        closed = true;
                        break;
                    }
                    body.push_str(l);
                    body.push('\n');
                }
                if !closed {
                    return Err(at("script: without endscript".into()));
                }
                let slot = match cur {
                    Cur::Stack => &mut st.script,
                    Cur::Bg => &mut st.backgrounds.last_mut().ok_or_else(|| at("no background".into()))?.script,
                    Cur::Card => &mut st.cards.last_mut().ok_or_else(|| at("no card".into()))?.script,
                    Cur::Part(false, p) => &mut st.cards.last_mut().ok_or_else(|| at("no card".into()))?.parts[p].script,
                    Cur::Part(true, p) => &mut st.backgrounds.last_mut().ok_or_else(|| at("no background".into()))?.parts[p].script,
                };
                *slot = body;
                continue;
            }
            let t = tokens(line).map_err(&at)?;
            let num = |i: usize| -> Result<i32, String> {
                t.get(i).and_then(|s| s.parse().ok()).ok_or_else(|| at(format!("a number was expected in '{line}'")))
            };
            let name = |i: usize| -> String { t.get(i).and_then(|s| quoted(s)).unwrap_or("").to_string() };
            match t[0].as_str() {
                "stack" => {
                    st.name = name(1);
                    if t.len() >= 4 {
                        st.w = num(2)?.clamp(32, 4096);
                        st.h = num(3)?.clamp(32, 4096);
                    }
                    cur = Cur::Stack;
                }
                "background" => {
                    st.backgrounds.push(Background { id: next_id, name: name(1), ..Default::default() });
                    next_id += 1;
                    cur = Cur::Bg;
                }
                "card" => {
                    if st.backgrounds.is_empty() {
                        st.backgrounds.push(Background { id: next_id, name: "Background".into(), ..Default::default() });
                        next_id += 1;
                    }
                    let mut bg = st.backgrounds.len() - 1;
                    if t.get(2).map(String::as_str) == Some("bg") {
                        let key = t.get(3).cloned().unwrap_or_default();
                        bg = match key.parse::<usize>() {
                            Ok(k) if k >= 1 && k <= st.backgrounds.len() => k - 1,
                            _ => st
                                .backgrounds
                                .iter()
                                .position(|b| quoted(&key).map_or(false, |q| b.name.eq_ignore_ascii_case(q)))
                                .ok_or_else(|| at(format!("no background {key}")))?,
                        };
                    }
                    st.cards.push(Card { id: next_id, name: name(1), bg, ..Default::default() });
                    next_id += 1;
                    cur = Cur::Card;
                }
                k @ ("button" | "field") => {
                    let kind = if k == "button" { PartKind::Button } else { PartKind::Field };
                    let mut p = Part::new(kind, 0, &name(1), (num(2)?, num(3)?, num(4)?, num(5)?));
                    let mut i = 6;
                    while i < t.len() {
                        match t[i].as_str() {
                            "hidden" => p.visible = false,
                            "locked" => p.locked = true,
                            "icon" => {
                                i += 1;
                                p.icon = t.get(i).and_then(|s| quoted(s)).ok_or_else(|| at("icon needs a file name".into()))?.to_string();
                                if !icon_name_ok(&p.icon) {
                                    return Err(at(format!("icon \"{}\": use a plain file name", p.icon)));
                                }
                            }
                            "text" => {
                                i += 1;
                                p.text = t.get(i).and_then(|s| quoted(s)).ok_or_else(|| at("text needs a string".into()))?.to_string();
                            }
                            other => return Err(at(format!("unknown option '{other}'"))),
                        }
                        i += 1;
                    }
                    if matches!(cur, Cur::Bg | Cur::Part(true, _)) {
                        let bg = st.backgrounds.last_mut().ok_or_else(|| at("no background".into()))?;
                        p.id = bg.parts.iter().map(|q| q.id).max().unwrap_or(0) + 1;
                        bg.parts.push(p);
                        cur = Cur::Part(true, bg.parts.len() - 1);
                    } else if matches!(cur, Cur::Card | Cur::Part(false, _)) {
                        let card = st.cards.last_mut().ok_or_else(|| at("no card".into()))?;
                        p.id = card.parts.iter().map(|q| q.id).max().unwrap_or(0) + 1;
                        card.parts.push(p);
                        cur = Cur::Part(false, card.parts.len() - 1);
                    } else {
                        return Err(at("a button or field needs a background or card before it".into()));
                    }
                }
                "bgtext" => {
                    let (fname, text) = (name(1), name(2));
                    let card = st.cards.last_mut().ok_or_else(|| at("bgtext needs a card".into()))?;
                    let id = st.backgrounds[card.bg]
                        .parts
                        .iter()
                        .find(|p| p.kind == PartKind::Field && p.name.eq_ignore_ascii_case(&fname))
                        .map(|p| p.id)
                        .ok_or_else(|| at(format!("no background field \"{fname}\"")))?;
                    card.bg_text.insert(id, text);
                }
                other => return Err(at(format!("unknown line '{other}'"))),
            }
        }
        if st.cards.is_empty() {
            return Err("the stack has no card".into());
        }
        Ok(st)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "stack \"Demo\" 320 154\nbackground \"Main\"\nfield \"title\" 0 0 100 16 locked text \"Hi\"\nscript:\non openCard\nend openCard\nendscript\ncard \"One\"\nbgtext \"title\" \"One!\"\nbutton \"Next\" 10 100 60 20\nscript:\non mouseUp\n go next\nend mouseUp\nendscript\ncard \"Two\"\n";

    #[test]
    fn reads_the_text_format() {
        let s = Stack::from_text(SRC).unwrap();
        assert_eq!((s.name.as_str(), s.w, s.h), ("Demo", 320, 154));
        assert_eq!(s.cards.len(), 2);
        assert_eq!(s.backgrounds[0].parts[0].name, "title");
        assert!(s.backgrounds[0].parts[0].script.contains("openCard"));
        assert!(s.cards[0].parts[0].script.contains("go next"));
        assert_eq!(s.field_text(0, ObjId::BgPart(0, 0)), "One!");
        assert_eq!(s.field_text(1, ObjId::BgPart(0, 0)), "Hi");
    }

    #[test]
    fn button_icons_are_plain_file_names() {
        let s = Stack::from_text("card \"a\"\nbutton \"b\" 0 0 20 20 icon \"pen.png\"\n").unwrap();
        assert_eq!(s.cards[0].parts[0].icon, "pen.png");
        assert!(Stack::from_text("card \"a\"\nbutton \"b\" 0 0 20 20 icon \"../x.png\"\n").unwrap_err().contains("plain file name"));
        assert!(icon_name_ok("a b.png") && !icon_name_ok("a/b.png") && !icon_name_ok(".hidden") && !icon_name_ok(""));
    }

    #[test]
    fn errors_name_the_line() {
        let e = Stack::from_text("stack \"x\"\nbogus 1\n").unwrap_err();
        assert!(e.contains("line 2"), "{e}");
        assert!(Stack::from_text("stack \"x\"\n").is_err());
        assert!(Stack::from_text("card \"a\"\nscript:\nx\n").unwrap_err().contains("endscript"));
    }

    #[test]
    fn the_message_chain_runs_part_card_background_stack() {
        let s = Stack::from_text(SRC).unwrap();
        assert_eq!(s.chain(ObjId::CardPart(0, 0), 0), vec![ObjId::CardPart(0, 0), ObjId::Card(0), ObjId::Bg(0), ObjId::Stack]);
        assert_eq!(s.chain(ObjId::BgPart(0, 0), 1), vec![ObjId::BgPart(0, 0), ObjId::Card(1), ObjId::Bg(0), ObjId::Stack]);
    }
}
