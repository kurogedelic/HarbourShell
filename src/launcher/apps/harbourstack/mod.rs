//! HarbourStack: a small HyperCard-style player. A stack of cards with buttons and fields, and
//! scripts in a limited HyperTalk ([`parse`], [`vm`]).
//!
//! Stacks are read from Harbour's text format ([`stack`], `.hstack`). Keys: Left / Right go to the
//! previous / next card, Up / Down pick a button, Return presses it; the pointer presses buttons
//! and picks fields to type in.

pub mod bitmap;
pub mod hc;
pub mod lex;
pub mod parse;
pub mod stack;
pub mod vm;

use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;

use crate::assets::AssetStore;
use crate::gfx::{Canvas, Rect};
use crate::grid;
use crate::keys::{Keycode, Mod};
use crate::launcher::app::{AppAction, Ctx, LauncherApp, Sizing};
use crate::launcher::dialogs::{NamePrompt, PromptResult};
use crate::launcher::widgets::{self, contains, draw_button, BtnState, MenuItem, PointerEvent, ScrollBar, HScrollBar};
use crate::ui;

use bitmap::Bitmap;
use stack::{ObjId, PartKind, Stack};
use vm::{Interp, Request, Run, World};

const DEMO: &str = include_str!("demo.hstack");
/// Instructions run per tick before the screen gets its turn.
const SLICE: usize = 4000;

enum Modal {
    Answer { lines: Vec<String>, buttons: Vec<String>, sel: usize },
    Ask(NamePrompt),
}

pub struct HarbourStackApp {
    w: World,
    interp: Interp,
    queue: VecDeque<(ObjId, &'static str)>,
    modal: Option<Modal>,
    error: Option<String>,
    scroll: (i32, i32),
    drag: (bool, bool),
    pressed: Option<ObjId>,
    focus: Option<ObjId>,
    editing: Option<ObjId>,
    source: Option<std::path::PathBuf>,
    /// Decoded pictures of the card showing: (card, its picture, its background's picture).
    pics: Option<(usize, Option<Rc<Bitmap>>, Option<Rc<Bitmap>>)>,
    /// Button icons already read (`None` = not found / not readable), by file name.
    icons: std::collections::HashMap<String, Option<crate::gfx::Image>>,
}

pub fn make() -> Box<dyn LauncherApp> {
    Box::new(HarbourStackApp::new(Stack::from_text(DEMO).expect("the built-in demo stack parses")))
}

/// Reads a stack file: a real HyperCard 2.x stack (its data fork) or Harbour's text format
/// (`.hstack`).
pub fn load_file(path: &Path) -> Result<Stack, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() > 8 && &bytes[4..8] == b"STAK" {
        // A real stack does not keep its name: the file's is the title.
        let mut s = hc::read(&bytes)?;
        if let Some(n) = path.file_name().and_then(|n| n.to_str()) {
            s.name = n.to_string();
        }
        s.dir = s.dir.or_else(|| path.parent().map(|p| p.to_path_buf()));
        return Ok(s);
    }
    match std::str::from_utf8(&bytes) {
        Ok(t) => Stack::from_text(t).map(|mut s| {
            s.dir = path.parent().map(|p| p.to_path_buf());
            s
        }),
        Err(_) => Err("This is not a stack file (HyperCard stacks must be unpacked first)".into()),
    }
}

impl HarbourStackApp {
    pub fn new(stack: Stack) -> Self {
        let mut a = HarbourStackApp {
            w: World::new(stack),
            interp: Interp::new(),
            queue: VecDeque::new(),
            modal: None,
            error: None,
            scroll: (0, 0),
            drag: (false, false),
            pressed: None,
            focus: None,
            editing: None,
            source: None,
            pics: None,
            icons: Default::default(),
        };
        a.error = a.w.stack.notes.first().map(|n| format!("Not shown: {n}"));
        a.queue.push_back((ObjId::Card(0), "openCard"));
        a.pump();
        a
    }

