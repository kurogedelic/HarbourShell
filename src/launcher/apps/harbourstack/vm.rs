//! The HyperTalk interpreter: runs the compiled handlers of [`super::parse`] against a
//! [`World`] (the stack, the card showing, the globals). It can stop at `answer` / `ask`
//! ([`Run::Wait`]) and carry on with [`Interp::reply`]; long scripts run in slices
//! ([`Run::Running`]) so the screen stays alive.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::parse::*;
use super::stack::{ObjId, PartKind, Stack};

pub struct World {
    pub stack: Stack,
    pub cur: usize,
    pub globals: HashMap<String, String>,
    /// The message box: what `put x` without a place writes.
    pub msg: String,
    pub result: String,
    pub item_delim: String,
    /// Cards left by `go`, for `go back`.
    pub history: Vec<usize>,
    pub scripts: HashMap<ObjId, Rc<Script>>,
    rng: u64,
}

impl World {
    pub fn new(stack: Stack) -> World {
        let scripts = stack.objects().into_iter().map(|o| (o, Rc::new(parse_script(stack.script_of(o))))).collect();
        World { stack, cur: 0, globals: HashMap::new(), msg: String::new(), result: String::new(), item_delim: ",".into(), history: Vec::new(), scripts, rng: 0x9E37_79B9_7F4A_7C15 }
    }

    /// Script errors found when the stack was read, with the object they are in.
    pub fn script_errors(&self) -> Vec<String> {
        let mut v = Vec::new();
        for o in self.stack.objects() {
            if let Some(s) = self.scripts.get(&o) {
                for e in &s.errors {
                    v.push(format!("{}: line {}: {}", self.describe(o), e.line, e.msg));
                }
            }
        }
        v
    }

    pub fn describe(&self, o: ObjId) -> String {
        match o {
            ObjId::Stack => "stack".into(),
            ObjId::Bg(b) => format!("background {}", b + 1),
            ObjId::Card(c) => format!("card {}", c + 1),
            _ => format!("{} \"{}\"", if self.stack.part(o).map_or(false, |p| p.kind == PartKind::Button) { "button" } else { "field" }, self.stack.part(o).map_or("", |p| &p.name)),
        }
    }

    /// Show card `c`, remembering the one left (for `go back`).
    pub fn visit(&mut self, c: usize) {
        if c != self.cur {
            self.history.push(self.cur);
            if self.history.len() > 100 {
                self.history.remove(0);
            }
            self.cur = c;
        }
    }

    fn rand(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Answer { msg: String, buttons: Vec<String> },
    Ask { msg: String, default: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    Idle,
    Running,
    Wait(Request),
    Error(String),
}

struct Frame {
    script: Rc<Script>,
    h: usize,
    pc: usize,
    me: ObjId,
    chain: Vec<ObjId>,
    pos: usize,
    locals: HashMap<String, String>,
    gdecl: HashSet<String>,
    args: Vec<String>,
    func: bool,
}

#[derive(Default)]
pub struct Interp {
    frames: Vec<Frame>,
    waiting: Option<Request>,
    ret: String,
}

type R<T> = Result<T, String>;

const SYSTEM: &[&str] = &["mouseup", "mousedown", "opencard", "closecard", "openstack", "closestack", "idle", "mouseenter", "mouseleave", "mousestilldown", "keydown", "arrowkey"];

pub fn is_system(name: &str) -> bool {
    SYSTEM.contains(&name.to_ascii_lowercase().as_str())
}

// ------------------------------------------------------------------ values

pub fn num(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok().filter(|f| f.is_finite())
}

pub fn fmt_num(f: f64) -> String {
    if f == f.trunc() && f.abs() < 1e15 {
        return format!("{}", f as i64);
    }
    let s = format!("{:.10}", f);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn to_bool(s: &str) -> R<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("true or false was expected, not \"{s}\"")),
    }
}

fn b(v: bool) -> String {
    if v { "true" } else { "false" }.into()
}

fn need_num(s: &str) -> R<f64> {
    num(s).ok_or_else(|| format!("a number was expected, not \"{s}\""))
}

fn split(kind: ChunkKind, s: &str, delim: &str) -> Vec<String> {
    match kind {
        ChunkKind::Char => s.chars().map(|c| c.to_string()).collect(),
        ChunkKind::Word => s.split_whitespace().map(str::to_string).collect(),
        ChunkKind::Item => s.split(delim).map(|x| x.trim_start().to_string()).collect(),
        ChunkKind::Line => s.split('\n').map(str::to_string).collect(),
    }
}

fn join(kind: ChunkKind, v: &[String], delim: &str) -> String {
    match kind {
        ChunkKind::Char => v.concat(),
        ChunkKind::Word => v.join(" "),
        ChunkKind::Item => v.join(delim),
        ChunkKind::Line => v.join("\n"),
    }
}

fn index(w: &mut World, s: &str, n: usize) -> R<i64> {
    Ok(match s.trim().to_ascii_lowercase().as_str() {
        "last" => n as i64,
        "middle" => (n as i64 + 1) / 2,
        "any" => 1 + (w.rand() % n.max(1) as u64) as i64,
        other => need_num(other)? as i64,
    })
}

// ------------------------------------------------------------------ interpreter

impl Interp {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn busy(&self) -> bool {
        !self.frames.is_empty()
    }

    pub fn abort(&mut self) {
        self.frames.clear();
        self.waiting = None;
    }

    /// Send message `msg` to `target`: runs the first handler found going up the hierarchy.
    /// `strict`: a message nobody handles is an error (a command), else it is just dropped.
    pub fn dispatch(&mut self, w: &World, target: ObjId, msg: &str, args: Vec<String>, strict: bool) -> R<bool> {
        let chain = w.stack.chain(target, w.cur);
        if self.start_from(w, chain, 0, msg, args)? {
            return Ok(true);
        }
        if strict && !is_system(msg) {
            return Err(format!("Can't understand \"{msg}\""));
        }
        Ok(false)
    }

