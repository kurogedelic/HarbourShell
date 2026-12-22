//! HyperTalk parser and compiler. A script is parsed into handlers; each handler body is
//! compiled to a flat list of [`Ins`] with jumps, so the interpreter can stop at `answer` / `ask`
//! and carry on later.
//!
//! Supported commands: put, get, global, set, if / else, repeat (forever, N times, while, until,
//! with), exit, next repeat, go, show, hide, answer, ask, send, pass, return and calls of the
//! script's own handlers. Anything else is compiled to [`Ins::Unsupported`], which stops the
//! script with an error when it is reached (it is never skipped silently).

use super::lex::{lex, ParseError, Tok, Token};

pub type Res<T> = Result<T, ParseError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    IDiv,
    Mod,
    Pow,
    Cat,
    CatSp,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or,
    Contains,
    Within,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkKind {
    Char,
    Word,
    Item,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Card,
    Bkgnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ord {
    First,
    Last,
    Next,
    Prev,
    This,
    Any,
}

#[derive(Clone, Debug)]
pub enum Sel {
    /// A number (position) or a name, by what it evaluates to.
    Expr(Box<Expr>),
    Id(Box<Expr>),
    Ord(Ord),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartK {
    Button,
    Field,
}

#[derive(Clone, Debug)]
pub enum ObjRef {
    Me,
    /// "the target": where the message was first sent.
    Target,
    /// The message box (only its position / visibility can be set, and that does nothing).
    Msg,
    Stack,
    Card(Sel),
    /// A card counted within one background (`next card in this background`); `None` = the
    /// current card's background.
    CardIn(Sel, Option<Sel>),
    Bkgnd(Sel),
    Part { kind: PartK, layer: Option<Layer>, sel: Sel },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountWhat {
    Cards,
    Backgrounds,
    /// Buttons or fields of one layer of the current card.
    Parts(PartK, Layer),
    Chunk(ChunkKind),
}

#[derive(Clone, Debug)]
pub enum Expr {
    Lit(String),
    Var(String),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Call(String, Vec<Expr>),
    Chunk { kind: ChunkKind, from: Box<Expr>, to: Option<Box<Expr>>, of: Box<Expr> },
    Obj(ObjRef),
    Prop(String, Option<ObjRef>),
    Count(CountWhat, Option<Box<Expr>>),
    /// The number of cards in a background.
    CardsIn(Sel),
    /// `there is a button x`: does it exist?
    Exists(ObjRef),
    Msg,
}

#[derive(Clone, Debug)]
pub enum Target {
    Var(String),
    Obj(ObjRef),
    Msg,
    Chunk { kind: ChunkKind, from: Box<Expr>, to: Option<Box<Expr>>, of: Box<Target> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutMode {
    Into,
    Before,
    After,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Put { e: Expr, mode: PutMode, dest: Target },
    Get(Expr),
    Global(Vec<String>),
    Set { prop: String, obj: Option<ObjRef>, e: Expr },
    If { cond: Expr, then: Vec<(Stmt, u32)>, els: Vec<(Stmt, u32)> },
    Repeat { kind: RepeatKind, body: Vec<(Stmt, u32)> },
    ExitRepeat,
    NextRepeat,
    ExitHandler,
    ExitAll,
    Go(ObjRef),
    GoBack,
    ShowHide(ObjRef, bool, Option<Expr>),
    Answer { msg: Expr, btns: Vec<Expr> },
    Ask { msg: Expr, def: Option<Expr> },
    Send { msg: Expr, to: Option<ObjRef> },
    Pass(String),
    Return(Option<Expr>),
    Call(String, Vec<Expr>),
    Unsupported(String),
    /// A statement that did not parse: stops the script with this message when it is reached.
    Fail(String),
}

#[derive(Clone, Debug)]
pub enum RepeatKind {
    Forever,
    Times(Expr),
    While(Expr),
    Until(Expr),
    With { var: String, from: Expr, to: Expr, down: bool },
}

#[derive(Clone, Debug)]
pub enum Ins {
    Put { e: Expr, mode: PutMode, dest: Target },
    Get(Expr),
    Global(Vec<String>),
    Set { prop: String, obj: Option<ObjRef>, e: Expr },
    Go(ObjRef),
    GoBack,
    ShowHide(ObjRef, bool),
    Answer { msg: Expr, btns: Vec<Expr> },
    Ask { msg: Expr, def: Option<Expr> },
    Send { msg: Expr, to: Option<ObjRef> },
    Pass(String),
    Call(String, Vec<Expr>),
    Jmp(usize),
    JmpIfNot(Expr, usize),
    Return(Option<Expr>),
    ExitHandler,
    ExitAll,
    Unsupported(String),
    Fail(String),
}

#[derive(Clone, Debug)]
pub struct Handler {
    pub name: String,
    pub is_func: bool,
    pub params: Vec<String>,
    pub code: Vec<Ins>,
    pub lines: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct Script {
    pub handlers: Vec<Handler>,
    pub errors: Vec<ParseError>,
}

impl Script {
    pub fn find(&self, name: &str, func: bool) -> Option<usize> {
        self.handlers.iter().position(|h| h.is_func == func && h.name.eq_ignore_ascii_case(name))
    }
}

/// Commands HyperTalk has that are not in this player yet; naming them gives a clear error.
const KNOWN_UNSUPPORTED: &[&str] = &[
    "add", "subtract", "multiply", "divide", "beep", "wait", "play", "visual", "find", "sort", "delete", "create", "click", "type", "domenu", "push", "pop", "flash", "dial", "open", "close", "read", "write", "edit", "lock", "unlock", "reset", "drag", "choose", "convert", "import", "export", "print", "start", "stop", "select", "save", "do", "hide", "show", "help", "put",
];

const ORDINALS: [&str; 10] = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth"];

struct P {
    t: Vec<Token>,
    i: usize,
    /// Statements that did not parse (each became a [`Stmt::Fail`]).
    notes: Vec<ParseError>,
}

/// Words that end a name: after `button` they mean there is no name.
const STOP: &[&str] = &["is", "then", "and", "or", "not", "to", "into", "of", "in", "with", "after", "before", "else", "contains", "mod", "div", "within", "end", "id", "button", "btn", "field", "fld", "card", "cd", "background", "bkgnd", "bg"];

fn is_stop(w: &str) -> bool {
    STOP.contains(&w.to_ascii_lowercase().as_str())
}

fn is_kw(t: &Tok, k: &str) -> bool {
    matches!(t, Tok::Word(w) if w.eq_ignore_ascii_case(k))
}

impl P {
    fn peek(&self) -> &Tok {
        &self.t[self.i.min(self.t.len() - 1)].tok
    }
    fn peek_at(&self, n: usize) -> &Tok {
        &self.t[(self.i + n).min(self.t.len() - 1)].tok
    }
    fn line(&self) -> u32 {
        self.t[self.i.min(self.t.len() - 1)].line
    }
    fn eof(&self) -> bool {
        self.i >= self.t.len()
    }
    fn err<T>(&self, m: impl Into<String>) -> Res<T> {
        Err(ParseError::new(m, self.line()))
    }
    fn kw(&self, k: &str) -> bool {
        is_kw(self.peek(), k)
    }
    fn kw_at(&self, n: usize, k: &str) -> bool {
        is_kw(self.peek_at(n), k)
    }
    fn eat_kw(&mut self, k: &str) -> bool {
        if self.kw(k) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn eat_sym(&mut self, s: &str) -> bool {
        if matches!(self.peek(), Tok::Sym(x) if *x == s) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect_kw(&mut self, k: &str) -> Res<()> {
        if self.eat_kw(k) {
            Ok(())
        } else {
            self.err(format!("'{k}' was expected"))
        }
    }
    /// `of`, or its synonym `in` (`item 2 in x`).
    fn expect_of(&mut self) -> Res<()> {
        if self.eat_kw("of") || self.eat_kw("in") {
            Ok(())
        } else {
            self.err("'of' was expected")
        }
    }
    fn skip_nl(&mut self) {
        while matches!(self.peek(), Tok::Nl) && !self.eof() && self.i < self.t.len() - 1 {
            self.i += 1;
        }
    }
    fn at_end(&self) -> bool {
        self.i >= self.t.len() - 1 && matches!(self.peek(), Tok::Nl)
    }
    fn word(&mut self) -> Res<String> {
        match self.peek().clone() {
            Tok::Word(w) => {
                self.i += 1;
                Ok(w)
            }
            _ => self.err("a name was expected"),
        }
    }

    // ------------------------------------------------------------ expressions

    fn expr(&mut self) -> Res<Expr> {
        let mut l = self.and()?;
        while self.eat_kw("or") {
            let r = self.and()?;
            l = Expr::Bin(BinOp::Or, l.into(), r.into());
        }
        Ok(l)
    }
    fn and(&mut self) -> Res<Expr> {
        let mut l = self.not()?;
        while self.eat_kw("and") {
            let r = self.not()?;
            l = Expr::Bin(BinOp::And, l.into(), r.into());
        }
        Ok(l)
    }
    fn not(&mut self) -> Res<Expr> {
        if self.eat_kw("not") {
            return Ok(Expr::Not(self.not()?.into()));
        }
        self.compare()
    }
    fn compare(&mut self) -> Res<Expr> {
        let l = self.concat()?;
        let op = match self.peek() {
            Tok::Sym("=") => Some(BinOp::Eq),
            Tok::Sym("<>") | Tok::Sym("\u{2260}") => Some(BinOp::Ne),
            Tok::Sym("<") => Some(BinOp::Lt),
            Tok::Sym(">") => Some(BinOp::Gt),
            Tok::Sym("<=") => Some(BinOp::Le),
            Tok::Sym(">=") => Some(BinOp::Ge),
            _ => None,
        };
        if let Some(op) = op {
            self.i += 1;
            let r = self.concat()?;
            return Ok(Expr::Bin(op, l.into(), r.into()));
        }
        if self.kw("contains") {
            self.i += 1;
            let r = self.concat()?;
            return Ok(Expr::Bin(BinOp::Contains, l.into(), r.into()));
        }
        if self.kw("is") {
            self.i += 1;
            let neg = self.eat_kw("not");
            let e = if self.eat_kw("within") {
                let r = self.concat()?;
                Expr::Bin(BinOp::Within, l.into(), r.into())
            } else if self.eat_kw("in") {
                let r = self.concat()?;
                Expr::Bin(BinOp::Contains, r.into(), l.into())
            } else {
                let r = self.concat()?;
                Expr::Bin(BinOp::Eq, l.into(), r.into())
            };
            return Ok(if neg {
                match e {
                    Expr::Bin(BinOp::Eq, a, b) => Expr::Bin(BinOp::Ne, a, b),
                    other => Expr::Not(other.into()),
                }
            } else {
                e
            });
        }
        Ok(l)
    }
    fn concat(&mut self) -> Res<Expr> {
        let mut l = self.add()?;
        loop {
            let op = match self.peek() {
                Tok::Sym("&") => BinOp::Cat,
                Tok::Sym("&&") => BinOp::CatSp,
                _ => return Ok(l),
            };
            self.i += 1;
            let r = self.add()?;
            l = Expr::Bin(op, l.into(), r.into());
        }
    }
    fn add(&mut self) -> Res<Expr> {
        let mut l = self.mul()?;
        loop {
            let op = match self.peek() {
                Tok::Sym("+") => BinOp::Add,
                Tok::Sym("-") => BinOp::Sub,
                _ => return Ok(l),
            };
            self.i += 1;
            let r = self.mul()?;
            l = Expr::Bin(op, l.into(), r.into());
        }
    }
    fn mul(&mut self) -> Res<Expr> {
        let mut l = self.pow()?;
        loop {
            let op = match self.peek() {
                Tok::Sym("*") => BinOp::Mul,
                Tok::Sym("/") => BinOp::Div,
                Tok::Word(w) if w.eq_ignore_ascii_case("div") => BinOp::IDiv,
                Tok::Word(w) if w.eq_ignore_ascii_case("mod") => BinOp::Mod,
                _ => return Ok(l),
            };
            self.i += 1;
            let r = self.pow()?;
            l = Expr::Bin(op, l.into(), r.into());
        }
    }
    fn pow(&mut self) -> Res<Expr> {
        let l = self.unary()?;
        if self.eat_sym("^") {
            let r = self.pow()?;
            return Ok(Expr::Bin(BinOp::Pow, l.into(), r.into()));
        }
        Ok(l)
    }
    fn unary(&mut self) -> Res<Expr> {
        if self.eat_sym("-") {
            return Ok(Expr::Neg(self.unary()?.into()));
        }
        if self.eat_sym("+") {
            return self.unary();
        }
        self.primary()
    }

    fn chunk_kind(w: &str) -> Option<ChunkKind> {
        Some(match w.to_ascii_lowercase().as_str() {
            "char" | "character" | "chars" | "characters" => ChunkKind::Char,
            "word" | "words" => ChunkKind::Word,
            "item" | "items" => ChunkKind::Item,
            "line" | "lines" => ChunkKind::Line,
            _ => return None,
        })
    }

    fn is_obj_word(w: &str) -> bool {
        matches!(w.to_ascii_lowercase().as_str(), "card" | "cd" | "background" | "bkgnd" | "bg" | "button" | "btn" | "field" | "fld" | "stack" | "me")
    }

    /// True when the next tokens start an object reference (not a variable of that name).
    fn starts_obj(&self) -> bool {
        match self.peek() {
            Tok::Word(w) if w.eq_ignore_ascii_case("me") => true,
            Tok::Word(w) if w.eq_ignore_ascii_case("the") => self.kw_at(1, "target"),
            Tok::Word(w) if Self::is_obj_word(w) => {
                !matches!(self.peek_at(1), Tok::Sym("=") | Tok::Sym(","))
                    && (matches!(self.peek_at(1), Tok::Num(_) | Tok::Str(_) | Tok::Sym("("))
                        || self.t.get(self.i + 1).map_or(false, |t| matches!(&t.tok, Tok::Word(x) if !is_stop(x) && matches!(w.to_ascii_lowercase().as_str(), "button" | "btn" | "field" | "fld")))
                        || self.t.get(self.i + 1).map_or(false, |t| matches!(&t.tok, Tok::Word(x) if x.eq_ignore_ascii_case("id") || x.eq_ignore_ascii_case("button") || x.eq_ignore_ascii_case("field") || x.eq_ignore_ascii_case("btn") || x.eq_ignore_ascii_case("fld")))
                        || matches!(w.to_ascii_lowercase().as_str(), "card" | "cd" | "background" | "bkgnd" | "bg" | "stack"))
            }
            Tok::Word(w) if w.eq_ignore_ascii_case("this") || w.eq_ignore_ascii_case("any") || w.eq_ignore_ascii_case("next") || w.eq_ignore_ascii_case("previous") || w.eq_ignore_ascii_case("prev") => {
                matches!(self.peek_at(1), Tok::Word(x) if Self::is_obj_word(x))
            }
            Tok::Word(w) => {
                (ORDINALS.iter().any(|o| w.eq_ignore_ascii_case(o)) || w.eq_ignore_ascii_case("last")) && matches!(self.peek_at(1), Tok::Word(x) if Self::is_obj_word(x))
            }
            _ => false,
        }
    }

    /// After a chunk word: does an index follow (`word 2`, `char i`), not an operator (`item is`)?
    fn index_follows(&self, n: usize) -> bool {
        match self.peek_at(n) {
            Tok::Num(_) | Tok::Str(_) | Tok::Sym("(") => true,
            Tok::Word(w) => !is_stop(w) && !w.eq_ignore_ascii_case("is") && !w.eq_ignore_ascii_case("contains"),
            _ => false,
        }
    }

    fn sel_follows(&self) -> bool {
        match self.peek() {
            Tok::Num(_) | Tok::Str(_) | Tok::Sym("(") => true,
            Tok::Word(w) => w.eq_ignore_ascii_case("id") || !is_stop(w),
            _ => false,
        }
    }

    fn selector(&mut self) -> Res<Sel> {
        if self.eat_kw("id") {
            return Ok(Sel::Id(self.primary()?.into()));
        }
        Ok(Sel::Expr(self.primary()?.into()))
    }

    fn ord_prefix(&mut self) -> Option<Ord> {
        let w = match self.peek() {
            Tok::Word(w) => w.to_ascii_lowercase(),
            _ => return None,
        };
        let o = match w.as_str() {
            "this" => Ord::This,
            "any" => Ord::Any,
            "next" => Ord::Next,
            "previous" | "prev" => Ord::Prev,
            "first" => Ord::First,
            "last" => Ord::Last,
            _ => return None,
        };
        self.i += 1;
        Some(o)
    }

    fn objref(&mut self) -> Res<ObjRef> {
        if self.eat_kw("me") {
            return Ok(ObjRef::Me);
        }
        if self.kw("the") && self.kw_at(1, "target") {
            self.i += 2;
            return Ok(ObjRef::Target);
        }
        if self.eat_kw("target") {
            return Ok(ObjRef::Target);
        }
        if self.kw("msg") || self.kw("message") {
            self.i += 1;
            let _ = self.eat_kw("box") || self.eat_kw("window");
            return Ok(ObjRef::Msg);
        }
        // "the" is allowed before "next card" and so on.
        let ord = self.ord_prefix().map(Sel::Ord).or_else(|| {
            for (n, o) in ORDINALS.iter().enumerate() {
                if self.kw(o) {
                    self.i += 1;
                    return Some(Sel::Expr(Box::new(Expr::Lit((n + 1).to_string()))));
                }
            }
            None
        });
        let mut layer = None;
        let w = self.word()?.to_ascii_lowercase();
        let mut kindw = w.clone();
        if matches!(w.as_str(), "card" | "cd" | "background" | "bkgnd" | "bg") && matches!(self.peek(), Tok::Word(x) if matches!(x.to_ascii_lowercase().as_str(), "button" | "btn" | "field" | "fld")) {
            layer = Some(if w.starts_with('c') { Layer::Card } else { Layer::Bkgnd });
            kindw = self.word()?.to_ascii_lowercase();
        }
        let sel_or_this = |p: &mut P, d: Option<Sel>| -> Res<Sel> {
            if let Some(s) = d {
                return Ok(s);
            }
            if p.sel_follows() {
                p.selector()
            } else {
                Ok(Sel::Ord(Ord::This))
            }
        };
        match kindw.as_str() {
            "card" | "cd" => {
                let sel = sel_or_this(self, ord)?;
                // "... card in this background" / "card 1 of background "x""
                if (self.kw("in") || self.kw("of")) && (self.kw_at(1, "this") || self.kw_at(1, "background") || self.kw_at(1, "bkgnd") || self.kw_at(1, "bg")) {
                    self.i += 1;
                    let bg = if self.eat_kw("this") {
                        self.word()?;
                        None
                    } else {
                        self.i += 1;
                        Some(if self.sel_follows() { self.selector()? } else { Sel::Ord(Ord::This) })
                    };
                    return Ok(ObjRef::CardIn(sel, bg));
                }
                Ok(ObjRef::Card(sel))
            }
            "background" | "bkgnd" | "bg" => Ok(ObjRef::Bkgnd(sel_or_this(self, ord)?)),
            "stack" => {
                // "this stack"
                Ok(ObjRef::Stack)
            }
            "button" | "btn" | "field" | "fld" => {
                let kind = if kindw.starts_with('b') { PartK::Button } else { PartK::Field };
                if ord.is_none() && !self.sel_follows() {
                    return self.err("which button or field? (give a number or a name)");
                }
                Ok(ObjRef::Part { kind, layer, sel: sel_or_this(self, ord)? })
            }
            other => self.err(format!("\"{other}\" is not supported yet (only cards, backgrounds, buttons and fields are)")),
        }
    }

    fn chunk_after_kind(&mut self, kind: ChunkKind, from: Expr) -> Res<Expr> {
        let to = if self.eat_kw("to") { Some(Box::new(self.primary()?)) } else { None };
        self.expect_of()?;
        let of = self.primary()?;
        Ok(Expr::Chunk { kind, from: from.into(), to, of: of.into() })
    }

    fn call_args(&mut self) -> Res<Vec<Expr>> {
        let mut args = Vec::new();
        if self.eat_sym(")") {
            return Ok(args);
        }
        loop {
            args.push(self.expr()?);
            if self.eat_sym(",") {
                continue;
            }
            if self.eat_sym(")") {
                return Ok(args);
            }
            return self.err("')' was expected");
        }
    }

    fn primary(&mut self) -> Res<Expr> {
        match self.peek().clone() {
            Tok::Num(n) => {
                self.i += 1;
                Ok(Expr::Lit(n))
            }
            Tok::Str(s) => {
                self.i += 1;
                Ok(Expr::Lit(s))
            }
            Tok::Sym("(") => {
                self.i += 1;
                let e = self.expr()?;
                if !self.eat_sym(")") {
                    return self.err("')' was expected");
                }
                Ok(e)
            }
            Tok::Word(w) => {
                let lw = w.to_ascii_lowercase();
                // the ...
                if lw == "the" {
                    self.i += 1;
                    return self.the();
                }
                // ordinal / chunk: "first word of x", "word 2 of x", "char 1 to 3 of x"
                let mut j = 0;
                let mut ordinal: Option<String> = None;
                if let Some(n) = ORDINALS.iter().position(|o| *o == lw) {
                    ordinal = Some((n + 1).to_string());
                    j = 1;
                } else if matches!(lw.as_str(), "last" | "middle" | "mid" | "any") {
                    ordinal = Some(lw.replace("mid", "middle").replace("middlele", "middle"));
                    j = 1;
                }
                if let Tok::Word(k) = self.peek_at(j).clone() {
                    if let Some(kind) = Self::chunk_kind(&k) {
                        if ordinal.is_some() || self.index_follows(j + 1) {
                            if ordinal.is_some() || j == 0 {
                                self.i += j + 1;
                                let from = match ordinal {
                                    Some(o) => Expr::Lit(o),
                                    None => self.primary()?,
                                };
                                return self.chunk_after_kind(kind, from);
                            }
                        }
                    }
                }
                if lw == "there" && self.kw_at(1, "is") {
                    // there is [not] [a|an] <object>
                    self.i += 2;
                    let neg = self.eat_kw("not") || self.eat_kw("no");
                    let _ = self.eat_kw("a") || self.eat_kw("an");
                    let e = Expr::Exists(self.objref()?);
                    return Ok(if neg { Expr::Not(e.into()) } else { e });
                }
                if self.starts_obj() {
                    return Ok(Expr::Obj(self.objref()?));
                }
                self.i += 1;
                match lw.as_str() {
                    "true" => return Ok(Expr::Lit("true".into())),
                    "false" => return Ok(Expr::Lit("false".into())),
                    "empty" => return Ok(Expr::Lit(String::new())),
                    "return" => return Ok(Expr::Lit("\n".into())),
                    "space" => return Ok(Expr::Lit(" ".into())),
                    "comma" => return Ok(Expr::Lit(",".into())),
                    "quote" => return Ok(Expr::Lit("\"".into())),
                    "tab" => return Ok(Expr::Lit("\t".into())),
                    "pi" => return Ok(Expr::Lit(std::f64::consts::PI.to_string())),
                    "message" | "msg" => {
                        let _ = self.eat_kw("box") || self.eat_kw("window");
                        return Ok(Expr::Msg);
                    }
                    _ => {}
                }
                if self.eat_sym("(") {
                    let args = self.call_args()?;
                    return Ok(Expr::Call(w, args));
                }
                Ok(Expr::Var(w))
            }
            _ => self.err("an expression was expected"),
        }
    }

    fn the(&mut self) -> Res<Expr> {
        let mut w = self.word()?;
        let mut lw = w.to_ascii_lowercase();
        if lw == "target" {
            return Ok(Expr::Obj(ObjRef::Target));
        }
        if matches!(lw.as_str(), "short" | "long" | "abbrev" | "abbreviated") && (self.kw("name") || self.kw("id") || self.kw("date") || self.kw("time")) {
            w = format!("{lw} {}", self.word()?.to_ascii_lowercase());
            lw = w.clone();
        }
        if lw == "number" && self.kw("of") && (self.kw_at(1, "this") || self.kw_at(1, "me") || (self.kw_at(1, "the") && self.kw_at(2, "target"))) {
            self.i += 1;
            let o = self.objref()?;
            return Ok(Expr::Prop("number".into(), Some(o)));
        }
        if lw == "number" && self.kw("of") {
            self.i += 1;
            let mut what = self.word()?;
            let mut layer = None;
            if matches!(what.to_ascii_lowercase().as_str(), "card" | "cd" | "background" | "bkgnd" | "bg") && matches!(self.peek(), Tok::Word(x) if matches!(x.to_ascii_lowercase().as_str(), "buttons" | "btns" | "fields" | "flds")) {
                layer = Some(if what.to_ascii_lowercase().starts_with('c') { Layer::Card } else { Layer::Bkgnd });
                what = self.word()?;
            }
            let lwhat = what.to_ascii_lowercase();
            let part = match lwhat.as_str() {
                "buttons" | "btns" => Some(PartK::Button),
                "fields" | "flds" => Some(PartK::Field),
                _ => None,
            };
            if let Some(k) = part {
                let l = layer.unwrap_or(if k == PartK::Button { Layer::Card } else { Layer::Bkgnd });
                return Ok(Expr::Count(CountWhat::Parts(k, l), None));
            }
            let cw = match lwhat.as_str() {
                "cards" | "cds" => Some(CountWhat::Cards),
                "backgrounds" | "bkgnds" => Some(CountWhat::Backgrounds),
                _ => Self::chunk_kind(&lwhat).map(CountWhat::Chunk),
            };
            return match cw {
                Some(CountWhat::Chunk(k)) => {
                    if !(self.eat_kw("in") || self.eat_kw("of")) {
                        return self.err("'in' was expected");
                    }
                    Ok(Expr::Count(CountWhat::Chunk(k), Some(self.primary()?.into())))
                }
                Some(CountWhat::Cards) => {
                    // "... in this stack" / "in this background" / "in background "x""
                    if (self.kw("in") || self.kw("of")) && (self.kw_at(1, "this") || self.kw_at(1, "stack") || self.kw_at(1, "background") || self.kw_at(1, "bkgnd") || self.kw_at(1, "bg")) {
                        self.i += 1;
                        let this = self.eat_kw("this");
                        let which = self.word()?.to_ascii_lowercase();
                        if matches!(which.as_str(), "background" | "bkgnd" | "bg") {
                            let sel = if !this && self.sel_follows() { self.selector()? } else { Sel::Ord(Ord::This) };
                            return Ok(Expr::CardsIn(sel));
                        }
                    }
                    Ok(Expr::Count(CountWhat::Cards, None))
                }
                Some(c) => Ok(Expr::Count(c, None)),
                None => self.err(format!("cannot count '{what}'")),
            };
        }
        if self.kw("of") {
            self.i += 1;
            if self.starts_obj() || self.kw("msg") || self.kw("message") {
                let o = self.objref()?;
                return Ok(Expr::Prop(w, Some(o)));
            }
            let arg = self.primary()?;
            return Ok(Expr::Call(w, vec![arg]));
        }
        Ok(match lw.as_str() {
            "message" | "msg" => {
                let _ = self.eat_kw("box");
                Expr::Msg
            }
            _ => Expr::Call(w, vec![]),
        })
    }

    // ------------------------------------------------------------ statements

    fn target(&mut self) -> Res<Target> {
        if let Tok::Word(w) = self.peek().clone() {
            let lw = w.to_ascii_lowercase();
            if lw == "the" && (self.kw_at(1, "message") || self.kw_at(1, "msg")) {
                self.i += 2;
                let _ = self.eat_kw("box") || self.eat_kw("window");
                return Ok(Target::Msg);
            }
            if lw == "message" || lw == "msg" {
                self.i += 1;
                let _ = self.eat_kw("box") || self.eat_kw("window");
                return Ok(Target::Msg);
            }
            let mut j = 0;
            let mut ord = None;
            if let Some(n) = ORDINALS.iter().position(|o| *o == lw) {
                ord = Some((n + 1).to_string());
                j = 1;
            } else if lw == "last" || lw == "middle" {
                ord = Some(lw.clone());
                j = 1;
            }
            if let Tok::Word(k) = self.peek_at(j).clone() {
                if let Some(kind) = Self::chunk_kind(&k) {
                    if ord.is_some() || self.index_follows(j + 1) {
                        self.i += j + 1;
                        let from = match ord {
                            Some(o) => Expr::Lit(o),
                            None => self.primary()?,
                        };
                        let to = if self.eat_kw("to") { Some(Box::new(self.primary()?)) } else { None };
                        self.expect_of()?;
                        let of = self.target()?;
                        return Ok(Target::Chunk { kind, from: from.into(), to, of: of.into() });
                    }
                }
            }
            if self.starts_obj() {
                return Ok(Target::Obj(self.objref()?));
            }
            self.i += 1;
            return Ok(Target::Var(w));
        }
        self.err("a variable or field was expected")
    }

    fn skip_line(&mut self) {
        while !matches!(self.peek(), Tok::Nl) {
            self.i += 1;
        }
    }

    /// A statement; if it does not parse, it becomes a [`Stmt::Fail`] (the rest of its line is
    /// dropped) so only that statement stops the script, not the whole handler. `if` and `repeat`
    /// headers cannot be skipped over safely, so their errors still reach the handler.
    fn stmt_recover(&mut self) -> Res<Stmt> {
        if self.kw("if") || self.kw("repeat") {
            return self.stmt();
        }
        let line = self.line();
        // The menu bar is not here: a line that builds or sets a menu item is skipped (harmless).
        let mut n = 0;
        while self.i + n < self.t.len() && !matches!(self.peek_at(n), Tok::Nl) {
            if matches!(self.peek_at(n), Tok::Word(w) if matches!(w.to_ascii_lowercase().as_str(), "menuitem" | "menubar" | "menuitems")) {
                self.skip_line();
                return Ok(Stmt::Unsupported("menuitem".into()));
            }
            n += 1;
        }
        match self.stmt() {
            Ok(s) => Ok(s),
            Err(e) => {
                self.skip_line();
                self.notes.push(e.clone());
                Ok(Stmt::Fail(format!("line {line}: {}", e.msg)))
            }
        }
    }

    fn end_of_stmt(&mut self) -> Res<()> {
        if matches!(self.peek(), Tok::Nl) {
            return Ok(());
        }
        // After a one-line "then" body an "else" may follow on the same line.
        if self.kw("else") {
            return Ok(());
        }
        self.err("this line has something extra at its end")
    }

    fn stmt(&mut self) -> Res<Stmt> {
        let w = self.word()?;
        let lw = w.to_ascii_lowercase();
        let s = match lw.as_str() {
            "put" => {
                let e = self.expr()?;
                let mode = if self.eat_kw("into") {
                    Some(PutMode::Into)
                } else if self.eat_kw("before") {
                    Some(PutMode::Before)
                } else if self.eat_kw("after") {
                    Some(PutMode::After)
                } else {
                    None
                };
                match mode {
                    Some(m) => Stmt::Put { e, mode: m, dest: self.target()? },
                    None => Stmt::Put { e, mode: PutMode::Into, dest: Target::Msg },
                }
            }
            "get" => Stmt::Get(self.expr()?),
            "global" => {
                let mut v = vec![self.word()?];
                while self.eat_sym(",") {
                    v.push(self.word()?);
                }
                Stmt::Global(v)
            }
            "set" => {
                self.eat_kw("the");
                let prop = self.word()?;
                let obj = if self.eat_kw("of") { Some(self.objref()?) } else { None };
                self.expect_kw("to")?;
                // "set the loc of me to 50,60": a list is one value with commas in it.
                let mut e = self.expr()?;
                while self.eat_sym(",") {
                    let more = self.expr()?;
                    e = Expr::Bin(BinOp::Cat, Expr::Bin(BinOp::Cat, e.into(), Expr::Lit(",".into()).into()).into(), more.into());
                }
                Stmt::Set { prop, obj, e }
            }
            "if" => return self.if_stmt(),
            "repeat" => return self.repeat_stmt(),
            "exit" => {
                if self.eat_kw("repeat") {
                    Stmt::ExitRepeat
                } else if self.eat_kw("to") {
                    self.word()?;
                    Stmt::ExitAll
                } else {
                    self.word()?;
                    Stmt::ExitHandler
                }
            }
            "next" => {
                self.expect_kw("repeat")?;
                Stmt::NextRepeat
            }
            "go" => {
                self.eat_kw("to");
                self.eat_kw("the");
                if self.eat_kw("back") {
                    Stmt::GoBack
                } else if self.kw("home") || self.kw("stack") || self.kw("background") || self.kw("bkgnd") || self.kw("bg") {
                    let what = self.word()?;
                    self.skip_line();
                    return Ok(Stmt::Unsupported(format!("go {what}")));
                } else if matches!(self.peek(), Tok::Str(_)) {
                    Stmt::Go(ObjRef::Card(Sel::Expr(self.concat()?.into())))
                } else if self.starts_obj() {
                    let r = self.objref()?;
                    if !matches!(r, ObjRef::Card(_) | ObjRef::CardIn(..)) {
                        return self.err("go: only cards are supported");
                    }
                    Stmt::Go(r)
                } else if let Some(o) = self.ord_prefix() {
                    // "go next" / "go previous"
                    Stmt::Go(ObjRef::Card(Sel::Ord(o)))
                } else {
                    // "go to it" / "go to x": a card name or number held in a variable
                    Stmt::Go(ObjRef::Card(Sel::Expr(self.concat()?.into())))
                }
            }
            "show" | "hide" => {
                let r = self.objref()?;
                // "show button x at 10,20": move it (by its centre), then show it.
                let at = if lw == "show" && self.eat_kw("at") {
                    let mut e = self.expr()?;
                    while self.eat_sym(",") {
                        let more = self.expr()?;
                        e = Expr::Bin(BinOp::Cat, Expr::Bin(BinOp::Cat, e.into(), Expr::Lit(",".into()).into()).into(), more.into());
                    }
                    Some(e)
                } else {
                    None
                };
                Stmt::ShowHide(r, lw == "show", at)
            }
            "ask" | "answer" if self.kw("file") || self.kw("program") || self.kw("password") => {
                let what = self.word()?;
                self.skip_line();
                return Ok(Stmt::Unsupported(format!("{lw} {what}")));
            }
            "answer" => {
                let msg = self.expr()?;
                let mut btns = Vec::new();
                if self.eat_kw("with") {
                    btns.push(self.concat()?);
                    while self.eat_kw("or") {
                        btns.push(self.concat()?);
                    }
                }
                if btns.len() > 3 {
                    return self.err("answer takes at most three buttons");
                }
                Stmt::Answer { msg, btns }
            }
            "ask" => {
                let msg = self.expr()?;
                let def = if self.eat_kw("with") { Some(self.expr()?) } else { None };
                Stmt::Ask { msg, def }
            }
            "send" => {
                let msg = self.concat()?;
                let to = if self.eat_kw("to") { Some(self.objref()?) } else { None };
                Stmt::Send { msg, to }
            }
            "pass" => Stmt::Pass(self.word()?),
            "return" => {
                if matches!(self.peek(), Tok::Nl) {
                    Stmt::Return(None)
                } else {
                    Stmt::Return(Some(self.expr()?))
                }
            }
            _ => {
                // A command: skip its arguments up to the line end.
                let mut args = Vec::new();
                let simple = matches!(self.peek(), Tok::Nl);
                if !simple && !KNOWN_UNSUPPORTED.contains(&lw.as_str()) {
                    args.push(self.expr()?);
                    while self.eat_sym(",") {
                        args.push(self.expr()?);
                    }
                }
                if KNOWN_UNSUPPORTED.contains(&lw.as_str()) {
                    while !matches!(self.peek(), Tok::Nl) {
                        self.i += 1;
                    }
                    return Ok(Stmt::Unsupported(w));
                }
                Stmt::Call(w, args)
            }
        };
        self.end_of_stmt()?;
        Ok(s)
    }

    fn block(&mut self) -> Res<Vec<(Stmt, u32)>> {
        let mut v = Vec::new();
        loop {
            self.skip_nl();
            if self.at_end() {
                return self.err("the block is not closed with 'end'");
            }
            if self.kw("end") || self.kw("else") {
                return Ok(v);
            }
            let line = self.line();
            let s = self.stmt_recover()?;
            v.push((s, line));
        }
    }

    /// The `end if` / `end repeat` of a block. HyperCard let a handler's own `end <name>` close
    /// blocks left open (real stacks rely on it): then nothing is consumed and this says false.
    fn close_block(&mut self, what: &str) -> Res<bool> {
        self.skip_nl();
        if self.kw("end") && !self.kw_at(1, what) {
            return Ok(false);
        }
        self.expect_kw("end")?;
        self.expect_kw(what)?;
        Ok(true)
    }

    fn if_stmt(&mut self) -> Res<Stmt> {
        let cond = self.expr()?;
        self.skip_nl();
        self.expect_kw("then")?;
        let mut then = Vec::new();
        let mut els = Vec::new();
        if matches!(self.peek(), Tok::Nl) {
            // block form
            then = self.block()?;
            if self.eat_kw("else") {
                if matches!(self.peek(), Tok::Nl) {
                    els = self.block()?;
                } else {
                    let line = self.line();
                    els.push((self.stmt()?, line));
                }
            }
            if self.close_block("if")? {
                self.end_of_stmt()?;
            }
        } else {
            let line = self.line();
            then.push((self.stmt_no_end()?, line));
            let save = self.i;
            self.skip_nl();
            if self.eat_kw("else") {
                if matches!(self.peek(), Tok::Nl) {
                    els = self.block()?;
                    self.close_block("if")?;
                } else {
                    let line = self.line();
                    els.push((self.stmt_no_end()?, line));
                }
            } else {
                self.i = save;
            }
            self.end_of_stmt()?;
        }
        Ok(Stmt::If { cond, then, els })
    }

    /// A statement on a one-line `if`: it may be followed by `else` on the same line.
    fn stmt_no_end(&mut self) -> Res<Stmt> {
        self.stmt_recover()
    }

    fn repeat_stmt(&mut self) -> Res<Stmt> {
        let kind = if self.eat_kw("forever") {
            RepeatKind::Forever
        } else if self.eat_kw("while") {
            RepeatKind::While(self.expr()?)
        } else if self.eat_kw("until") {
            RepeatKind::Until(self.expr()?)
        } else if self.eat_kw("with") {
            let var = self.word()?;
            if !self.eat_sym("=") {
                return self.err("'=' was expected");
            }
            let from = self.expr()?;
            let down = if self.eat_kw("down") {
                self.expect_kw("to")?;
                true
            } else {
                self.expect_kw("to")?;
                false
            };
            RepeatKind::With { var, from, to: self.expr()?, down }
        } else {
            self.eat_kw("for");
            let n = self.expr()?;
            self.eat_kw("times");
            RepeatKind::Times(n)
        };
        let body = self.block()?;
        if self.close_block("repeat")? {
            self.end_of_stmt()?;
        }
        Ok(Stmt::Repeat { kind, body })
    }
}

// ---------------------------------------------------------------- compiler

struct LoopCtx {
    breaks: Vec<usize>,
    conts: Vec<usize>,
}

struct Comp {
    code: Vec<Ins>,
    lines: Vec<u32>,
    loops: Vec<LoopCtx>,
    hidden: u32,
}

fn lit(s: &str) -> Expr {
    Expr::Lit(s.into())
}

impl Comp {
    fn emit(&mut self, i: Ins, line: u32) -> usize {
        self.code.push(i);
        self.lines.push(line);
        self.code.len() - 1
    }
    fn here(&self) -> usize {
        self.code.len()
    }
    fn patch(&mut self, at: usize, to: usize) {
        match &mut self.code[at] {
            Ins::Jmp(t) | Ins::JmpIfNot(_, t) => *t = to,
            _ => {}
        }
    }
    fn put(&mut self, var: &str, e: Expr, line: u32) {
        self.emit(Ins::Put { e, mode: PutMode::Into, dest: Target::Var(var.into()) }, line);
    }

    fn block(&mut self, b: &[(Stmt, u32)]) -> Res<()> {
        for (s, l) in b {
            self.stmt(s, *l)?;
        }
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt, line: u32) -> Res<()> {
        match s {
            Stmt::Put { e, mode, dest } => {
                self.emit(Ins::Put { e: e.clone(), mode: *mode, dest: dest.clone() }, line);
            }
            Stmt::Get(e) => {
                self.emit(Ins::Get(e.clone()), line);
            }
            Stmt::Global(v) => {
                self.emit(Ins::Global(v.clone()), line);
            }
            Stmt::Set { prop, obj, e } => {
                self.emit(Ins::Set { prop: prop.clone(), obj: obj.clone(), e: e.clone() }, line);
            }
            Stmt::Go(r) => {
                self.emit(Ins::Go(r.clone()), line);
            }
            Stmt::GoBack => {
                self.emit(Ins::GoBack, line);
            }
            Stmt::Fail(m) => {
                self.emit(Ins::Fail(m.clone()), line);
            }
            Stmt::ShowHide(r, b, at) => {
                if let Some(e) = at {
                    self.emit(Ins::Set { prop: "loc".into(), obj: Some(r.clone()), e: e.clone() }, line);
                }
                self.emit(Ins::ShowHide(r.clone(), *b), line);
            }
            Stmt::Answer { msg, btns } => {
                self.emit(Ins::Answer { msg: msg.clone(), btns: btns.clone() }, line);
            }
            Stmt::Ask { msg, def } => {
                self.emit(Ins::Ask { msg: msg.clone(), def: def.clone() }, line);
            }
            Stmt::Send { msg, to } => {
                self.emit(Ins::Send { msg: msg.clone(), to: to.clone() }, line);
            }
            Stmt::Pass(n) => {
                self.emit(Ins::Pass(n.clone()), line);
            }
            Stmt::Return(e) => {
                self.emit(Ins::Return(e.clone()), line);
            }
            Stmt::Call(n, a) => {
                self.emit(Ins::Call(n.clone(), a.clone()), line);
            }
            Stmt::Unsupported(n) => {
                self.emit(Ins::Unsupported(n.clone()), line);
            }
            Stmt::ExitHandler => {
                self.emit(Ins::ExitHandler, line);
            }
            Stmt::ExitAll => {
                self.emit(Ins::ExitAll, line);
            }
            Stmt::ExitRepeat => {
                let j = self.emit(Ins::Jmp(0), line);
                match self.loops.last_mut() {
                    Some(l) => l.breaks.push(j),
                    None => return Err(ParseError::new("'exit repeat' outside a repeat", line)),
                }
            }
            Stmt::NextRepeat => {
                let j = self.emit(Ins::Jmp(0), line);
                match self.loops.last_mut() {
                    Some(l) => l.conts.push(j),
                    None => return Err(ParseError::new("'next repeat' outside a repeat", line)),
                }
            }
            Stmt::If { cond, then, els } => {
                let jf = self.emit(Ins::JmpIfNot(cond.clone(), 0), line);
                self.block(then)?;
                if els.is_empty() {
                    let e = self.here();
                    self.patch(jf, e);
                } else {
                    let jend = self.emit(Ins::Jmp(0), line);
                    let e = self.here();
                    self.patch(jf, e);
                    self.block(els)?;
                    let e = self.here();
                    self.patch(jend, e);
                }
            }
            Stmt::Repeat { kind, body } => self.repeat(kind, body, line)?,
        }
        Ok(())
    }

    fn repeat(&mut self, kind: &RepeatKind, body: &[(Stmt, u32)], line: u32) -> Res<()> {
        self.hidden += 1;
        let h = format!("#{}", self.hidden);
        let var = |n: &str| Expr::Var(n.to_string());
        let bin = |op, a: Expr, b: Expr| Expr::Bin(op, a.into(), b.into());
        let mut top = self.here();
        let mut exit_jmp = None;
        let mut step: Option<(String, BinOp)> = None;
        match kind {
            RepeatKind::Forever => {}
            RepeatKind::While(c) => exit_jmp = Some(self.emit(Ins::JmpIfNot(c.clone(), 0), line)),
            RepeatKind::Until(c) => exit_jmp = Some(self.emit(Ins::JmpIfNot(Expr::Not(c.clone().into()), 0), line)),
            RepeatKind::Times(n) => {
                self.put(&h, n.clone(), line);
                top = self.here();
                exit_jmp = Some(self.emit(Ins::JmpIfNot(bin(BinOp::Gt, var(&h), lit("0")), 0), line));
                step = Some((h.clone(), BinOp::Sub));
            }
            RepeatKind::With { var: v, from, to, down } => {
                let hend = format!("{h}e");
                self.put(v, from.clone(), line);
                self.put(&hend, to.clone(), line);
                top = self.here();
                let op = if *down { BinOp::Ge } else { BinOp::Le };
                exit_jmp = Some(self.emit(Ins::JmpIfNot(bin(op, var(v), var(&hend)), 0), line));
                step = Some((v.clone(), if *down { BinOp::Sub } else { BinOp::Add }));
            }
        }
        self.loops.push(LoopCtx { breaks: vec![], conts: vec![] });
        self.block(body)?;
        let ctx = self.loops.pop().unwrap();
        let cont = self.here();
        if let Some((v, op)) = step {
            self.put(&v, bin(op, var(&v), lit("1")), line);
        }
        self.emit(Ins::Jmp(top), line);
        let end = self.here();
        if let Some(j) = exit_jmp {
            self.patch(j, end);
        }
        for b in ctx.breaks {
            self.patch(b, end);
        }
        for c in ctx.conts {
            self.patch(c, cont);
        }
        Ok(())
    }
}

fn compile(body: &[(Stmt, u32)]) -> Res<(Vec<Ins>, Vec<u32>)> {
    let mut c = Comp { code: vec![], lines: vec![], loops: vec![], hidden: 0 };
    c.block(body)?;
    Ok((c.code, c.lines))
}

/// Parses one statement from a string (for `send "go next" to ...`) and compiles it.
pub fn parse_command(text: &str) -> Res<(Vec<Ins>, Vec<u32>)> {
    let mut p = P { t: lex(text)?, i: 0, notes: vec![] };
    p.skip_nl();
    let line = p.line();
    let s = p.stmt()?;
    compile(&[(s, line)])
}

/// Parses a whole script. A handler whose body does not parse stays in the script and fails with
/// the message when it runs; the other handlers are unaffected.
pub fn parse_script(src: &str) -> Script {
    let mut script = Script::default();
    let toks = match lex(src) {
        Ok(t) => t,
        Err(e) => {
            script.errors.push(e);
            return script;
        }
    };
    let mut p = P { t: toks, i: 0, notes: vec![] };
    loop {
        p.skip_nl();
        if p.at_end() {
            break;
        }
        let line = p.line();
        let is_func = if p.kw("on") {
            false
        } else if p.kw("function") {
            true
        } else {
            script.errors.push(ParseError::new("a script holds 'on' and 'function' handlers", line));
            while !matches!(p.peek(), Tok::Nl) {
                p.i += 1;
            }
            continue;
        };
        p.i += 1;
        let name = match p.word() {
            Ok(n) => n,
            Err(e) => {
                script.errors.push(e);
                break;
            }
        };
        let mut params = Vec::new();
        while !matches!(p.peek(), Tok::Nl) {
            match p.word() {
                Ok(w) => params.push(w),
                Err(e) => {
                    script.errors.push(e);
                    break;
                }
            }
            if !p.eat_sym(",") {
                break;
            }
        }
        let result = (|| -> Res<(Vec<Ins>, Vec<u32>)> {
            let body = p.block()?;
            p.expect_kw("end")?;
            if !p.eat_kw(&name) {
                return p.err(format!("'end {name}' was expected"));
            }
            compile(&body)
        })();
        let (code, lines) = match result {
            Ok(c) => c,
            Err(e) => {
                // Skip to this handler's "end <name>" so the next handler still parses.
                loop {
                    if p.at_end() {
                        break;
                    }
                    if p.kw("end") && p.kw_at(1, &name) {
                        p.i += 2;
                        break;
                    }
                    p.i += 1;
                }
                script.errors.push(e.clone());
                (vec![Ins::Fail(format!("line {}: {}", e.line, e.msg))], vec![e.line])
            }
        };
        script.errors.append(&mut p.notes);
        script.handlers.push(Handler { name, is_func, params, code, lines });
    }
    script
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handlers_and_functions_are_found() {
        let s = parse_script("on mouseUp\n  go next\nend mouseUp\nfunction twice x\n  return x * 2\nend twice\n");
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert!(s.find("MOUSEUP", false).is_some());
        assert_eq!(s.handlers[s.find("twice", true).unwrap()].params, vec!["x"]);
    }

    #[test]
    fn a_bad_handler_does_not_break_the_next_one() {
        let s = parse_script("on a\n  put 1 into\nend a\non b\n  go next\nend b\n");
        assert_eq!(s.errors.len(), 1);
        assert!(matches!(s.handlers[0].code[0], Ins::Fail(_)));
        assert!(matches!(s.handlers[1].code[0], Ins::Go(_)));
    }

    #[test]
    fn if_forms_parse() {
        let src = "on a\n if 1 = 1 then put 1 into x else put 2 into x\n if x then\n put 1\n else\n put 2\n end if\n if x then put 3\n else put 4\nend a\n";
        let s = parse_script(src);
        assert!(s.errors.is_empty(), "{:?}", s.errors);
    }

    #[test]
    fn unknown_commands_are_unsupported_not_skipped() {
        let s = parse_script("on a\n beep 2\n play \"x\"\nend a\n");
        assert!(matches!(s.handlers[0].code[1], Ins::Unsupported(_)));
    }

    #[test]
    fn repeat_forms_compile() {
        let src = "on a\n repeat 3 times\n put 1\n end repeat\n repeat with i = 1 to 3\n exit repeat\n end repeat\n repeat while x\n next repeat\n end repeat\n repeat until x\n end repeat\n repeat forever\n exit repeat\n end repeat\nend a\n";
        let s = parse_script(src);
        assert!(s.errors.is_empty(), "{:?}", s.errors);
    }

    #[test]
    fn exit_repeat_outside_a_loop_is_an_error() {
        let s = parse_script("on a\n exit repeat\nend a\n");
        assert_eq!(s.errors.len(), 1);
    }
}