    pub fn world(&self) -> &World {
        &self.w
    }

    /// Runs queued messages and the running script for one slice.
    pub fn pump(&mut self) {
        for _ in 0..64 {
            if self.modal.is_some() {
                return;
            }
            if !self.interp.busy() {
                match self.queue.pop_front() {
                    Some((o, m)) => {
                        if let Err(e) = self.interp.dispatch(&self.w, o, m, vec![], false) {
                            self.error = Some(e);
                        }
                    }
                    None => return,
                }
            }
            match self.interp.run(&mut self.w, SLICE) {
                Run::Idle => {}
                Run::Running => return,
                Run::Wait(Request::Answer { msg, buttons }) => {
                    self.modal = Some(Modal::Answer { lines: wrap(&msg, 40), buttons, sel: 0 });
                    return;
                }
                Run::Wait(Request::Ask { msg, default }) => {
                    self.modal = Some(Modal::Ask(NamePrompt::new(&msg, &default)));
                    return;
                }
                Run::Error(e) => {
                    self.error = Some(e);
                    self.queue.clear();
                }
            }
        }
    }

    /// The pictures of the card showing, decoded once per card.
    fn pictures(&mut self) -> (Option<Rc<Bitmap>>, Option<Rc<Bitmap>>) {
        let cur = self.w.cur;
        if self.pics.as_ref().map_or(true, |p| p.0 != cur) {
            let mut decode = |b: &Option<Rc<Vec<u8>>>| -> Option<Rc<Bitmap>> {
                match bitmap::decode(b.as_ref()?) {
                    Ok(bm) => Some(Rc::new(bm)),
                    Err(e) => {
                        self.error = Some(format!("Picture: {e}"));
                        None
                    }
                }
            };
            let card = self.w.stack.cards[cur].pic.clone();
            let bg = self.w.stack.backgrounds[self.w.stack.cards[cur].bg].pic.clone();
            let (c, b) = (decode(&card), decode(&bg));
            self.pics = Some((cur, c, b));
        }
        let p = self.pics.as_ref().unwrap();
        (p.1.clone(), p.2.clone())
    }

    /// Reads the icons the buttons on this card name and have not been read yet.
    fn load_icons(&mut self) {
        let names: Vec<String> = self.cur_parts().into_iter().filter_map(|o| self.w.stack.part(o)).filter(|p| p.kind == PartKind::Button && !p.icon.is_empty()).map(|p| p.icon.clone()).collect();
        for n in names {
            if !self.icons.contains_key(&n) {
                let img = self.w.stack.dir.as_deref().and_then(|d| stack::icon_path(d, &n)).and_then(|p| crate::imgload::load_image(&p).ok());
                self.icons.insert(n, img);
            }
        }
    }

    fn busy(&self) -> bool {
        self.interp.busy() || !self.queue.is_empty() || self.modal.is_some()
    }

    fn goto(&mut self, c: usize) {
        self.w.visit(c);
        self.focus = None;
        self.editing = None;
        self.scroll = (0, 0);
        self.queue.push_back((ObjId::Card(c), "openCard"));
        self.pump();
    }

    fn cur_parts(&self) -> Vec<ObjId> {
        let c = self.w.cur;
        let bg = self.w.stack.cards[c].bg;
        let mut v: Vec<ObjId> = (0..self.w.stack.backgrounds[bg].parts.len()).map(|p| ObjId::BgPart(bg, p)).collect();
        v.extend((0..self.w.stack.cards[c].parts.len()).map(|p| ObjId::CardPart(c, p)));
        v
    }

    // ------------------------------------------------------------ layout

    fn full() -> Rect {
        Rect::new(0, grid::BAR_H, grid::sw() as u32, (grid::sh() - grid::BAR_H) as u32)
    }