    fn start_from(&mut self, w: &World, chain: Vec<ObjId>, from: usize, msg: &str, args: Vec<String>) -> R<bool> {
        for pos in from..chain.len() {
            let Some(s) = w.scripts.get(&chain[pos]) else { continue };
            if let Some(h) = s.find(msg, false) {
                if self.frames.len() > 200 {
                    return Err("handlers are nested too deeply".into());
                }
                let mut locals = HashMap::new();
                for (p, a) in s.handlers[h].params.iter().zip(args.iter()) {
                    locals.insert(p.to_ascii_lowercase(), a.clone());
                }
                self.frames.push(Frame { script: s.clone(), h, pc: 0, me: chain[pos], chain, pos, locals, gdecl: HashSet::new(), args, func: false });
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Carry on after an `answer` / `ask`: the button's name or the typed text (`None` = Cancel).
    pub fn reply(&mut self, w: &mut World, text: Option<String>) {
        let Some(req) = self.waiting.take() else { return };
        let it = match (&req, &text) {
            (Request::Ask { .. }, None) => {
                w.result = "Cancel".into();
                String::new()
            }
            (_, Some(t)) => {
                w.result = String::new();
                t.clone()
            }
            (_, None) => String::new(),
        };
        if let Some(f) = self.frames.last_mut() {
            f.locals.insert("it".into(), it);
        }
    }

    pub fn run(&mut self, w: &mut World, budget: usize) -> Run {
        if let Some(r) = &self.waiting {
            return Run::Wait(r.clone());
        }
        for _ in 0..budget {
            if self.frames.is_empty() {
                return Run::Idle;
            }
            match self.step(w) {
                Ok(None) => {}
                Ok(Some(req)) => {
                    self.waiting = Some(req.clone());
                    return Run::Wait(req);
                }
                Err(e) => {
                    self.frames.clear();
                    return Run::Error(e);
                }
            }
        }
        if self.frames.is_empty() { Run::Idle } else { Run::Running }
    }

    fn step(&mut self, w: &mut World) -> R<Option<Request>> {
        let (script, h, pc) = {
            let f = self.frames.last().unwrap();
            (f.script.clone(), f.h, f.pc)
        };
        let hd = &script.handlers[h];
        if pc >= hd.code.len() {
            self.finish_frame(w, None);
            return Ok(None);
        }
        self.frames.last_mut().unwrap().pc = pc + 1;
        let line = hd.lines.get(pc).copied().unwrap_or(0);
        self.exec(w, &hd.code[pc]).map_err(|e| format!("{} (line {}): {}", hd.name, line, e))
    }

    /// End a handler. `value` is what `return` gave; falling off the end or `exit` leave
    /// `the result` alone (and a function that does so returns empty).
    fn finish_frame(&mut self, w: &mut World, value: Option<String>) {
        let f = self.frames.pop().unwrap();
        if f.func {
            self.ret = value.unwrap_or_default();
        } else if let Some(v) = value {
            w.result = v;
        }
    }

    fn exec(&mut self, w: &mut World, ins: &Ins) -> R<Option<Request>> {
        match ins {
            Ins::Fail(m) => return Err(m.clone()),
            // Sound, pauses, screen effects and the menu bar do nothing here: a button that plays a
            // note or builds a menu still does the rest of its job.
            Ins::Unsupported(n) if is_harmless(n) => {}
            Ins::Unsupported(n) => return Err(format!("\"{n}\" is not supported yet")),
            Ins::Jmp(t) => self.frames.last_mut().unwrap().pc = *t,
            Ins::JmpIfNot(c, t) => {
                let v = self.eval(w, c)?;
                if !to_bool(&v)? {
                    self.frames.last_mut().unwrap().pc = *t;
                }
            }
            Ins::Get(e) => {
                let v = self.eval(w, e)?;
                self.set_var(w, "it", v);
            }
            Ins::Global(names) => {
                let f = self.frames.last_mut().unwrap();
                for n in names {
                    let k = n.to_ascii_lowercase();
                    f.gdecl.insert(k.clone());
                    w.globals.entry(k).or_default();
                }
            }
            Ins::Put { e, mode, dest } => {
                let v = self.eval(w, e)?;
                self.write(w, dest, v, *mode)?;
            }
            Ins::Set { prop, obj, e } => {
                let v = self.eval(w, e)?;
                self.set_prop(w, prop, obj.as_ref(), v)?;
            }
            Ins::Go(r) => {
                let o = self.resolve(w, r)?;
                if let ObjId::Card(c) = o {
                    w.visit(c);
                    self.dispatch(w, ObjId::Card(c), "openCard", vec![], false)?;
                }
            }
            Ins::GoBack => {
                if let Some(c) = w.history.pop() {
                    w.cur = c;
                    self.dispatch(w, ObjId::Card(c), "openCard", vec![], false)?;
                }
            }
            Ins::ShowHide(r, show) => {
                let o = self.resolve(w, r)?;
                match w.stack.part_mut(o) {
                    Some(p) => p.visible = *show,
                    None => return Err("only buttons and fields can be shown or hidden".into()),
                }
            }
            Ins::Answer { msg, btns } => {
                if self.in_function() {
                    return Err("answer cannot be used inside a function".into());
                }
                let msg = self.eval(w, msg)?;
                let mut buttons = Vec::new();
                for e in btns {
                    buttons.push(self.eval(w, e)?);
                }
                if buttons.is_empty() {
                    buttons.push("OK".into());
                }
                return Ok(Some(Request::Answer { msg, buttons }));
            }
            Ins::Ask { msg, def } => {
                if self.in_function() {
                    return Err("ask cannot be used inside a function".into());
                }
                let msg = self.eval(w, msg)?;
                let default = match def {
                    Some(d) => self.eval(w, d)?,
                    None => String::new(),
                };
                return Ok(Some(Request::Ask { msg, default }));
            }
            Ins::Send { msg, to } => {
                let text = self.eval(w, msg)?;
                let target = match to {
                    Some(r) => self.resolve(w, r)?,
                    None => self.frames.last().unwrap().me,
                };
                let (code, lines) = parse_command(&text).map_err(|e| format!("send \"{text}\": {}", e.msg))?;
                if let [Ins::Call(name, args)] = &code[..] {
                    let mut vals = Vec::new();
                    for a in args {
                        vals.push(self.eval(w, a)?);
                    }
                    self.dispatch(w, target, name, vals, true)?;
                } else {
                    let hd = Handler { name: "send".into(), is_func: false, params: vec![], code, lines };
                    let script = Rc::new(Script { handlers: vec![hd], errors: vec![] });
                    let chain = w.stack.chain(target, w.cur);
                    self.frames.push(Frame { script, h: 0, pc: 0, me: target, chain, pos: 0, locals: HashMap::new(), gdecl: HashSet::new(), args: vec![], func: false });
                }
            }
            Ins::Call(name, args) => {
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.eval(w, a)?);
                }
                let me = self.frames.last().unwrap().me;
                self.dispatch(w, me, name, vals, true)?;
            }
            Ins::Pass(name) => {
                let f = self.frames.pop().unwrap();
                let found = self.start_from(w, f.chain.clone(), f.pos + 1, name, f.args.clone())?;
                if !found && !is_system(name) {
                    return Err(format!("Can't understand \"{name}\""));
                }
            }
            Ins::Return(e) => {
                let v = match e {
                    Some(e) => self.eval(w, e)?,
                    None => String::new(),
                };
                self.finish_frame(w, Some(v));
            }
            Ins::ExitHandler => self.finish_frame(w, None),
            Ins::ExitAll => self.frames.clear(),
        }
        Ok(None)
    }

    fn in_function(&self) -> bool {
        self.frames.iter().any(|f| f.func)
    }

    // -------------------------------------------------------------- variables

    fn get_var(&self, w: &World, name: &str) -> Option<String> {
        let k = name.to_ascii_lowercase();
        let f = self.frames.last()?;
        if f.gdecl.contains(&k) {
            return w.globals.get(&k).cloned();
        }
        f.locals.get(&k).cloned()
    }

    fn set_var(&mut self, w: &mut World, name: &str, v: String) {
        let k = name.to_ascii_lowercase();
        let f = self.frames.last_mut().unwrap();
        if f.gdecl.contains(&k) {
            w.globals.insert(k, v);
        } else {
            f.locals.insert(k, v);
        }
    }

    // -------------------------------------------------------------- objects

    fn resolve(&mut self, w: &mut World, r: &ObjRef) -> R<ObjId> {
        match r {
            ObjRef::Me => Ok(self.frames.last().unwrap().me),
            ObjRef::Target => Ok(self.frames.last().unwrap().chain[0]),
            ObjRef::Msg => Err("the message box is not an object scripts can address".into()),
            ObjRef::Stack => Ok(ObjId::Stack),
            ObjRef::CardIn(sel, bgsel) => {
                let bg = match bgsel {
                    None => w.stack.cards[w.cur].bg,
                    Some(s) => {
                        let n = w.stack.backgrounds.len();
                        let cur = w.stack.cards[w.cur].bg;
                        let ids: Vec<(u32, String)> = w.stack.backgrounds.iter().map(|c| (c.id, c.name.clone())).collect();
                        self.pick(w, s, n, cur, &ids, "background")?
                    }
                };
                let list: Vec<usize> = (0..w.stack.cards.len()).filter(|i| w.stack.cards[*i].bg == bg).collect();
                let ids: Vec<(u32, String)> = list.iter().map(|i| (w.stack.cards[*i].id, w.stack.cards[*i].name.clone())).collect();
                let cur = list.iter().position(|i| *i == w.cur).unwrap_or(0);
                let k = self.pick(w, sel, list.len(), cur, &ids, "card")?;
                Ok(ObjId::Card(list[k]))
            }
            ObjRef::Card(sel) => {
                let n = w.stack.cards.len();
                let cur = w.cur;
                let ids: Vec<(u32, String)> = w.stack.cards.iter().map(|c| (c.id, c.name.clone())).collect();
                Ok(ObjId::Card(self.pick(w, sel, n, cur, &ids, "card")?))
            }
            ObjRef::Bkgnd(sel) => {
                let n = w.stack.backgrounds.len();
                let cur = w.stack.cards[w.cur].bg;
                let ids: Vec<(u32, String)> = w.stack.backgrounds.iter().map(|c| (c.id, c.name.clone())).collect();
                Ok(ObjId::Bg(self.pick(w, sel, n, cur, &ids, "background")?))
            }
            ObjRef::Part { kind, layer, sel } => {
                let pk = if *kind == PartK::Button { PartKind::Button } else { PartKind::Field };
                let layer = layer.unwrap_or(if pk == PartKind::Button { Layer::Card } else { Layer::Bkgnd });
                let bg = w.stack.cards[w.cur].bg;
                let parts = if layer == Layer::Card { &w.stack.cards[w.cur].parts } else { &w.stack.backgrounds[bg].parts };
                let list: Vec<(usize, u32, String)> = parts.iter().enumerate().filter(|(_, p)| p.kind == pk).map(|(i, p)| (i, p.id, p.name.clone())).collect();
                let ids: Vec<(u32, String)> = list.iter().map(|(_, id, n)| (*id, n.clone())).collect();
                let k = self.pick(w, sel, list.len(), 0, &ids, if pk == PartKind::Button { "button" } else { "field" })?;
                let pi = list[k].0;
                Ok(if layer == Layer::Card { ObjId::CardPart(w.cur, pi) } else { ObjId::BgPart(bg, pi) })
            }
        }
    }

    fn pick(&mut self, w: &mut World, sel: &Sel, n: usize, cur: usize, ids: &[(u32, String)], what: &str) -> R<usize> {
        let missing = |d: &str| format!("There is no {what} {d}");
        if n == 0 {
            return Err(missing(""));
        }
        match sel {
            Sel::Ord(o) => Ok(match o {
                Ord::This => cur,
                Ord::Next => (cur + 1) % n,
                Ord::Prev => (cur + n - 1) % n,
                Ord::First => 0,
                Ord::Last => n - 1,
                Ord::Any => (w.rand() % n as u64) as usize,
            }),
            Sel::Id(e) => {
                let v = self.eval(w, e)?;
                let id = need_num(&v)? as u32;
                ids.iter().position(|(i, _)| *i == id).ok_or_else(|| missing(&format!("id {id}")))
            }
            Sel::Expr(e) => {
                let v = self.eval(w, e)?;
                match num(&v) {
                    Some(k) if k >= 1.0 && (k as usize) <= n => Ok(k as usize - 1),
                    Some(k) => Err(missing(&fmt_num(k))),
                    None => ids.iter().position(|(_, nm)| nm.eq_ignore_ascii_case(&v)).ok_or_else(|| missing(&format!("\"{v}\""))),
                }
            }
        }
    }

    fn obj_text(&self, w: &World, o: ObjId) -> R<String> {
        match o {
            ObjId::CardPart(_, _) | ObjId::BgPart(_, _) => {
                let p = w.stack.part(o).ok_or("that part is gone")?;
                Ok(if p.kind == PartKind::Field { w.stack.field_text(w.cur, o) } else { p.name.clone() })
            }
            ObjId::Card(c) => Ok(w.stack.cards[c].name.clone()),
            ObjId::Bg(b) => Ok(w.stack.backgrounds[b].name.clone()),
            ObjId::Stack => Ok(w.stack.name.clone()),
        }
    }

    fn get_prop(&mut self, w: &mut World, prop: &str, obj: Option<&ObjRef>) -> R<String> {
        let p = prop.to_ascii_lowercase();
        if let Some(ObjRef::Msg) = obj {
            return Err(format!("the property \"{prop}\" of the message box is not supported yet"));
        }
        let Some(r) = obj else {
            return match p.as_str() {
                "itemdelimiter" => Ok(w.item_delim.clone()),
                _ => Err(format!("the property \"{prop}\" is not supported yet")),
            };
        };
        let o = self.resolve(w, r)?;
        match (p.as_str(), o) {
            ("name" | "short name", _) => self.obj_text_name(w, o),
            ("script", _) => Ok(w.stack.script_of(o).to_string()),
            ("id", ObjId::Card(c)) => Ok(w.stack.cards[c].id.to_string()),
            ("id", ObjId::Bg(b)) => Ok(w.stack.backgrounds[b].id.to_string()),
            ("number", ObjId::Card(c)) => Ok((c + 1).to_string()),
            ("rect" | "rectangle", ObjId::Card(_) | ObjId::Stack) => Ok(format!("0,0,{},{}", w.stack.w, w.stack.h)),
            _ => {
                let part = w.stack.part(o).ok_or_else(|| format!("the property \"{prop}\" is not supported yet"))?;
                Ok(match p.as_str() {
                    "visible" => b(part.visible),
                    "left" => part.x.to_string(),
                    "top" => part.y.to_string(),
                    "width" => part.w.to_string(),
                    "height" => part.h.to_string(),
                    "right" => (part.x + part.w).to_string(),
                    "bottom" => (part.y + part.h).to_string(),
                    "id" => part.id.to_string(),
                    "locktext" => b(part.locked),
                    "hilite" | "highlight" => b(part.hilite),
                    "icon" => part.icon.clone(),
                    "loc" | "location" => format!("{},{}", part.x + part.w / 2, part.y + part.h / 2),
                    "topleft" => format!("{},{}", part.x, part.y),
                    "botright" | "bottomright" => format!("{},{}", part.x + part.w, part.y + part.h),
                    "rect" | "rectangle" => format!("{},{},{},{}", part.x, part.y, part.x + part.w, part.y + part.h),
                    "number" => {
                        let kind = part.kind;
                        let pid = part.id;
                        let list: Vec<u32> = match o {
                            ObjId::CardPart(c, _) => w.stack.cards[c].parts.iter().filter(|q| q.kind == kind).map(|q| q.id).collect(),
                            ObjId::BgPart(bg, _) => w.stack.backgrounds[bg].parts.iter().filter(|q| q.kind == kind).map(|q| q.id).collect(),
                            _ => vec![],
                        };
                        (list.iter().position(|i| *i == pid).unwrap_or(0) + 1).to_string()
                    }
                    _ => return Err(format!("the property \"{prop}\" is not supported yet")),
                })
            }
        }
    }

    fn obj_text_name(&self, w: &World, o: ObjId) -> R<String> {
        match w.stack.part(o) {
            Some(p) => Ok(p.name.clone()),
            None => self.obj_text(w, o),
        }
    }

    fn set_prop(&mut self, w: &mut World, prop: &str, obj: Option<&ObjRef>, v: String) -> R<()> {
        let p = prop.to_ascii_lowercase();
        if let Some(ObjRef::Msg) = obj {
            // There is no separate message window here (the message line is part of the card
            // view), so moving or hiding it is accepted and changes nothing.
            return if matches!(p.as_str(), "loc" | "location" | "visible" | "rect" | "rectangle" | "topleft") { Ok(()) } else { Err(format!("the property \"{prop}\" of the message box is not supported yet")) };
        }
        let Some(r) = obj else {
            return match p.as_str() {
                "itemdelimiter" => {
                    w.item_delim = v;
                    Ok(())
                }
                _ => Err(format!("the property \"{prop}\" is not supported yet")),
            };
        };
        let o = self.resolve(w, r)?;
        if p == "name" {
            match o {
                ObjId::Card(c) => w.stack.cards[c].name = v,
                ObjId::Bg(i) => w.stack.backgrounds[i].name = v,
                ObjId::Stack => w.stack.name = v,
                _ => w.stack.part_mut(o).ok_or("that part is gone")?.name = v,
            }
            return Ok(());
        }
        let part = w.stack.part_mut(o).ok_or_else(|| format!("the property \"{prop}\" is not supported yet"))?;
        match p.as_str() {
            "visible" => part.visible = to_bool(&v)?,
            "left" => part.x = need_num(&v)? as i32,
            "top" => part.y = need_num(&v)? as i32,
            "width" => part.w = need_num(&v)?.max(1.0) as i32,
            "height" => part.h = need_num(&v)?.max(1.0) as i32,
            "locktext" => part.locked = to_bool(&v)?,
            "showname" => part.show_name = to_bool(&v)?,
            // Looks this player does not have (fonts, text style, autohilite) or a menu's state: accepted, no effect.
            "enabled" | "textfont" | "textsize" | "textstyle" | "textalign" | "textheight" | "textcolor" | "autohilite" | "style" | "cursor" | "scroll" | "dontwrap" | "sharedtext" => {}
            "hilite" | "highlight" => part.hilite = to_bool(&v)?,
            "icon" => {
                if !v.is_empty() && !super::stack::icon_name_ok(&v) {
                    return Err(format!("an icon is a plain file name, not \"{v}\""));
                }
                part.icon = v;
            }
            "loc" | "location" | "topleft" => {
                let xy: Vec<f64> = v.split(',').filter_map(|s| num(s)).collect();
                let [x, y] = xy[..] else { return Err(format!("a point like 10,20 was expected, not \"{v}\"")) };
                if p == "topleft" {
                    (part.x, part.y) = (x as i32, y as i32);
                } else {
                    (part.x, part.y) = (x as i32 - part.w / 2, y as i32 - part.h / 2);
                }
            }
            _ => return Err(format!("the property \"{prop}\" is not supported yet")),
        }
        Ok(())
    }

    // -------------------------------------------------------------- containers

    fn read(&mut self, w: &mut World, t: &Target) -> R<String> {
        match t {
            Target::Var(n) => Ok(self.get_var(w, n).unwrap_or_default()),
            Target::Msg => Ok(w.msg.clone()),
            Target::Obj(r) => {
                let o = self.resolve(w, r)?;
                self.obj_text(w, o)
            }
            Target::Chunk { kind, from, to, of } => {
                let s = self.read(w, of)?;
                self.chunk_get(w, *kind, from, to.as_deref(), &s)
            }
        }
    }

    fn write(&mut self, w: &mut World, t: &Target, val: String, mode: PutMode) -> R<()> {
        match t {
            Target::Chunk { kind, from, to, of } => {
                let old = self.read(w, of)?;
                let new = self.chunk_put(w, *kind, from, to.as_deref(), &old, val, mode)?;
                self.write(w, of, new, PutMode::Into)
            }
            _ => {
                let new = match mode {
                    PutMode::Into => val,
                    PutMode::Before => val + &self.read(w, t)?,
                    PutMode::After => self.read(w, t)? + &val,
                };
                match t {
                    Target::Var(n) => self.set_var(w, n, new),
                    Target::Msg => w.msg = new,
                    Target::Obj(r) => {
                        let o = self.resolve(w, r)?;
                        match w.stack.part(o) {
                            Some(p) if p.kind == PartKind::Field => {
                                let cur = w.cur;
                                w.stack.set_field_text(cur, o, new);
                            }
                            _ => return Err("text can only be put into a field".into()),
                        }
                    }
                    Target::Chunk { .. } => unreachable!(),
                }
                Ok(())
            }
        }
    }

    fn chunk_bounds(&mut self, w: &mut World, from: &Expr, to: Option<&Expr>, n: usize) -> R<(i64, i64)> {
        let f = self.eval(w, from)?;
        let a = index(w, &f, n)?;
        let b = match to {
            Some(e) => {
                let t = self.eval(w, e)?;
                index(w, &t, n)?
            }
            None => a,
        };
        Ok((a, b))
    }

    fn chunk_get(&mut self, w: &mut World, kind: ChunkKind, from: &Expr, to: Option<&Expr>, s: &str) -> R<String> {
        let parts = split(kind, s, &w.item_delim.clone());
        let (a, b) = self.chunk_bounds(w, from, to, parts.len())?;
        let (a, b) = (a.max(1) as usize, b.max(0) as usize);
        if a > parts.len() || b < a {
            return Ok(String::new());
        }
        Ok(join(kind, &parts[a - 1..b.min(parts.len())], &w.item_delim))
    }

    #[allow(clippy::too_many_arguments)]
    fn chunk_put(&mut self, w: &mut World, kind: ChunkKind, from: &Expr, to: Option<&Expr>, old: &str, val: String, mode: PutMode) -> R<String> {
        let delim = w.item_delim.clone();
        let mut parts = split(kind, old, &delim);
        let (a, b) = self.chunk_bounds(w, from, to, parts.len())?;
        if a < 1 || b < a {
            return Err("that chunk does not exist".into());
        }
        let (a, b) = (a as usize, b as usize);
        while parts.len() < b {
            parts.push(String::new());
        }
        match mode {
            PutMode::Into => {
                parts.splice(a - 1..b, [val]);
            }
            PutMode::Before => parts[a - 1] = val + &parts[a - 1],
            PutMode::After => parts[b - 1] += &val,
        }
        Ok(join(kind, &parts, &delim))
    }

    // -------------------------------------------------------------- expressions

    fn eval(&mut self, w: &mut World, e: &Expr) -> R<String> {
        match e {
            Expr::Lit(s) => Ok(s.clone()),
            Expr::Var(n) => Ok(self.get_var(w, n).unwrap_or_else(|| n.clone())),
            Expr::Msg => Ok(w.msg.clone()),
            Expr::Neg(x) => {
                let v = self.eval(w, x)?;
                Ok(fmt_num(-need_num(&v)?))
            }
            Expr::Not(x) => {
                let v = self.eval(w, x)?;
                Ok(b(!to_bool(&v)?))
            }
            Expr::Bin(op, l, r) => {
                let a = self.eval(w, l)?;
                let c = self.eval(w, r)?;
                binop(*op, &a, &c)
            }
            Expr::Obj(r) => {
                let o = self.resolve(w, r)?;
                self.obj_text(w, o)
            }
            Expr::Prop(p, r) => self.get_prop(w, p, r.as_ref()),
            Expr::Chunk { kind, from, to, of } => {
                let s = self.eval(w, of)?;
                self.chunk_get(w, *kind, from, to.as_deref(), &s)
            }
            Expr::Count(what, of) => {
                let n = match what {
                    CountWhat::Cards => w.stack.cards.len(),
                    CountWhat::Backgrounds => w.stack.backgrounds.len(),
                    CountWhat::Parts(k, layer) => {
                        let pk = if *k == PartK::Button { PartKind::Button } else { PartKind::Field };
                        let parts = if *layer == Layer::Card { &w.stack.cards[w.cur].parts } else { &w.stack.backgrounds[w.stack.cards[w.cur].bg].parts };
                        parts.iter().filter(|p| p.kind == pk).count()
                    }
                    CountWhat::Chunk(k) => {
                        let s = match of {
                            Some(x) => self.eval(w, x)?,
                            None => String::new(),
                        };
                        if s.is_empty() { 0 } else { split(*k, &s, &w.item_delim).len() }
                    }
                };
                Ok(n.to_string())
            }
            Expr::Exists(r) => Ok(b(self.resolve(w, r).is_ok())),
            Expr::CardsIn(sel) => {
                let n = w.stack.backgrounds.len();
                let cur = w.stack.cards[w.cur].bg;
                let ids: Vec<(u32, String)> = w.stack.backgrounds.iter().map(|c| (c.id, c.name.clone())).collect();
                let bg = self.pick(w, sel, n, cur, &ids, "background")?;
                Ok(w.stack.cards.iter().filter(|c| c.bg == bg).count().to_string())
            }
            Expr::Call(name, args) => self.call(w, name, args),
        }
    }

    fn call(&mut self, w: &mut World, name: &str, args: &[Expr]) -> R<String> {
        let ln = name.to_ascii_lowercase();
        let mut v = Vec::new();
        for a in args {
            v.push(self.eval(w, a)?);
        }
        // The script's own functions come first.
        if let Some(f) = self.frames.last() {
            let chain = w.stack.chain(f.me, w.cur);
            for (pos, o) in chain.iter().enumerate() {
                if let Some(s) = w.scripts.get(o) {
                    if let Some(h) = s.find(name, true) {
                        return self.call_user(w, chain.clone(), pos, s.clone(), h, v);
                    }
                }
            }
        }
        let arg = |i: usize| -> R<&String> { v.get(i).ok_or_else(|| format!("{name} needs more arguments")) };
        Ok(match ln.as_str() {
            "length" => arg(0)?.chars().count().to_string(),
            "abs" => fmt_num(need_num(arg(0)?)?.abs()),
            "round" => fmt_num(need_num(arg(0)?)?.round()),
            "trunc" => fmt_num(need_num(arg(0)?)?.trunc()),
            "sqrt" => fmt_num(need_num(arg(0)?)?.sqrt()),
            "min" | "max" => {
                let mut best: Option<f64> = None;
                for x in &v {
                    let n = need_num(x)?;
                    best = Some(match best {
                        None => n,
                        Some(c) => if ln == "min" { c.min(n) } else { c.max(n) },
                    });
                }
                fmt_num(best.ok_or("min / max need a number")?)
            }
            "random" => {
                let n = need_num(arg(0)?)? as u64;
                if n == 0 {
                    return Err("random needs a number above 0".into());
                }
                (1 + w.rand() % n).to_string()
            }
            "offset" => {
                let (a, s) = (arg(0)?.to_lowercase(), arg(1)?.to_lowercase());
                s.find(&a).map_or(0, |i| s[..i].chars().count() + 1).to_string()
            }
            "chartonum" => arg(0)?.chars().next().map_or(0, |c| c as u32).to_string(),
            "numtochar" => char::from_u32(need_num(arg(0)?)? as u32).map(String::from).unwrap_or_default(),
            "result" => w.result.clone(),
            "ticks" => (chrono::Local::now().timestamp_millis() * 60 / 1000).to_string(),
            "seconds" => chrono::Local::now().timestamp().to_string(),
            "date" => chrono::Local::now().format("%Y-%m-%d").to_string(),
            "time" => chrono::Local::now().format("%H:%M:%S").to_string(),
            _ => return Err(format!("Can't understand \"{name}\"")),
        })
    }

    fn call_user(&mut self, w: &mut World, chain: Vec<ObjId>, pos: usize, script: Rc<Script>, h: usize, args: Vec<String>) -> R<String> {
        if self.frames.len() > 200 {
            return Err("handlers are nested too deeply".into());
        }
        let mut locals = HashMap::new();
        for (p, a) in script.handlers[h].params.iter().zip(args.iter()) {
            locals.insert(p.to_ascii_lowercase(), a.clone());
        }
        let depth = self.frames.len();
        self.frames.push(Frame { script, h, pc: 0, me: chain[pos], chain, pos, locals, gdecl: HashSet::new(), args, func: true });
        self.ret.clear();
        let mut n = 0u32;
        while self.frames.len() > depth {
            n += 1;
            if n > 2_000_000 {
                return Err("a function ran for too long".into());
            }
            if self.step(w)?.is_some() {
                return Err("answer / ask cannot be used inside a function".into());
            }
        }
        Ok(std::mem::take(&mut self.ret))
    }
}

fn binop(op: BinOp, a: &str, c: &str) -> R<String> {
    use BinOp::*;
    Ok(match op {
        Cat => format!("{a}{c}"),
        CatSp => format!("{a} {c}"),
        And => b(to_bool(a)? && to_bool(c)?),
        Or => b(to_bool(a)? || to_bool(c)?),
        Contains => b(a.to_lowercase().contains(&c.to_lowercase())),
        Within => {
            let p: Vec<f64> = a.split(',').filter_map(num).collect();
            let r: Vec<f64> = c.split(',').filter_map(num).collect();
            let [x, y]: [f64; 2] = p[..].try_into().map_err(|_| format!("a point was expected, not \"{a}\""))?;
            let [l, t, rr, bb]: [f64; 4] = r[..].try_into().map_err(|_| format!("a rectangle was expected, not \"{c}\""))?;
            b(x >= l && x < rr && y >= t && y < bb)
        }
        Eq | Ne | Lt | Gt | Le | Ge => {
            let ord = match (num(a), num(c)) {
                (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
                _ => a.to_lowercase().cmp(&c.to_lowercase()),
            };
            use std::cmp::Ordering as O;
            b(match op {
                Eq => ord == O::Equal,
                Ne => ord != O::Equal,
                Lt => ord == O::Less,
                Gt => ord == O::Greater,
                Le => ord != O::Greater,
                _ => ord != O::Less,
            })
        }
        _ => {
            let (x, y) = (need_num(a)?, need_num(c)?);
            match op {
                Add => fmt_num(x + y),
                Sub => fmt_num(x - y),
                Mul => fmt_num(x * y),
                Div => {
                    if y == 0.0 {
                        return Err("Can't divide by zero".into());
                    }
                    fmt_num(x / y)
                }
                IDiv => {
                    if y == 0.0 {
                        return Err("Can't divide by zero".into());
                    }
                    fmt_num((x / y).floor())
                }
                Mod => {
                    if y == 0.0 {
                        return Err("Can't divide by zero".into());
                    }
                    fmt_num(x - y * (x / y).floor())
                }
                _ => fmt_num(x.powf(y)),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(script: &str) -> World {
        let src = format!(
            "stack \"T\" 320 154\nbackground \"B\"\nfield \"out\" 0 0 100 16\ncard \"One\"\nbutton \"b1\" 0 0 10 10\nscript:\n{script}\nendscript\nfield \"x\" 0 20 10 10\ncard \"Two\"\ncard \"Three\"\n"
        );
        World::new(Stack::from_text(&src).unwrap())
    }

    fn run_msg(w: &mut World, msg: &str) -> Run {
        let mut i = Interp::new();
        i.dispatch(w, ObjId::CardPart(0, 0), msg, vec![], true).unwrap();
        i.run(w, 1_000_000)
    }

    fn out(w: &World) -> String {
        w.stack.field_text(w.cur, ObjId::BgPart(0, 0))
    }

    #[test]
    fn put_get_arithmetic_and_concat() {
        let mut w = world("on mouseUp\n put 2 + 3 * 4 into x\n get x & \"!\"\n put it into field \"out\"\nend mouseUp");
        assert_eq!(run_msg(&mut w, "mouseUp"), Run::Idle);
        assert_eq!(out(&w), "14!");
    }

    #[test]
    fn go_next_previous_and_wraparound() {
        let mut w = world("on mouseUp\n go next\nend mouseUp\non back\n go previous\nend back");
        run_msg(&mut w, "mouseUp");
        assert_eq!(w.cur, 1);
        w.cur = 2;
        run_msg(&mut w, "mouseUp");
        assert_eq!(w.cur, 0);
        run_msg(&mut w, "back");
        assert_eq!(w.cur, 2);
    }

    #[test]
    fn go_to_a_card_by_number_and_name() {
        let mut w = world("on a\n go to card 3\nend a\non b\n go card \"Two\"\nend b\non c\n go to the last card\nend c\non d\n go first\nend d");
        run_msg(&mut w, "a");
        assert_eq!(w.cur, 2);
        run_msg(&mut w, "b");
        assert_eq!(w.cur, 1);
        run_msg(&mut w, "d");
        assert_eq!(w.cur, 0);
        run_msg(&mut w, "c");
        assert_eq!(w.cur, 2);
    }

    #[test]
    fn open_card_runs_on_arrival() {
        let mut w = world("on mouseUp\n go next\nend mouseUp");
        w.scripts.insert(ObjId::Card(1), Rc::new(parse_script("on openCard\n put \"hi\" into field \"out\"\nend openCard")));
        run_msg(&mut w, "mouseUp");
        assert_eq!(w.cur, 1);
        assert_eq!(out(&w), "hi");
    }

    #[test]
    fn repeat_forms() {
        let mut w = world(
            "on mouseUp\n put 0 into n\n repeat 4 times\n add1\n put n + 1 into n\n end repeat\n repeat with i = 1 to 3\n put n + i into n\n end repeat\n repeat with i = 3 down to 1\n put n + 100 into n\n end repeat\n repeat while n < 330\n put n + 10 into n\n end repeat\n repeat until n >= 400\n put n + 50 into n\n if n > 380 then exit repeat\n end repeat\n put n into field \"out\"\nend mouseUp\non add1\nend add1",
        );
        assert_eq!(run_msg(&mut w, "mouseUp"), Run::Idle);
        // 4 + 6 = 10, +300 = 310, while -> 330, until: 380 then 430 (exit) 
        assert_eq!(out(&w), "430");
    }

    #[test]
    fn next_repeat_skips_the_rest() {
        let mut w = world("on mouseUp\n put empty into s\n repeat with i = 1 to 5\n if i mod 2 = 0 then next repeat\n put s & i into s\n end repeat\n put s into field \"out\"\nend mouseUp");
        run_msg(&mut w, "mouseUp");
        assert_eq!(out(&w), "135");
    }

    #[test]
    fn if_else_both_forms() {
        let mut w = world("on mouseUp\n put 5 into x\n if x > 3 then put \"big\" into a else put \"small\" into a\n if x < 3 then\n put \"lo\" into b\n else\n put \"hi\" into b\n end if\n put a & b into field \"out\"\nend mouseUp");
        run_msg(&mut w, "mouseUp");
        assert_eq!(out(&w), "bighi");
    }

    #[test]
    fn chunks_read_and_write() {
        let mut w = world(
            "on mouseUp\n put \"the quick brown fox\" into s\n put word 2 of s & \"/\" & char 1 to 3 of s & \"/\" & last word of s into r\n put \"a,b,c\" into l\n put \"X\" into item 2 of l\n put r & \"/\" & l & \"/\" & the number of words in s into r\n put \"x\" & return & \"y\" into t\n put line 2 of t after r\n put r into field \"out\"\nend mouseUp",
        );
        run_msg(&mut w, "mouseUp");
        assert_eq!(out(&w), "quick/the/fox/a,X,c/4y");
        let _ = &mut w;
    }

    #[test]
    fn globals_are_shared_between_handlers() {
        let mut w = world("on a\n global g\n put 7 into g\nend a\non b\n global g\n put g + 1 into field \"out\"\nend b");
        run_msg(&mut w, "a");
        run_msg(&mut w, "b");
        assert_eq!(out(&w), "8");
    }

    #[test]
    fn set_and_show_hide_parts() {
        let mut w = world("on mouseUp\n hide button 1\n set the left of button \"b1\" to 42\n set the visible of card field \"x\" to false\nend mouseUp");
        run_msg(&mut w, "mouseUp");
        let p = w.stack.part(ObjId::CardPart(0, 0)).unwrap();
        assert!(!p.visible);
        assert_eq!(p.x, 42);
        assert!(!w.stack.part(ObjId::CardPart(0, 1)).unwrap().visible);
    }

    #[test]
    fn answer_and_ask_wait_for_the_reply() {
        let mut w = world("on mouseUp\n answer \"Sure?\" with \"No\" or \"Yes\"\n put it into field \"out\"\n ask \"Name?\" with \"bob\"\n put it after field \"out\"\nend mouseUp");
        let mut i = Interp::new();
        i.dispatch(&w, ObjId::CardPart(0, 0), "mouseUp", vec![], true).unwrap();
        assert_eq!(i.run(&mut w, 1000), Run::Wait(Request::Answer { msg: "Sure?".into(), buttons: vec!["No".into(), "Yes".into()] }));
        i.reply(&mut w, Some("Yes".into()));
        assert_eq!(i.run(&mut w, 1000), Run::Wait(Request::Ask { msg: "Name?".into(), default: "bob".into() }));
        i.reply(&mut w, Some("Ann".into()));
        assert_eq!(i.run(&mut w, 1000), Run::Idle);
        assert_eq!(out(&w), "YesAnn");
        // Cancel leaves it empty and sets the result.
        let mut i = Interp::new();
        i.dispatch(&w, ObjId::CardPart(0, 0), "mouseUp", vec![], true).unwrap();
        i.run(&mut w, 1000);
        i.reply(&mut w, Some("No".into()));
        i.run(&mut w, 1000);
        i.reply(&mut w, None);
        assert_eq!(i.run(&mut w, 1000), Run::Idle);
        assert_eq!(w.result, "Cancel");
    }

    #[test]
    fn messages_pass_up_and_send_works() {
        let mut w = world("on mouseUp\n put \"B\" into field \"out\"\n pass mouseUp\nend mouseUp\non poke n\n put n & \"!\" after field \"out\"\nend poke");
        w.scripts.insert(ObjId::Card(0), Rc::new(parse_script("on mouseUp\n put \"C\" after field \"out\"\n pass mouseUp\nend mouseUp")));
        w.scripts.insert(ObjId::Stack, Rc::new(parse_script("on mouseUp\n put \"S\" after field \"out\"\n send \"poke 5\" to button 1\nend mouseUp")));
        run_msg(&mut w, "mouseUp");
        assert_eq!(out(&w), "BCS5!");
    }

    #[test]
    fn functions_return_values() {
        let mut w = world("function twice x\n return x * 2\nend twice\non mouseUp\n put twice(4) + 1 into field \"out\"\nend mouseUp");
        assert_eq!(run_msg(&mut w, "mouseUp"), Run::Idle);
        assert_eq!(out(&w), "9");
    }

    #[test]
    fn unsupported_and_unknown_commands_stop_with_an_error() {
        let mut w = world("on a\n doMenu \"x\"\n put 1 into x\nend a\non b\n frobnicate 3\nend b\non c\n put 1 / 0\nend c");
        match run_msg(&mut w, "a") {
            Run::Error(e) => assert!(e.to_lowercase().contains("domenu") && e.contains("not supported"), "{e}"),
            r => panic!("{r:?}"),
        }
        match run_msg(&mut w, "b") {
            Run::Error(e) => assert!(e.contains("frobnicate"), "{e}"),
            r => panic!("{r:?}"),
        }
        assert!(matches!(run_msg(&mut w, "c"), Run::Error(e) if e.contains("zero")));
    }

    #[test]
    fn exit_handler_and_return_stop_early() {
        let mut w = world("on mouseUp\n put 1 into field \"out\"\n exit mouseUp\n put 2 into field \"out\"\nend mouseUp");
        run_msg(&mut w, "mouseUp");
        assert_eq!(out(&w), "1");
    }

    #[test]
    fn a_runaway_loop_runs_in_slices() {
        let mut w = world("on mouseUp\n repeat forever\n end repeat\nend mouseUp");
        let mut i = Interp::new();
        i.dispatch(&w, ObjId::CardPart(0, 0), "mouseUp", vec![], true).unwrap();
        assert_eq!(i.run(&mut w, 500), Run::Running);
        i.abort();
        assert_eq!(i.run(&mut w, 10), Run::Idle);
    }

    #[test]
    fn go_back_walks_the_cards_you_came_from() {
        let mut w = world("on a\n go to card 3\n go to card 2\nend a\non b\n go back\nend b");
        run_msg(&mut w, "a");
        assert_eq!(w.cur, 1);
        run_msg(&mut w, "b");
        assert_eq!(w.cur, 2);
        run_msg(&mut w, "b");
        assert_eq!(w.cur, 0);
        run_msg(&mut w, "b");
        assert_eq!(w.cur, 0, "nothing left to go back to");
    }

    #[test]
    fn cards_in_this_background_and_any_card() {
        let mut w = world("on a\n go to next card in this background\nend a\non b\n go to last card of background \"B\"\nend b\non c\n go to any card\nend c\non d\n put the number of this card && the number of cards in this background into field \"out\"\nend d");
        run_msg(&mut w, "a");
        assert_eq!(w.cur, 1);
        run_msg(&mut w, "b");
        assert_eq!(w.cur, 2);
        run_msg(&mut w, "c");
        assert!(w.cur < 3);
        w.cur = 1;
        run_msg(&mut w, "d");
        assert_eq!(out(&w), "2 3");
    }

    #[test]
    fn short_name_target_and_bare_names() {
        let mut w = world("on mouseUp\n put the short name of me & \"/\" & the short name of the target & \"/\" & the short name of this card into field out\n set the hilite of the target to true\n hide card field x\nend mouseUp");
        run_msg(&mut w, "mouseUp");
        assert_eq!(out(&w), "b1/b1/One");
        assert!(w.stack.part(ObjId::CardPart(0, 0)).unwrap().hilite);
        assert!(!w.stack.part(ObjId::CardPart(0, 1)).unwrap().visible);
    }

    #[test]
    fn loc_rect_and_within() {
        let mut w = world("on mouseUp\n set the loc of me to 50,60\n put the loc of me & \"/\" & the rect of me & \"/\" & (the loc of me is within the rect of this card) & \"/\" & (\"500,5\" is not within the rect of this card) into field out\nend mouseUp");
        run_msg(&mut w, "mouseUp");
        assert_eq!(out(&w), "50,60/45,55,55,65/true/true");
    }

    #[test]
    fn a_word_like_item_can_be_a_variable() {
        let mut w = world("on mouseUp\n put \"New Card\" into item\n if item is \"New Card\" then put 1 into field out\nend mouseUp");
        assert_eq!(run_msg(&mut w, "mouseUp"), Run::Idle);
        assert_eq!(out(&w), "1");
    }

    #[test]
    fn a_bad_statement_stops_only_when_reached() {
        let mut w = world("on mouseUp\n put 1 into field out\n if 1 = 2 then set enabled of scrollbar \"x\" to true\n put 2 into field out\n set enabled of scrollbar \"x\" to true\n put 3 into field out\nend mouseUp\non b\n go home\nend b");
        match run_msg(&mut w, "mouseUp") {
            Run::Error(e) => assert!(e.contains("scrollbar") && e.contains("not supported"), "{e}"),
            r => panic!("{r:?}"),
        }
        assert_eq!(out(&w), "2");
        assert!(matches!(run_msg(&mut w, "b"), Run::Error(e) if e.contains("go home")));
    }

    #[test]
    fn counts_of_cards_buttons_and_show_at() {
        let mut w = world("on mouseUp\n put the number of cards in background \"B\" && the number of card buttons && the number of background fields && the number of cards into field out\n show card field x at 100,40\n put \" \" & item 2 in \"a,b\" after field out\nend mouseUp");
        assert_eq!(run_msg(&mut w, "mouseUp"), Run::Idle);
        assert_eq!(out(&w), "3 1 1 3 b");
        let p = w.stack.part(ObjId::CardPart(0, 1)).unwrap();
        assert_eq!((p.x, p.y), (95, 35));
    }

    #[test]
    fn there_is_and_the_number_of_the_target() {
        let mut w = world("on mouseUp\n put (there is a card button b1) & (there is a button nope) & (there is no card field zz) & the number of the target into field out\nend mouseUp");
        assert_eq!(run_msg(&mut w, "mouseUp"), Run::Idle);
        assert_eq!(out(&w), "truefalsetrue1");
    }

    #[test]
    fn comparison_and_logic() {
        let mut w = world("on mouseUp\n put (3 < 10) & (\"abc\" = \"ABC\") & (\"a\" is in \"cat\") & (not false) & (1 = 2 or 2 = 2) into field \"out\"\nend mouseUp");
        run_msg(&mut w, "mouseUp");
        assert_eq!(out(&w), "truetruetruetruetrue");
    }
}

/// Commands with only a sound, a delay, an effect or the menu bar to them: skipped, not errors.
fn is_harmless(n: &str) -> bool {
    let w = n.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    matches!(w.as_str(), "beep" | "wait" | "play" | "visual" | "flash" | "lock" | "unlock" | "dial" | "choose" | "menuitem" | "menubar" | "menu")
}
