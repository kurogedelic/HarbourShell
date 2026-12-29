//! Guests in a Harbour window (experimental): classic Macintosh applications, LÖVE games and
//! console games.
//!
//! Each runs in its own process, so a crash or a hang there never takes the shell with it: a
//! Macintosh application in `harbour-classic-host` (built from `tools/classic_probe`; the
//! emulator's licence stays in that program), a `.love` file in LÖVE with `tools/sdl_guest`
//! preloaded, a console game in `tools/retro_host` with a libretro core. All send pictures and
//! take input the same way; this app only shows and passes on.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

use crate::assets::AssetStore;
use crate::gfx::{Canvas, Color, Image, Rect};
use crate::grid;
use crate::keys::{Keycode, Mod};
use crate::launcher::installer::{cores_dir, InstallReq};
use crate::launcher::app::{AppAction, Ctx, LauncherApp, Sizing};
use crate::launcher::widgets::{self, PointerEvent};
use crate::ui;

/// The guest's menu titles, in a row of their own at the top of the window.
const MENU_H: i32 = 16;
const ITEM_H: i32 = 14;
/// The host says it is alive every second; after this long without a word it is ended.
const SILENT: Duration = Duration::from_secs(30);

enum Said {
    Alive,
    Frame(u32, u32, Vec<u8>),
    Menus(Vec<Menu>),
    Failed(String),
}

struct Menu {
    id: i64,
    title: String,
    items: Vec<Item>,
}

struct Item {
    number: i64,
    text: String,
    on: bool,
    sep: bool,
    check: bool,
}

struct Host {
    child: Child,
    input: Option<ChildStdin>,
    said: Receiver<Said>,
    heard: Instant,
}

impl Drop for Host {
    fn drop(&mut self) {
        // Closing its input asks the guest to leave: a game then writes its save. One that does
        // not go in time is stopped. Its pictures are taken meanwhile so it is not left waiting.
        drop(self.input.take());
        let until = Instant::now() + LEAVE;
        while Instant::now() < until && matches!(self.child.try_wait(), Ok(None)) {
            while self.said.try_recv().is_ok() {}
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What runs the file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Runner {
    Classic,
    Love,
    /// A console game in a libretro core.
    Core,
}

/// A console Harbour can play: the file's extension, its libretro core and the Debian package
/// the core comes in. A row is added once the core has been seen to keep up on the Cardputer.
pub struct Console {
    pub extension: &'static str,
    core: &'static str,
    package: &'static str,
    name: &'static str,
}

pub const CONSOLES: &[Console] = &[Console { extension: "nes", core: "nestopia_libretro.so", package: "libretro-nestopia", name: "NES" }];

fn console_for(path: &Path) -> Option<&'static Console> {
    let e = path.extension()?.to_str()?;
    CONSOLES.iter().find(|c| c.extension.eq_ignore_ascii_case(e))
}

/// The core Harbour fetched, else one the system has.
fn core_path(core: &str) -> PathBuf {
    let fetched = cores_dir().join(core);
    let system = PathBuf::from(format!("/usr/lib/{}-linux-gnu/libretro", std::env::consts::ARCH)).join(core);
    if !fetched.is_file() && system.is_file() { system } else { fetched }
}

/// `name` from the environment, else `beside` the shell's own program.
fn program(name: &str, beside: &str) -> PathBuf {
    if let Some(p) = std::env::var_os(name) {
        return p.into();
    }
    let here = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(beside)));
    here.unwrap_or_else(|| beside.into())
}

/// LÖVE and the preloaded library that makes it a guest (Linux only).
fn love_parts() -> (PathBuf, PathBuf) {
    let love = std::env::var_os("HARBOUR_LOVE").map_or_else(|| PathBuf::from("/usr/bin/love"), PathBuf::from);
    (love, program("HARBOUR_SDL_SHIM", "harbour-sdl-shim.so"))
}

/// Games the user has said may run, this session: path, size and time of change.
static APPROVED: Mutex<Vec<(PathBuf, u64, Option<SystemTime>)>> = Mutex::new(Vec::new());

fn stamp(path: &Path) -> (PathBuf, u64, Option<SystemTime>) {
    let m = std::fs::metadata(path).ok();
    (path.to_path_buf(), m.as_ref().map_or(0, |m| m.len()), m.and_then(|m| m.modified().ok()))
}

/// SDL's scancode for a key.
fn scancode(sym: i32) -> i32 {
    const MARKS: [(u8, i32); 16] = [(13, 40), (27, 41), (8, 42), (9, 43), (32, 44), (b'-', 45), (b'=', 46), (b'[', 47), (b']', 48), (b'\\', 49), (b';', 51), (b'\'', 52), (b'`', 53), (b',', 54), (b'.', 55), (b'/', 56)];
    match sym {
        _ if sym & (1 << 30) != 0 => sym & !(1 << 30),
        97..=122 => sym - 97 + 4,
        49..=57 => sym - 49 + 30,
        48 => 39,
        127 => 76,
        _ => MARKS.iter().find(|m| i32::from(m.0) == sym).map_or(0, |m| m.1),
    }
}

/// `HARBOUR_CLASSIC_HOST`, else the program beside the shell.
fn host_program() -> PathBuf {
    program("HARBOUR_CLASSIC_HOST", "harbour-classic-host")
}