    /// (view rect, vertical bar needed, horizontal bar needed)
    fn layout(&self) -> (Rect, bool, bool) {
        let f = Self::full();
        let sw = grid::scroll_w();
        let (mut v, mut h) = (false, false);
        for _ in 0..2 {
            let vw = f.width() as i32 - if v { sw } else { 0 };
            let vh = f.height() as i32 - if h { sw } else { 0 };
            v = self.w.stack.h > vh;
            h = self.w.stack.w > vw;
        }
        let vw = f.width() as i32 - if v { sw } else { 0 };
        let vh = f.height() as i32 - if h { sw } else { 0 };
        (Rect::new(f.x(), f.y(), vw as u32, vh as u32), v, h)
    }

    fn clamp_scroll(&mut self) {
        let (v, _, _) = self.layout();
        self.scroll.0 = self.scroll.0.clamp(0, (self.w.stack.w - v.width() as i32).max(0));
        self.scroll.1 = self.scroll.1.clamp(0, (self.w.stack.h - v.height() as i32).max(0));
    }

    /// Screen position of card pixel (0, 0).
    fn origin(&self) -> (i32, i32) {
        let (v, _, _) = self.layout();
        let ox = if self.w.stack.w < v.width() as i32 { v.x() + (v.width() as i32 - self.w.stack.w) / 2 } else { v.x() - self.scroll.0 };
        let oy = if self.w.stack.h < v.height() as i32 { v.y() + (v.height() as i32 - self.w.stack.h) / 2 } else { v.y() - self.scroll.1 };
        (ox, oy)
    }

    fn vbar(&self) -> ScrollBar {
        let (v, _, _) = self.layout();
        let sw = grid::scroll_w();
        ScrollBar::new(Rect::new(v.right(), grid::BAR_H, sw as u32, (Self::full().height() as i32 - sw).max(1) as u32), (self.w.stack.h as usize + 15) / 16, v.height() as usize / 16, self.scroll.1 as usize / 16)
    }

    fn hbar(&self) -> HScrollBar {
        let (v, _, _) = self.layout();
        let sw = grid::scroll_w();
        HScrollBar::new(Rect::new(0, v.bottom(), (Self::full().width() as i32 - sw).max(1) as u32, sw as u32), (self.w.stack.w as usize + 15) / 16, v.width() as usize / 16, self.scroll.0 as usize / 16)
    }

    pub fn part_rect(&self, o: ObjId) -> Option<Rect> {
        let p = self.w.stack.part(o)?;
        let (ox, oy) = self.origin();
        Some(Rect::new(ox + p.x, oy + p.y, p.w.max(1) as u32, p.h.max(1) as u32))
    }

    fn hit(&self, x: i32, y: i32) -> Option<ObjId> {
        let (v, _, _) = self.layout();
        if !contains(v, x, y) {
            return None;
        }
        self.cur_parts().into_iter().rev().find(|o| self.w.stack.part(*o).map_or(false, |p| p.visible) && self.part_rect(*o).map_or(false, |r| contains(r, x, y)))
    }

    fn focusable(&self) -> Vec<ObjId> {
        self.cur_parts().into_iter().filter(|o| self.w.stack.part(*o).map_or(false, |p| p.visible && p.kind == PartKind::Button)).collect()
    }

    fn press(&mut self, o: ObjId) {
        self.queue.push_back((o, "mouseDown"));
        self.queue.push_back((o, "mouseUp"));
        self.pump();
    }
}

fn wrap(s: &str, cols: usize) -> Vec<String> {
    let mut out = Vec::new();
    for para in s.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > cols {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        out.push(line);
    }
    out
}

fn answer_rects(lines: usize, buttons: &[String], fs: &crate::font::FontSystem) -> (Rect, Vec<Rect>) {
    let h = 40 + lines as i32 * 14 + 8;
    let w = 272;
    let card = Rect::new((grid::sw() - w) / 2, grid::BAR_H + (grid::sh() - grid::BAR_H - h) / 2, w as u32, h as u32);
    let mut x = card.right() - 12;
    let mut v = Vec::new();
    for b in buttons.iter().rev() {
        let bw = (fs.measure_display_text(b) + 20).max(56);
        x -= bw;
        v.push(Rect::new(x, card.bottom() - 32, bw as u32, 24));
        x -= 8;
    }
    v.reverse();
    (card, v)
}

impl LauncherApp for HarbourStackApp {
    fn sizing(&self) -> Sizing {
        Sizing::Flexible
    }

    fn resize_cell(&self) -> bool {
        true
    }

    /// A window the size of the card (real stacks are 512 x 342), so it shows whole when the desk
    /// has room; a bigger card than the desk scrolls.
    fn desk_size(&self) -> Option<(i32, i32)> {
        let (w, h) = (self.w.stack.w, self.w.stack.h);
        (w > 0 && h > 0).then_some((w, h + grid::BAR_H))
    }

    fn title(&self) -> String {
        self.w.stack.name.clone()
    }

    fn describe(&self) -> String {
        format!("HarbourStack \"{}\" card {} of {} (\"{}\")", self.w.stack.name, self.w.cur + 1, self.w.stack.cards.len(), self.w.stack.cards[self.w.cur].name)
    }

    fn help(&self) -> Vec<(String, String)> {
        let k = |a: &str, b: &str| (a.to_string(), b.to_string());
        vec![
            k("Left / Right", "Previous / next card"),
            k("Up / Down", "Pick a button"),
            k("Return", "Press the picked button"),
            k("Click", "Press a button, pick a field"),
            k("Typing", "Edit the picked field"),
            k("Esc", "Stop the script / leave the field"),
            k("Menu", "First card, Reload, Stop script"),
        ]
    }

    fn menu(&self) -> Vec<MenuItem> {
        vec![
            MenuItem::new("next", "Next card"),
            MenuItem::new("prev", "Previous card"),
            MenuItem::new("first", "First card"),
            MenuItem::new("stop", "Stop script"),
            MenuItem::new("reload", "Reload"),
        ]
    }