fn parse_menus(json: &str) -> Vec<Menu> {
    let Ok(Value::Array(menus)) = serde_json::from_str(json) else { return Vec::new() };
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    menus
        .iter()
        .map(|m| Menu {
            id: m["id"].as_i64().unwrap_or(0),
            title: text(&m["title"]),
            items: m["items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|i| Item {
                    number: i["n"].as_i64().unwrap_or(0),
                    text: text(&i["t"]),
                    on: i["on"].as_bool().unwrap_or(false),
                    sep: i["sep"].as_bool().unwrap_or(false),
                    check: i["check"].as_bool().unwrap_or(false),
                })
                .collect(),
        })
        .collect()
}

/// One message from the host, or None at the end of its output.
fn read_message(out: &mut impl BufRead) -> Option<Said> {
    let mut line = String::new();
    if out.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let (kind, rest) = line.trim_end().split_once(' ').unwrap_or((line.trim_end(), ""));
    Some(match kind {
        "F" => {
            let (w, h) = rest.split_once(' ')?;
            let (w, h): (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
            if w > 2048 || h > 2048 {
                return None;
            }
            let mut pixels = vec![0; w as usize * h as usize * 4];
            out.read_exact(&mut pixels).ok()?;
            Said::Frame(w, h, pixels)
        }
        "M" => Said::Menus(parse_menus(rest)),
        "E" => Said::Failed(rest.to_string()),
        _ => Said::Alive,
    })
}

impl Host {
    fn start(runner: Runner, needs: &Path, app: &Path) -> Result<Host, String> {
        let (program, mut command) = match runner {
            Runner::Classic => (host_program(), Command::new(host_program())),
            Runner::Love => {
                let shim = love_parts().1;
                if !shim.is_file() {
                    return Err("harbour-sdl-shim.so is missing from this Harbour".into());
                }
                let mut c = Command::new(needs);
                c.env("HG_HOST", "1").env("LD_PRELOAD", shim).env("SDL_VIDEODRIVER", "offscreen").env("LOVE_GRAPHICS_USE_OPENGLES", "1");
                (needs.to_path_buf(), c)
            }
            Runner::Core => {
                let host = program("HARBOUR_RETRO_HOST", "harbour-retro-host");
                if !host.is_file() {
                    return Err("harbour-retro-host is missing from this Harbour".into());
                }
                let mut c = Command::new(&host);
                c.arg(needs);
                (host, c)
            }
        };
        let mut child = command
            .arg(app)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{}: {e}", program.display()))?;
        let (Some(input), Some(out)) = (child.stdin.take(), child.stdout.take()) else { return Err("no pipes".into()) };
        // A few messages at most wait here: a guest that is not being listened to pauses.
        let (send, said) = sync_channel(3);
        std::thread::spawn(move || {
            let mut out = BufReader::new(out);
            while let Some(m) = read_message(&mut out) {
                if send.send(m).is_err() {
                    break;
                }
            }
        });
        Ok(Host { child, input: Some(input), said, heard: Instant::now() })
    }
}

/// Without the host there is nothing this app could run, so Home leaves it out.
pub fn available() -> bool {
    host_program().is_file()
}

/// The Macintosh key code of a character on a US keyboard.
fn mac_key(ch: char) -> Option<u8> {
    const LETTERS: [u8; 26] = [0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16, 6];
    const DIGITS: [u8; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
    const MARKS: &[(&str, u8)] = &[
        ("-_", 27), ("=+", 24), ("[{", 33), ("]}", 30), (";:", 41), ("'\"", 39), (",<", 43), (".>", 47), ("/?", 44), ("\\|", 42), ("`~", 50), (" ", 49),
    ];
    const SHIFTED_DIGITS: &str = ")!@#$%^&*(";
    let lower = ch.to_ascii_lowercase();
    match lower {
        'a'..='z' => Some(LETTERS[lower as usize - 'a' as usize]),
        '0'..='9' => Some(DIGITS[lower as usize - '0' as usize]),
        _ => SHIFTED_DIGITS
            .find(ch)
            .map(|i| DIGITS[i])
            .or_else(|| MARKS.iter().find(|(set, _)| set.contains(ch)).map(|m| m.1)),
    }
}

/// How long a game's keys stay over its picture.
const HINT: Duration = Duration::from_secs(4);

/// How long a guest has to leave by itself when its window closes.
const LEAVE: Duration = Duration::from_millis(600);

pub struct Classic {
    runner: Runner,
    /// What runs the file (LÖVE, or a core), and whether this system can install it (apt).
    needs: PathBuf,
    can_install: bool,
    /// The console of the game in this window.
    console: Option<&'static Console>,
    /// The keys shown over a game that has just started: until when, and whether sound is off.
    hint: Option<(Instant, bool)>,
    hinted: bool,
    /// The file the running guest was started with.
    running: PathBuf,
    /// The game that waits for what runs it.
    wanted: PathBuf,
    /// A game was opened and what runs it is not there yet.
    missing: bool,
    /// A game waiting for the user's word that it may run.
    asking: Option<PathBuf>,
    host: Option<Host>,
    /// Applications found in the Classic folder, to choose from.
    files: Vec<PathBuf>,
    cursor: usize,
    name: String,
    frame: Option<Image>,
    menus: Vec<Menu>,
    /// The menu pulled down.
    open: Option<usize>,
    /// The row of `open` under the pointer.
    over: Option<usize>,
    whole: bool,
    held: bool,
    error: Option<String>,
}

impl Classic {
    fn new() -> Classic {
        let dir = std::env::var_os("HARBOUR_CLASSIC_DIR")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Classic")));
        let mut files: Vec<PathBuf> = dir
            .and_then(|d| std::fs::read_dir(d).ok())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
            .collect();
        files.sort();
        Classic { runner: Runner::Classic, needs: love_parts().0, can_install: cfg!(target_os = "linux"), console: None, hint: None, hinted: false, wanted: PathBuf::new(), running: PathBuf::new(), missing: false, asking: None, host: None, files, cursor: 0, name: String::new(), frame: None, menus: Vec::new(), open: None, over: None, whole: false, held: false, error: None }
    }

    fn run(&mut self, app: &Path) -> Result<(), String> {
        self.host = None;
        (self.frame, self.open, self.over, self.error, self.held) = (None, None, None, None, false);
        self.menus.clear();
        self.name = app.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        (self.hint, self.hinted) = (None, false);
        self.running = app.to_path_buf();
        self.host = Some(Host::start(self.runner, &self.needs, app)?);
        // Wait a moment for the first picture, so that the desk can size the window to it.
        let until = Instant::now() + Duration::from_secs(if self.runner == Runner::Classic { 2 } else { 4 });
        while self.frame.is_none() && self.error.is_none() && self.host.is_some() && Instant::now() < until {
            self.receive();
            std::thread::sleep(Duration::from_millis(10));
        }
        match (&self.frame, self.error.take()) {
            (None, Some(e)) => {
                self.host = None;
                Err(e)
            }
            (_, e) => {
                self.error = e;
                Ok(())
            }
        }
    }

    /// Take what the host has said. True when the window should be drawn again.
    fn receive(&mut self) -> bool {
        let mut changed = false;
        loop {
            let Some(host) = &mut self.host else { return changed };
            match host.said.try_recv() {
                Ok(said) => {
                    host.heard = Instant::now();
                    match said {
                        Said::Alive => {}
                        Said::Frame(w, h, pixels) => self.frame = Image::from_rgba(w, h, pixels),
                        Said::Menus(menus) => (self.menus, self.open) = (menus, None),
                        Said::Failed(e) => self.error = Some(e),
                    }
                    changed = true;
                }
                Err(TryRecvError::Empty) => {
                    if host.heard.elapsed() > SILENT {
                        self.host = None;
                        self.error = Some("The application stopped answering".into());
                        changed = true;
                    }
                    return changed;
                }
                Err(TryRecvError::Disconnected) => {
                    self.host = None;
                    self.error.get_or_insert_with(|| "The application has quit".into());
                    return true;
                }
            }
        }
    }

    fn tell(&mut self, line: String) {
        if let Some(input) = self.host.as_mut().and_then(|h| h.input.as_mut()) {
            let _ = writeln!(input, "{line}").and_then(|_| input.flush());
        }
    }

    /// The guest's menus take a row of their own; a game has none.
    /// A game takes the keys as they are pressed and let go, and has no menus of its own.
    fn game(&self) -> bool {
        self.runner != Runner::Classic
    }

    fn menu_h(&self) -> i32 {
        if self.runner == Runner::Classic { MENU_H } else { 0 }
    }

    /// Where the guest's picture is drawn: under the menu row, in the middle when there is room.
    /// A game's picture that is bigger than the window is made to fit.
    fn place(&self) -> Rect {
        let (mut w, mut h) = self.frame.as_ref().map_or((0, 0), |f| (f.width() as i32, f.height() as i32));
        let top = grid::BAR_H + self.menu_h();
        let (room_w, room_h) = (grid::sw(), grid::sh() - top);
        if self.game() && w > 0 && h > 0 && room_w >= 2 * w && room_h >= 2 * h {
            // A desk window with room to spare: whole multiples keep the pixels square.
            let k = (room_w / w).min(room_h / h);
            (w, h) = (w * k, h * k);
        }
        if self.game() && (w > room_w || h > room_h) {
            (w, h) = if w * room_h > h * room_w { (room_w, h * room_w / w) } else { (w * room_h / h, room_h) };
        }
        Rect::new(((room_w - w) / 2).max(0), top + ((room_h - h) / 2).max(0), w.max(1) as u32, h.max(1) as u32)
    }

    /// A point of the window as `row column` of the guest's picture.
    fn spot(&self, x: i32, y: i32) -> String {
        let at = self.place();
        let (w, h) = self.frame.as_ref().map_or((1, 1), |f| (f.width() as i32, f.height() as i32));
        format!("{} {}", (y - at.y()) * h / at.height() as i32, (x - at.x()) * w / at.width() as i32)
    }

    fn game_key(&mut self, key: Keycode, mods: Mod, down: bool) {
        let sym = key.into_i32();
        self.tell(format!("k {sym} {} {} {}", scancode(sym), u8::from(down), mods.bits()));
    }

    fn title_cells(&self, ctx: &Ctx) -> Vec<(i32, i32)> {
        let mut x = 4;
        self.menus
            .iter()
            .map(|m| {
                let w = ctx.fs.measure_text(&m.title) + 12;
                let cell = (x, w);
                x += w;
                cell
            })
            .collect()
    }

    /// The pulled down menu's box. A menu too long for the window is laid out in two columns.
    fn menu_rows(&self, ctx: &Ctx) -> Vec<Rect> {
        let Some(open) = self.open else { return Vec::new() };
        let Some(menu) = self.menus.get(open) else { return Vec::new() };
        let width = menu.items.iter().map(|i| ctx.fs.measure_text(&i.text) + 28).max().unwrap_or(0).max(96);
        let top = grid::BAR_H + MENU_H;
        let per = ((grid::sh() - top) / ITEM_H).max(1) as usize;
        let columns = menu.items.len().div_ceil(per).max(1) as i32;
        let left = self.title_cells(ctx)[open].0.min(grid::sw() - width * columns).max(0);
        (0..menu.items.len())
            .map(|i| Rect::new(left + width * (i / per) as i32, top + ITEM_H * (i % per) as i32, width as u32, ITEM_H as u32))
            .collect()
    }

    fn menu_click(&mut self, x: i32, y: i32, ctx: &Ctx) -> bool {
        if y >= grid::BAR_H && y < grid::BAR_H + MENU_H {
            let hit = self.title_cells(ctx).iter().position(|&(left, w)| x >= left && x < left + w);
            self.open = if hit == self.open { None } else { hit };
            self.over = None;
            return true;
        }
        let Some(open) = self.open else { return false };
        if let Some(i) = self.menu_rows(ctx).iter().position(|r| r.contains_point((x, y))) {
            let chosen = self.menus.get(open).and_then(|m| Some((m.id, m.items.get(i)?))).filter(|(_, item)| item.on && !item.sep);
            if let Some((id, number)) = chosen.map(|(id, item)| (id, item.number)) {
                self.tell(format!("menu {id} {number}"));
                self.open = None;
            }
        } else {
            self.open = None;
        }
        true
    }

    fn press(&mut self, code: u8, character: u8, command: bool) {
        if command {
            self.tell("K 55 0".into());
        }
        self.tell(format!("K {code} {character}"));
        self.tell(format!("U {code} {character}"));
        if command {
            self.tell("U 55 0".into());
        }
    }
}

/// Ask the host to open `path` here: it then also sizes the window to the application.
fn open(runner: Runner, path: PathBuf) -> AppAction {
    let app = match runner {
        Runner::Classic => "Classic",
        Runner::Love => "Love",
        Runner::Core => "Emulator",
    };
    AppAction::Open { app: Some(app.into()), path }
}

pub fn make_love() -> Box<dyn LauncherApp> {
    let mut app = Classic::new();
    (app.runner, app.files) = (Runner::Love, Vec::new());
    Box::new(app)
}

pub fn make_console() -> Box<dyn LauncherApp> {
    let mut app = Classic::new();
    (app.runner, app.files) = (Runner::Core, Vec::new());
    Box::new(app)
}

pub fn make() -> Box<dyn LauncherApp> {
    let mut app = Classic::new();
    if let Some(p) = std::env::var_os("HARBOUR_CLASSIC_APP") {
        if let Err(e) = app.run(Path::new(&p)) {
            app.error = Some(e);
        }
    }
    Box::new(app)
}

impl LauncherApp for Classic {
    fn title(&self) -> String {
        match self.runner {
            Runner::Classic => "Classic".into(),
            Runner::Love => "Love".into(),
            Runner::Core => "Emulator".into(),
        }
    }

    fn window_title(&self) -> String {
        if self.name.is_empty() { self.title() } else { self.name.clone() }
    }

    fn menu(&self) -> Vec<widgets::MenuItem> {
        if self.host.is_none() || self.runner != Runner::Classic {
            return Vec::new();
        }
        vec![widgets::MenuItem::new("whole", if self.whole { "Front window only" } else { "Whole screen" })]
    }

    fn menu_action(&mut self, id: &str, _ctx: &Ctx) -> AppAction {
        if id == "whole" {
            self.whole = !self.whole;
            self.tell(format!("whole {}", u8::from(self.whole)));
        }
        AppAction::None
    }

    fn open_path(&mut self, path: &Path) -> Result<(), String> {
        // Opening what already runs brings it forward; starting again would lose the game.
        if self.host.is_some() && self.running == path {
            return Ok(());
        }
        // A game is a program: it runs only once the user has said so.
        if self.runner == Runner::Core {
            let console = console_for(path).ok_or("Harbour has no emulator for this file")?;
            self.needs = core_path(console.core);
            self.console = Some(console);
        }
        self.missing = self.game() && !self.needs.is_file();
        if self.missing {
            self.wanted = path.to_path_buf();
            if !path.is_file() {
                return Err("No such file".into());
            }
            self.host = None;
            self.frame = None;
            self.error = None;
            self.asking = None;
            self.name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            return Ok(());
        }
        if self.runner == Runner::Love && !APPROVED.lock().is_ok_and(|a| a.contains(&stamp(path))) {
            if !path.is_file() {
                return Err("No such file".into());
            }
            self.host = None;
            self.frame = None;
            self.error = None;
            self.name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.asking = Some(path.to_path_buf());
            return Ok(());
        }
        self.asking = None;
        self.run(path)
    }

    fn takes_text(&self) -> bool {
        self.runner == Runner::Classic
    }

    fn key_up(&mut self, key: Keycode) {
        if self.game() {
            self.game_key(key, Mod::empty(), false);
        }
    }

    fn sizing(&self) -> Sizing {
        Sizing::Flexible
    }

    fn desk_size(&self) -> Option<(i32, i32)> {
        let f = self.frame.as_ref()?;
        // A console's picture is small for a desk: it asks for twice the size.
        let k = if self.runner == Runner::Core { 2 } else { 1 };
        Some((f.width() as i32 * k, f.height() as i32 * k + grid::BAR_H + self.menu_h()))
    }

    fn keep_awake(&self) -> bool {
        self.host.is_some()
    }

    fn key(&mut self, key: Keycode, mods: Mod, repeat: bool, _ctx: &Ctx) -> AppAction {
        if self.missing {
            return match key {
                Keycode::RETURN if !repeat && self.can_install => AppAction::Install(match self.console {
                    Some(c) => InstallReq::core(c.package, &format!("It plays {} games.", c.name)),
                    None => InstallReq::apt(&["love"], "LOVE runs .love games."),
                }),
                Keycode::ESCAPE => AppAction::Quit,
                _ => AppAction::None,
            };
        }
        if let Some(path) = &self.asking {
            match key {
                Keycode::RETURN if !repeat => {
                    if let Ok(mut approved) = APPROVED.lock() {
                        approved.push(stamp(path));
                    }
                    return open(self.runner, path.clone());
                }
                Keycode::ESCAPE => return AppAction::Quit,
                _ => return AppAction::None,
            }
        }
        if self.host.is_some() && self.game() {
            if !repeat {
                self.game_key(key, mods, true);
            }
            return AppAction::None;
        }
        if self.host.is_none() {
            match key {
                Keycode::UP => self.cursor = self.cursor.saturating_sub(1),
                Keycode::DOWN => self.cursor = (self.cursor + 1).min(self.files.len().saturating_sub(1)),
                Keycode::RETURN => {
                    if let Some(p) = self.files.get(self.cursor) {
                        return open(self.runner, p.clone());
                    }
                }
                Keycode::ESCAPE => return AppAction::Quit,
                _ => {}
            }
            return AppAction::None;
        }
        if key == Keycode::ESCAPE && self.open.take().is_some() {
            return AppAction::None;
        }
        let special = match key {
            Keycode::RETURN => Some((36, 13)),
            Keycode::BACKSPACE => Some((51, 8)),
            Keycode::DELETE => Some((117, 127)),
            Keycode::TAB => Some((48, 9)),
            Keycode::ESCAPE => Some((53, 27)),
            Keycode::LEFT => Some((123, 28)),
            Keycode::RIGHT => Some((124, 29)),
            Keycode::UP => Some((126, 30)),
            Keycode::DOWN => Some((125, 31)),
            _ => None,
        };
        let command = mods.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD | Mod::LGUIMOD | Mod::RGUIMOD);
        if let Some((code, character)) = special {
            self.press(code, character, command);
        } else if command {
            // Typed characters arrive in `text`; only Command shortcuts are taken from keys.
            if let Some(ch) = u8::try_from(key.into_i32()).ok().map(char::from) {
                if let Some(code) = mac_key(ch) {
                    self.press(code, ch as u8, true);
                }
            }
        }
        AppAction::None
    }

    fn text(&mut self, text: &str, _ctx: &Ctx) -> AppAction {
        // A game's text comes from its keys.
        if self.game() {
            return AppAction::None;
        }
        for ch in text.chars() {
            if let Some(code) = mac_key(ch) {
                self.press(code, ch as u8, false);
            }
        }
        AppAction::None
    }

    fn pointer(&mut self, ev: PointerEvent, ctx: &Ctx) -> AppAction {
        if self.host.is_none() {
            if let PointerEvent::Down { y, clicks, .. } = ev {
                let i = (y - grid::BAR_H - 4) / ITEM_H;
                if let Some(p) = usize::try_from(i).ok().and_then(|i| self.files.get(i).cloned()) {
                    self.cursor = i as usize;
                    if clicks >= 2 {
                        return open(self.runner, p);
                    }
                }
            }
            return AppAction::None;
        }
        match ev {
            PointerEvent::Down { x, y, button: 0, .. } => {
                if !self.menu_click(x, y, ctx) {
                    self.held = true;
                    self.tell(format!("d {}", self.spot(x, y)));
                }
            }
            PointerEvent::Up { x, y, button: 0 } if self.held => {
                self.held = false;
                self.tell(format!("u {}", self.spot(x, y)));
            }
            PointerEvent::Move { x, y } | PointerEvent::Drag { x, y, .. } => {
                if self.open.is_some() {
                    self.over = self.menu_rows(ctx).iter().position(|r| r.contains_point((x, y)));
                } else {
                    self.tell(format!("m {}", self.spot(x, y)));
                }
            }
            _ => {}
        }
        AppAction::None
    }

    fn tick(&mut self, ctx: &Ctx) -> bool {
        let mut changed = self.receive();
        if self.game() && !self.hinted && self.host.is_some() && self.frame.is_some() {
            let silent = ctx.sys.volume().is_some_and(|(percent, muted)| percent == 0 || muted);
            (self.hint, self.hinted, changed) = (Some((Instant::now() + HINT, silent)), true, true);
        }
        if self.hint.is_some_and(|(until, _)| Instant::now() >= until) {
            (self.hint, changed) = (None, true);
        }
        changed
    }

    fn installed(&mut self) -> AppAction {
        if self.missing && self.needs.is_file() {
            return open(self.runner, self.wanted.clone());
        }
        AppAction::None
    }

    /// Esc leaves the screens that wait for an answer; a running game gets it, and only holding
    /// it (the shell's way out of any app) leaves.
    fn esc_closes(&self) -> bool {
        self.game() && self.host.is_none()
    }

    fn draws_key_hints(&self) -> bool {
        self.game()
    }

    fn help(&self) -> Vec<(String, String)> {
        if !self.game() {
            return Vec::new();
        }
        let mut keys: Vec<(&str, &str)> = Vec::new();
        if self.runner == Runner::Core {
            keys.extend([("Arrows / WASD", "Move"), ("X / L", "A"), ("Z / K", "B"), ("Enter", "Start"), ("Space", "Select")]);
        }
        keys.push(("Hold Esc", "Quit"));
        keys.into_iter().map(|(k, what)| (k.into(), what.into())).collect()
    }

    fn draw(&mut self, c: &mut Canvas, _assets: &mut AssetStore, ctx: &Ctx) {
        let (fs, tm) = (ctx.fs, ctx.tm);
        let (ink, paper) = (tm.get_color("foreground"), tm.get_color("list_bg"));
        let faint = widgets::secondary_ink(tm);
        let body = Rect::new(0, grid::BAR_H, grid::sw() as u32, (grid::sh() - grid::BAR_H) as u32);
        ui::fill_rect(c, body, tm.get_color("home_bg"));

        if self.missing {
            ui::fill_rect(c, body, paper);
            let (what, package) = self.console.map_or(("LOVE", "love"), |c| (c.name, c.package));
            let lines = if self.can_install {
                vec![format!("This game needs {what} support."), format!("(Debian package: {package})"), "Enter: install   Esc: cancel".into(), "The game then starts.".into()]
            } else {
                vec!["This game runs on Linux only.".into()]
            };
            for (i, line) in lines.iter().enumerate() {
                fs.draw_text(c, 8, grid::BAR_H + 8 + ITEM_H * i as i32, line, ink);
            }
            return;
        }

        if let Some(path) = &self.asking {
            ui::fill_rect(c, body, paper);
            let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let lines = [format!("Run {file}?"), "It is a program: it can read and".into(), "change your files.".into(), "Enter: run   Esc: cancel".into()];
            for (i, line) in lines.iter().enumerate() {
                fs.draw_text(c, 8, grid::BAR_H + 8 + ITEM_H * i as i32, line, ink);
            }
            return;
        }

        if self.host.is_none() {
            ui::fill_rect(c, body, paper);
            let mut y = grid::BAR_H + 4;
            if let Some(e) = &self.error {
                fs.draw_text(c, 8, grid::sh() - ITEM_H - 2, e, ink);
            }
            if self.files.is_empty() && self.runner == Runner::Classic {
                fs.draw_text(c, 8, y, "Put classic Mac applications in ~/Classic", faint);
            }
            for (i, p) in self.files.iter().enumerate() {
                if i == self.cursor {
                    widgets::draw_row_plate(c, tm, Rect::new(0, y, grid::sw() as u32, ITEM_H as u32));
                }
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let color = if i == self.cursor { widgets::selection(tm).fg } else { ink };
                fs.draw_text(c, 8, widgets::text_origin(y, ITEM_H), &name, color);
                y += ITEM_H;
            }
            return;
        }

        if let Some(f) = &self.frame {
            let _ = c.blit(f, None, self.place(), Color::RGB(255, 255, 255));
        } else {
            fs.draw_text(c, 8, grid::BAR_H + self.menu_h() + 4, "Loading...", faint);
        }
        if self.game() {
            if let Some((_, silent)) = self.hint {
                let mut lines = Vec::new();
                if silent {
                    lines.push("Sound is off (volume 0)");
                }
                if self.runner == Runner::Core {
                    lines.push("X: A  Z: B  Enter: start  Space: select");
                }
                lines.push("Hold Esc: quit");
                let h = lines.len() as i32 * ITEM_H + 4;
                let box_at = Rect::new(0, grid::sh() - h, grid::sw() as u32, h as u32);
                ui::fill_rect(c, box_at, paper);
                for (i, line) in lines.iter().enumerate() {
                    fs.draw_text(c, 6, box_at.y() + 2 + ITEM_H * i as i32, line, ink);
                }
            }
            return;
        }

        ui::fill_rect(c, Rect::new(0, grid::BAR_H, grid::sw() as u32, MENU_H as u32), paper);
        ui::fill_rect(c, Rect::new(0, grid::BAR_H + MENU_H - 1, grid::sw() as u32, 1), ink);
        for (i, (left, w)) in self.title_cells(ctx).into_iter().enumerate() {
            let cell = Rect::new(left, grid::BAR_H, w as u32, (MENU_H - 1) as u32);
            if self.open == Some(i) {
                widgets::draw_row_plate(c, tm, cell);
            }
            let color = if self.open == Some(i) { widgets::selection(tm).fg } else { ink };
            fs.draw_text(c, left + 6, widgets::text_origin(grid::BAR_H, MENU_H), &self.menus[i].title, color);
        }

        let rows = self.menu_rows(ctx);
        if let Some(menu) = self.open.and_then(|i| self.menus.get(i)) {
            for (i, (row, item)) in rows.iter().zip(&menu.items).enumerate() {
                ui::fill_rect(c, *row, paper);
                let lit = self.over == Some(i) && item.on && !item.sep;
                if lit {
                    widgets::draw_row_plate(c, tm, *row);
                }
                if item.sep {
                    ui::fill_rect(c, Rect::new(row.x() + 4, row.y() + ITEM_H / 2, row.width() - 8, 1), faint);
                } else {
                    let color = if lit { widgets::selection(tm).fg } else if item.on { ink } else { faint };
                    if item.check {
                        ui::fill_rect(c, Rect::new(row.x() + 5, row.y() + 5, 4, 4), color);
                    }
                    fs.draw_text(c, row.x() + 14, widgets::text_origin(row.y(), ITEM_H), &item.text, color);
                }
                ui::draw_rect(c, Rect::new(row.x(), row.y(), 1, row.height()), ink);
                ui::draw_rect(c, Rect::new(row.right() - 1, row.y(), 1, row.height()), ink);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hosts_messages_are_read_and_a_huge_picture_is_refused() {
        let mut said = Vec::new();
        said.extend_from_slice(b"H\nF 2 1\n");
        said.extend_from_slice(&[1, 2, 3, 255, 4, 5, 6, 255]);
        said.extend_from_slice(b"M [{\"id\":2,\"title\":\"File\",\"items\":[{\"n\":1,\"t\":\"New\",\"on\":true}]}]\nF 99999 99999\n");
        let mut out = BufReader::new(&said[..]);
        assert!(matches!(read_message(&mut out), Some(Said::Alive)));
        assert!(matches!(read_message(&mut out), Some(Said::Frame(2, 1, p)) if p.len() == 8));
        let Some(Said::Menus(m)) = read_message(&mut out) else { panic!("menus") };
        assert_eq!((m[0].id, m[0].title.as_str(), m[0].items[0].text.as_str(), m[0].items[0].on), (2, "File", "New", true));
        assert!(read_message(&mut out).is_none());
    }

    #[test]
    fn a_game_runs_only_after_the_user_says_so() {
        let dir = std::env::temp_dir().join(format!("harbour_love_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let game = dir.join("g.love");
        std::fs::write(&game, b"PK").unwrap();
        let mut a = Classic::new();
        (a.runner, a.files) = (Runner::Love, Vec::new());
        let fs = crate::font::FontSystem::new();
        let tm = crate::theme::ThemeManager::new(crate::theme::Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = crate::system::mock::MockBackend::new();
        let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
        // Without LÖVE the game offers to install it and does not run.
        (a.needs, a.can_install) = (dir.join("no-love"), true);
        assert_eq!(a.open_path(&game), Ok(()));
        assert!(a.missing && a.asking.is_none() && a.host.is_none());
        let AppAction::Install(req) = a.key(Keycode::RETURN, Mod::empty(), false, &ctx) else { panic!("no install card") };
        assert_eq!(req.command_line().as_deref(), Some("sudo apt install love"));
        // Esc leaves this screen, and once LOVE is there the same game comes up by itself.
        assert!(a.esc_closes());
        assert_eq!(a.installed(), AppAction::None, "nothing was installed");
        a.needs = game.clone();
        assert_eq!(a.installed(), open(Runner::Love, game.clone()));
        // With it, the game asks before it runs.
        assert_eq!(a.open_path(&game), Ok(()));
        assert!(!a.missing && a.asking.is_some() && a.host.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_console_game_offers_its_core() {
        let dir = std::env::temp_dir().join(format!("harbour_core_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let game = dir.join("G.NES");
        std::fs::write(&game, b"NES").unwrap();
        assert_eq!(console_for(&game).map(|c| c.name), Some("NES"));
        let mut a = Classic::new();
        (a.runner, a.files, a.can_install) = (Runner::Core, Vec::new(), true);
        let fs = crate::font::FontSystem::new();
        let tm = crate::theme::ThemeManager::new(crate::theme::Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = crate::system::mock::MockBackend::new();
        let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
        assert_eq!(a.open_path(&game), Ok(()));
        // Unless this machine already has the core, opening offers to fetch it, without a password.
        if a.missing {
            let AppAction::Install(req) = a.key(Keycode::RETURN, Mod::empty(), false, &ctx) else { panic!("no card") };
            assert_eq!(req, InstallReq::core("libretro-nestopia", "It plays NES games."));
        }
        assert!(a.open_path(&dir.join("x.zip")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keys_have_sdl_scancodes() {
        let code = |k: Keycode| scancode(k.into_i32());
        assert_eq!((code(Keycode::A), code(Keycode::NUM_0), code(Keycode::RETURN), code(Keycode::SPACE), code(Keycode::UP)), (4, 39, 40, 44, 82));
    }

    #[test]
    fn characters_have_their_us_keys() {
        assert_eq!((mac_key('a'), mac_key('A'), mac_key('1'), mac_key('!'), mac_key('あ')), (Some(0), Some(0), Some(18), Some(18), None));
    }

    /// End to end, with a real host and application:
    /// `HARBOUR_CLASSIC_HOST=... HARBOUR_CLASSIC_APP=... cargo test --lib classic -- --ignored --nocapture`
    #[test]
    #[ignore = "needs LÖVE, the shim and HARBOUR_LOVE_GAME (tools/sdl_guest/testgame as a .love)"]
    fn a_real_game_shows_and_takes_keys_and_clicks() {
        let game = std::env::var_os("HARBOUR_LOVE_GAME").expect("HARBOUR_LOVE_GAME");
        let mut a = Classic::new();
        (a.runner, a.files) = (Runner::Love, Vec::new());
        a.run(Path::new(&game)).unwrap();
        let settle = |a: &mut Classic, ms: u64| {
            let until = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < until {
                a.receive();
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        settle(&mut a, 2000);
        let first = a.frame.clone().expect("a picture");
        println!("picture {}x{}, desk size {:?}", first.width(), first.height(), a.desk_size());
        a.game_key(Keycode::RIGHT, Mod::empty(), true);
        settle(&mut a, 700);
        a.game_key(Keycode::RIGHT, Mod::empty(), false);
        settle(&mut a, 500);
        let moved = a.frame.clone().unwrap();
        assert!(moved != first, "a held key moves the square");
        settle(&mut a, 500);
        assert!(a.frame.as_ref() == Some(&moved), "and it stops when the key is let go");
        a.game_key(Keycode::A, Mod::empty(), true);
        a.game_key(Keycode::A, Mod::empty(), false);
        settle(&mut a, 500);
        let typed = a.frame.clone().unwrap();
        assert!(typed != moved, "typed text arrives");
        let fs = crate::font::FontSystem::new();
        let tm = crate::theme::ThemeManager::new(crate::theme::Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = crate::system::mock::MockBackend::new();
        let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
        let at = a.place();
        a.pointer(PointerEvent::Down { x: at.x() + 100, y: at.y() + 90, button: 0, clicks: 1 }, &ctx);
        a.pointer(PointerEvent::Up { x: at.x() + 100, y: at.y() + 90, button: 0 }, &ctx);
        settle(&mut a, 500);
        assert!(a.frame.as_ref() != Some(&typed), "a click arrives");
        assert!(a.host.is_some() && a.error.is_none());
    }

    #[test]
    #[ignore]
    fn a_real_application_shows_takes_typing_and_lists_its_menus() {
        let app = std::env::var_os("HARBOUR_CLASSIC_APP").expect("HARBOUR_CLASSIC_APP");
        let mut a = Classic::new();
        a.run(Path::new(&app)).unwrap();
        let settle = |a: &mut Classic, secs: u64| {
            let until = Instant::now() + Duration::from_secs(secs);
            while Instant::now() < until {
                a.receive();
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        settle(&mut a, 4);
        let before = a.frame.clone().expect("a picture");
        println!("window {}x{}, desk size {:?}", before.width(), before.height(), a.desk_size());
        for m in &a.menus {
            println!("menu {} ({} items)", m.title, m.items.len());
        }
        for ch in "hello harbour".chars() {
            a.press(mac_key(ch).unwrap(), ch as u8, false);
        }
        settle(&mut a, 4);
        let after = a.frame.clone().expect("a picture");
        println!("changed by typing: {}, error: {:?}, host alive: {}", before != after, a.error, a.host.is_some());
        assert!(a.host.is_some() && before != after && !a.menus.is_empty());

        // Pull a menu down with the pointer and choose from it, as a user would.
        let fs = crate::font::FontSystem::new();
        let tm = crate::theme::ThemeManager::new(crate::theme::Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = crate::system::mock::MockBackend::new();
        let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
        for m in &a.menus {
            println!("{}: {:?}", m.title, m.items.iter().filter(|i| i.on && !i.sep).map(|i| &i.text).collect::<Vec<_>>());
        }
        let Some(edit) = a.menus.iter().position(|m| m.title == "Edit") else { return };
        let Some(row) = a.menus[edit].items.iter().position(|i| i.text == "Select All" && i.on) else { return };
        let click = |a: &mut Classic, x: i32, y: i32| {
            a.pointer(PointerEvent::Down { x, y, button: 0, clicks: 1 }, &ctx);
            a.pointer(PointerEvent::Up { x, y, button: 0 }, &ctx);
        };
        let (left, _) = a.title_cells(&ctx)[edit];
        click(&mut a, left + 4, grid::BAR_H + 4);
        assert_eq!(a.open, Some(edit), "the menu is down");
        let at = a.menu_rows(&ctx)[row];
        click(&mut a, at.x() + 8, at.y() + 4);
        assert_eq!(a.open, None, "and closed after the choice");
        a.press(mac_key('z').unwrap(), b'z', false);
        settle(&mut a, 3);
        let replaced = a.frame.clone().expect("a picture");
        println!("Select All from the menu, then z: picture changed {}", replaced != after);
        assert!(a.host.is_some() && replaced != after);
    }
}