    fn menu_action(&mut self, id: &str, _ctx: &Ctx) -> AppAction {
        let n = self.w.stack.cards.len();
        match id {
            "next" => self.goto((self.w.cur + 1) % n),
            "prev" => self.goto((self.w.cur + n - 1) % n),
            "first" => self.goto(0),
            "stop" => {
                self.interp.abort();
                self.queue.clear();
                self.modal = None;
            }
            "reload" => {
                let s = match &self.source {
                    Some(p) => load_file(p),
                    None => Stack::from_text(DEMO),
                };
                match s {
                    Ok(s) => {
                        let src = self.source.take();
                        *self = HarbourStackApp::new(s);
                        self.source = src;
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            _ => {}
        }
        AppAction::None
    }

    fn open_path(&mut self, path: &Path) -> Result<(), String> {
        let s = load_file(path)?;
        let own_format = !std::fs::read(path).map_or(false, |b| b.len() > 8 && &b[4..8] == b"STAK");
        *self = HarbourStackApp::new(s);
        self.source = Some(path.to_path_buf());
        // A stack of our own text format has no reason for script errors: say so. A real HyperCard
        // stack always uses commands this player lacks; those stop only when they are reached.
        if own_format {
            self.error = self.w.script_errors().into_iter().next().map(|e| format!("Script error: {e}"));
        }
        Ok(())
    }

    fn request_close(&mut self) -> bool {
        true
    }

    fn tick(&mut self, _ctx: &Ctx) -> bool {
        if self.modal.is_none() && (self.interp.busy() || !self.queue.is_empty()) {
            self.pump();
            return true;
        }
        false
    }

    fn key(&mut self, key: Keycode, _mods: Mod, _repeat: bool, _ctx: &Ctx) -> AppAction {
        // A dialog from a script takes every key.
        match &mut self.modal {
            Some(Modal::Answer { buttons, sel, .. }) => {
                match crate::platform::keys::arrow_alias(key) {
                    Keycode::Left => *sel = sel.saturating_sub(1),
                    Keycode::Right => *sel = (*sel + 1).min(buttons.len() - 1),
                    Keycode::Return | Keycode::KpEnter => {
                        let name = buttons[*sel].clone();
                        self.modal = None;
                        self.interp.reply(&mut self.w, Some(name));
                        self.pump();
                    }
                    Keycode::Escape => {
                        self.modal = None;
                        self.interp.abort();
                        self.queue.clear();
                    }
                    _ => {}
                }
                return AppAction::None;
            }
            Some(Modal::Ask(p)) => {
                match p.key(key) {
                    Some(PromptResult::Ok(t)) => {
                        self.modal = None;
                        self.interp.reply(&mut self.w, Some(t));
                        self.pump();
                    }
                    Some(PromptResult::Cancel) => {
                        self.modal = None;
                        self.interp.reply(&mut self.w, None);
                        self.pump();
                    }
                    None => {}
                }
                return AppAction::None;
            }
            None => {}
        }
        self.error = None;
        if key == Keycode::Escape {
            if self.interp.busy() {
                self.interp.abort();
                self.queue.clear();
                return AppAction::None;
            }
            if self.editing.take().is_some() {
                return AppAction::None;
            }
            return AppAction::Quit;
        }
        if let Some(o) = self.editing {
            if key == Keycode::Backspace {
                let mut t = self.w.stack.field_text(self.w.cur, o);
                t.pop();
                let c = self.w.cur;
                self.w.stack.set_field_text(c, o, t);
            } else if matches!(key, Keycode::Return | Keycode::KpEnter) {
                let mut t = self.w.stack.field_text(self.w.cur, o);
                t.push('\n');
                let c = self.w.cur;
                self.w.stack.set_field_text(c, o, t);
            }
            return AppAction::None;
        }
        if self.busy() {
            return AppAction::None;
        }
        let n = self.w.stack.cards.len();
        let list = self.focusable();
        match crate::platform::keys::arrow_alias(key) {
            Keycode::Right | Keycode::PageDown => self.goto((self.w.cur + 1) % n),
            Keycode::Left | Keycode::PageUp => self.goto((self.w.cur + n - 1) % n),
            Keycode::Down if !list.is_empty() => {
                let i = self.focus.and_then(|f| list.iter().position(|o| *o == f)).map_or(0, |i| (i + 1) % list.len());
                self.focus = Some(list[i]);
            }
            Keycode::Up if !list.is_empty() => {
                let i = self.focus.and_then(|f| list.iter().position(|o| *o == f)).map_or(list.len() - 1, |i| (i + list.len() - 1) % list.len());
                self.focus = Some(list[i]);
            }
            Keycode::Return | Keycode::KpEnter => {
                if let Some(o) = self.focus {
                    self.press(o);
                }
            }
            _ => {}
        }
        AppAction::None
    }

    fn text(&mut self, text: &str, _ctx: &Ctx) -> AppAction {
        if let Some(Modal::Ask(p)) = &mut self.modal {
            p.text(text);
            return AppAction::None;
        }
        if let (Some(o), None) = (self.editing, &self.modal) {
            let mut t = self.w.stack.field_text(self.w.cur, o);
            t.extend(text.chars().filter(|c| !c.is_control()));
            let c = self.w.cur;
            self.w.stack.set_field_text(c, o, t);
        }
        AppAction::None
    }

    fn pointer(&mut self, ev: PointerEvent, ctx: &Ctx) -> AppAction {
        if let Some(m) = &mut self.modal {
            if let PointerEvent::Down { x, y, button: 0, .. } = ev {
                match m {
                    Modal::Answer { lines, buttons, .. } => {
                        let (_, rects) = answer_rects(lines.len(), buttons, ctx.fs);
                        if let Some(i) = rects.iter().position(|r| contains(*r, x, y)) {
                            let name = buttons[i].clone();
                            self.modal = None;
                            self.interp.reply(&mut self.w, Some(name));
                            self.pump();
                        }
                    }
                    Modal::Ask(p) => match p.click(x, y) {
                        Some(PromptResult::Ok(t)) => {
                            self.modal = None;
                            self.interp.reply(&mut self.w, Some(t));
                            self.pump();
                        }
                        Some(PromptResult::Cancel) => {
                            self.modal = None;
                            self.interp.reply(&mut self.w, None);
                            self.pump();
                        }
                        None => {}
                    },
                }
            }
            return AppAction::None;
        }
        match ev {
            PointerEvent::Wheel { dy, .. } => {
                self.scroll.1 -= dy * 16;
                self.clamp_scroll();
            }
            PointerEvent::Down { x, y, button: 0, .. } => {
                self.error = None;
                if let Some((off, d)) = self.vbar().press(x, y) {
                    self.scroll.1 = off as i32 * 16;
                    self.drag.0 = d;
                    self.clamp_scroll();
                } else if let Some((off, d)) = self.hbar().press(x, y) {
                    self.scroll.0 = off as i32 * 16;
                    self.drag.1 = d;
                    self.clamp_scroll();
                } else if !self.busy() {
                    let hit = self.hit(x, y);
                    self.editing = hit.filter(|o| self.w.stack.part(*o).map_or(false, |p| p.kind == PartKind::Field && !p.locked));
                    self.focus = hit.filter(|o| self.w.stack.part(*o).map_or(false, |p| p.kind == PartKind::Button));
                    let target = hit.unwrap_or(ObjId::Card(self.w.cur));
                    self.pressed = Some(target);
                    self.queue.push_back((target, "mouseDown"));
                    self.pump();
                }
            }
            PointerEvent::Drag { y, .. } if self.drag.0 => {
                self.scroll.1 = self.vbar().offset_for_y(y) as i32 * 16;
                self.clamp_scroll();
            }
            PointerEvent::Drag { x, .. } if self.drag.1 => {
                self.scroll.0 = self.hbar().offset_for_x(x) as i32 * 16;
                self.clamp_scroll();
            }
            PointerEvent::Up { x, y, button: 0 } => {
                self.drag = (false, false);
                if let Some(p) = self.pressed.take() {
                    let now = self.hit(x, y).unwrap_or(ObjId::Card(self.w.cur));
                    if now == p {
                        self.queue.push_back((p, "mouseUp"));
                        self.pump();
                    }
                }
            }
            _ => {}
        }
        AppAction::None
    }

    fn draw(&mut self, c: &mut Canvas, _assets: &mut AssetStore, ctx: &Ctx) {
        let (tm, fs) = (ctx.tm, ctx.fs);
        let ink = tm.get_color("foreground");
        let paper = tm.get_color("widget_face_active");
        self.clamp_scroll();
        ui::fill_rect(c, Self::full(), tm.get_color("home_bg"));
        let (view, vneed, hneed) = self.layout();
        let (ox, oy) = self.origin();
        let card = Rect::new(ox, oy, self.w.stack.w as u32, self.w.stack.h as u32);
        let prev = c.clip_rect();
        c.set_clip_rect(view);
        ui::fill_rect(c, card, paper);
        let (cpic, bpic) = self.pictures();
        for bm in [bpic, cpic].into_iter().flatten() {
            // Only the rows and columns that are in view.
            let (y0, y1) = ((view.y() - oy).max(0) as usize, ((view.bottom() - oy).max(0) as usize).min(bm.h));
            let (x0, x1) = ((view.x() - ox).max(0) as usize, ((view.right() - ox).max(0) as usize).min(bm.w));
            for y in y0..y1 {
                for (x, len, black) in bm.runs(y, x0, x1) {
                    ui::fill_rect(c, Rect::new(ox + x as i32, oy + y as i32, len as u32, 1), if black { ink } else { paper });
                }
            }
        }
        self.load_icons();
        for o in self.cur_parts() {
            let Some(p) = self.w.stack.part(o) else { continue };
            if !p.visible {
                continue;
            }
            let r = self.part_rect(o).unwrap();
            match p.kind {
                PartKind::Button => {
                    let st = BtnState { pressed: self.pressed == Some(o) || p.hilite, hover: self.focus == Some(o), ..Default::default() };
                    match self.icons.get(&p.icon).and_then(|i| i.as_ref()) {
                        Some(img) if !p.icon.is_empty() => widgets::draw_image_button(c, tm, r, img, st),
                        // A transparent or opaque button has no frame: the card's picture is its look.
                        _ if matches!(p.style, 0 | 1) => {
                            if p.style == 1 {
                                ui::fill_rect(c, r, paper);
                            }
                            let pressed = st.pressed;
                            if pressed {
                                ui::fill_rect(c, r, ink);
                            }
                            let name = if p.show_name { p.name.as_str() } else { "" };
                            if !name.is_empty() {
                                let w = fs.measure_text(name);
                                fs.draw_text(c, r.x() + (r.width() as i32 - w) / 2, widgets::text_origin(r.y() + (r.height() as i32 - 16) / 2, 16), name, if pressed { paper } else { ink });
                            }
                        }
                        _ => draw_button(c, fs, tm, r, if p.show_name { &p.name } else { "" }, st),
                    }
                }
                PartKind::Field => {
                    // Transparent fields let the picture show; opaque ones cover it; the rest have a frame.
                    if p.style != 0 {
                        ui::fill_rect(c, r, paper);
                    }
                    if p.style != 0 && p.style != 1 {
                        ui::draw_rect(c, r, ink);
                    }
                    let inner = Rect::new(r.x() + 1, r.y() + 1, r.width().saturating_sub(2), r.height().saturating_sub(2));
                    let keep = c.clip_rect();
                    c.set_clip_rect(inner);
                    let text = self.w.stack.field_text(self.w.cur, o);
                    let mut y = r.y() + 3;
                    let cols = ((r.width() as i32 - 8) / 6).max(1) as usize;
                    for l in wrap(&text, cols) {
                        fs.draw_text(c, r.x() + 4, y, &l, ink);
                        y += 14;
                    }
                    if self.editing == Some(o) {
                        ui::draw_rect(c, Rect::new(r.x() + 1, r.y() + 1, r.width() - 2, r.height() - 2), ink);
                    }
                    c.set_clip_rect(keep);
                }
            }
        }
        ui::draw_rect(c, card, ink);
        c.set_clip_rect(prev);
        if vneed {
            self.vbar().draw(c, tm, self.drag.0.then_some(widgets::SbPart::Thumb));
        }
        if hneed {
            self.hbar().draw(c, tm, self.drag.1.then_some(widgets::SbPart::Thumb));
        }
        // Message box / error line along the bottom.
        let note = self.error.as_ref().map(|e| (format!("! {e}"), true)).or_else(|| (!self.w.msg.is_empty()).then(|| (self.w.msg.clone(), false)));
        if let Some((t, bad)) = note {
            let r = Rect::new(view.x(), view.bottom() - 16, view.width(), 16);
            ui::fill_rect(c, r, if bad { ink } else { paper });
            ui::draw_rect(c, r, ink);
            let t = crate::chrome::fit_text(fs, t.lines().next().unwrap_or(""), r.width() as i32 - 8);
            fs.draw_text(c, r.x() + 4, widgets::text_origin(r.y(), 16), &t, if bad { paper } else { ink });
        }
        match &self.modal {
            Some(Modal::Answer { lines, buttons, sel }) => {
                let (card, rects) = answer_rects(lines.len(), buttons, fs);
                widgets::draw_panel(c, tm, card);
                for (i, l) in lines.iter().enumerate() {
                    fs.draw_text(c, card.x() + 14, card.y() + 12 + i as i32 * 14, l, ink);
                }
                for (i, (r, b)) in rects.iter().zip(buttons).enumerate() {
                    draw_button(c, fs, tm, *r, b, BtnState { default: i == *sel, ..Default::default() });
                }
            }
            Some(Modal::Ask(p)) => p.draw(c, fs, tm),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests;
