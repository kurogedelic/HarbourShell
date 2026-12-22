//! Files: a browser of the real filesystem, starting at `$HOME`, with the usual file operations.
//!
//! A folder shows as icons (the desk's own, arrows move in all four directions) or as a list with
//! dates and sizes; the View menu or Ctrl+1 / Ctrl+2 switches, and the choice is kept. The window's
//! title is the folder; the row along the bottom has a button for the folder above, the path and the count.
//! What changes in the folder shows by itself within a second or so.
//!
//! Enter (in the list also Right) opens a folder, or a file in the app for its type (txt/md/log -> Text Editor,
//! png/jpg/bmp/gif -> Images, csv -> Sheet, wav/mp3/ogg... -> Music; anything else says why not).
//! Backspace (in the list also Left) goes up, Esc closes a dialog. The menu (Alt, or right click) has Open With,
//! New Folder, Rename, Copy, Cut, Paste, Delete, Info and Go to Trash; shortcuts: Ctrl+C / X / V copy, cut,
//! paste, Ctrl+N new folder, Ctrl+I info, F2 rename, Delete key delete. Delete moves to the Trash
//! (`~/.local/share/Trash`) after a confirmation whose default is Cancel; only things already in the
//! Trash are deleted for good (with their `.trashinfo`). In the Trash the menu adds Restore (back to
//! where it came from, under a free name on a clash) and Empty Trash. Info shows name, kind, size,
//! modified date, permissions and location on a card; any key or click closes it. Nothing ever overwrites: a clash gets a free name (`a copy.txt`).
//! Hidden files are off by default (menu). Mouse: click selects, double click opens, wheel
//! scrolls, the scroll bar works.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::keys::{Keycode, Mod};
use crate::gfx::Rect;
use crate::gfx::Canvas;

use crate::assets::AssetStore;
use crate::chrome;
use crate::grid;
use crate::launcher::app::{AppAction, Ctx, LauncherApp};
use crate::launcher::dialogs::{Dialog, DialogKind, DialogOut, ListPicker};
use crate::launcher::fileops;
use crate::launcher::home;
use crate::launcher::widgets;
use crate::launcher::widgets::{contains, MenuItem, PointerEvent, SbPart, ScrollBar};
use crate::platform::keys::arrow_alias;
use crate::ui;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// The synthetic ".." row (list view only).
    pub parent: bool,
    pub modified: Option<SystemTime>,
    /// A folder's icon.
    pub icon: &'static str,
}

impl Entry {
    fn up() -> Entry {
        Entry { name: "..".into(), is_dir: true, size: 0, parent: true, modified: None, icon: "icons/Folder" }
    }
}

/// How a folder is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Icons,
    List,
}

/// The view last chosen, kept in one small file for every window and the next start.
fn view_file() -> PathBuf {
    std::env::var_os("HARBOUR_DATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/harbour")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("files-view")
}

fn load_view(p: &Path) -> View {
    match std::fs::read_to_string(p) {
        Ok(t) if t.trim() == "list" => View::List,
        _ => View::Icons,
    }
}

/// Icon view: the widest cell (the desk's), and the narrowest (four in a row on the Cardputer Zero).
const CELL_W: i32 = 76;
const CELL_MIN: i32 = 72;

/// What a dialog is about.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ask {
    NewFolder,
    Rename(PathBuf),
    /// Move to the Trash (`false`) or delete for good (`true`, for things already in the Trash).
    Delete(Vec<PathBuf>, bool),
    OpenWith(PathBuf),
    EmptyTrash,
}

/// The Info card: a title (the item's name) and label / value rows.
#[derive(Clone, Debug, PartialEq, Eq)]
struct InfoCard {
    title: String,
    rows: Vec<(&'static str, String)>,
}

/// Info card rows for `info` (labels in English, values ready to show).
fn info_rows(info: &fileops::ItemInfo) -> Vec<(&'static str, String)> {
    use crate::launcher::i18n::{tr, tr_s};
    let size = if info.size_capped { tr_s(&format!("at least {}", format_size(info.size))) } else { format_size(info.size) };
    let size = if info.size >= 1024 { format!("{size} ({} B)", info.size) } else { size };
    let modified = info
        .modified
        .map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "-".into());
    vec![
        ("Kind", tr(info.kind).to_string()),
        ("Size", size),
        ("Modified", modified),
        ("Permissions", format!("{} ({:o})", fileops::mode_string(info.mode), info.mode)),
        ("Location", info.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into())),
    ]
}

/// Items held with the mouse.
#[derive(Clone, Copy, Debug)]
struct Held {
    idx: usize,
    start: (i32, i32),
    pos: (i32, i32),
    /// Moved far enough to be a drag.
    active: bool,
    /// The pointer is outside the window.
    outside: bool,
}

/// A rectangle being pulled over the files. y is counted from the top of the whole list, so it
/// stays put when the list scrolls.
#[derive(Clone, Debug)]
struct Band {
    start: (i32, i32),
    pos: (i32, i32),
    /// What was selected before, kept when Ctrl or Shift was held.
    base: BTreeSet<String>,
    moved: bool,
}

pub struct Files {
    /// The names selected. None: just the cursor's row.
    marked: Option<BTreeSet<String>>,
    /// Where a Shift selection started.
    anchor: usize,
    held: Option<Held>,
    band: Option<Band>,
    /// Files from another window are over this point.
    over: Option<(i32, i32)>,
    mods: (bool, bool),
    modal: Option<Dialog<Ask>>,
    /// Copy (`false`) or cut (`true`) of these paths, waiting for Paste.
    clip: Option<(Vec<PathBuf>, bool)>,
    trash: Option<PathBuf>,
    dir: PathBuf,
    entries: Vec<Entry>,
    cursor: usize,
    scroll: usize,
    hidden: bool,
    error: Option<String>,
    hover: Option<usize>,
    sb_drag: bool,
    info: Option<InfoCard>,
    view: View,
    /// Where the view is remembered (None: it is not).
    view_file: Option<PathBuf>,
    /// The folder's modification time when it was read, and when that was last looked at.
    stamp: Option<SystemTime>,
    looked: Instant,
}

pub fn make() -> Box<dyn LauncherApp> {
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| PathBuf::from("/"));
    Box::new(Files::at(home))
}

/// 1234 -> "1.2 KB". Whole bytes below 1 KB, one decimal below 10, then none.
pub fn format_size(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if v < 10.0 {
        format!("{v:.1} {}", UNITS[u])
    } else {
        format!("{:.0} {}", v, UNITS[u])
    }
}

/// Folders first, then names, case-insensitively.
pub fn sort_entries(v: &mut [Entry]) {
    v.sort_by(|a, b| {
        b.parent
            .cmp(&a.parent)
            .then(b.is_dir.cmp(&a.is_dir))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

fn read_dir(dir: &Path, hidden: bool, up: bool) -> Result<Vec<Entry>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| e.kind().to_string())?;
    let own = home::user_folders();
    let mut v: Vec<Entry> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !hidden && name.starts_with('.') {
                return None;
            }
            let md = std::fs::metadata(e.path()).or_else(|_| e.metadata()).ok()?;
            let icon = if md.is_dir() { home::dir_icon(&e.path(), &own) } else { "icons/File" };
            Some(Entry { name, is_dir: md.is_dir(), size: md.len(), parent: false, modified: md.modified().ok(), icon })
        })
        .collect();
    if up && dir.parent().is_some() {
        v.push(Entry::up());
    }
    sort_entries(&mut v);
    Ok(v)
}

/// A window on a bigger screen has its own frame line, so the list sits flush with it (no margin)
/// and the scroll bar is flush with the list (one line between them); the Cardputer Zero's screen keeps its margins.
fn roomy() -> bool {
    grid::sw() > grid::SCREEN_W || grid::sh() > grid::SCREEN_H
}
fn pad() -> i32 {
    if roomy() { 0 } else { grid::MARGIN }
}
fn gap() -> i32 {
    if roomy() { 0 } else { grid::GUTTER }
}
fn list_x() -> i32 {
    pad()
}
fn list_y() -> i32 {
    grid::BAR_H + pad()
}
/// The path row, along the bottom; the list and its scroll bar end where it starts.
fn path_y() -> i32 {
    list_bottom() - grid::ROW_H
}
fn path_w() -> i32 {
    // In a window the corner cell beside it is the resize mark's.
    if roomy() { list_w() } else { bar_x() + grid::scroll_w() - list_x() }
}
fn bar_x() -> i32 {
    if roomy() { grid::sw() - pad() - grid::scroll_w() } else { grid::scroll_x() }
}
fn list_w() -> i32 {
    bar_x() - gap() - pad()
}
fn visible() -> usize {
    ((path_y() - list_y()) / grid::ROW_H).max(1) as usize
}
/// The list's box and the scroll bar run down to y 168 (1 px above the screen's last row); the
/// 5 px under the last whole row are the box's paper, not an empty band.
fn list_bottom() -> i32 {
    // In a window the list runs to the window's own frame line, with no gap under it.
    if roomy() { grid::sh() } else { grid::frame_bottom() + 1 }
}
impl Files {
    pub fn new(dir: PathBuf) -> Self {
        let mut f = Files { marked: None, anchor: 0, held: None, band: None, over: None, mods: (false, false), view: View::List, view_file: None, stamp: None, looked: Instant::now(), modal: None, clip: None, trash: fileops::trash_dir(), dir, entries: vec![], cursor: 0, scroll: 0, hidden: false, error: None, hover: None, sb_drag: false, info: None };
        f.reload(None);
        f
    }

    /// The folder in the view the user last chose.
    pub fn at(dir: PathBuf) -> Self {
        let file = view_file();
        let mut f = Self::new(dir);
        f.view = load_view(&file);
        f.view_file = Some(file);
        f.reload(None);
        f
    }

    fn set_view(&mut self, v: View) {
        if v == self.view {
            return;
        }
        let name = self.selected().map(|(e, _)| e.name);
        self.view = v;
        self.hover = None;
        self.reload(name.as_deref());
        if let Some(p) = &self.view_file {
            let _ = p.parent().map(std::fs::create_dir_all);
            if let Err(e) = std::fs::write(p, if v == View::List { "list\n" } else { "icons\n" }) {
                eprintln!("[files] {}: {e}", p.display());
            }
        }
    }

    fn folder_time(&self) -> Option<SystemTime> {
        std::fs::metadata(&self.dir).and_then(|m| m.modified()).ok()
    }

    /// Entries in a row: one in the list, as many cells as fit as icons.
    fn per_row(&self) -> usize {
        if self.view == View::List { 1 } else { (list_w() / CELL_MIN).max(1) as usize }
    }
    fn row_h(&self) -> i32 {
        match self.view {
            View::List => grid::ROW_H,
            // Three rows on the Cardputer Zero's screen, the desk's own spacing in a window.
            View::Icons => if roomy() { 52 } else { 45 },
        }
    }
    fn rows(&self) -> usize {
        self.entries.len().div_ceil(self.per_row())
    }
    /// Whole rows in view.
    fn shown_rows(&self) -> usize {
        if self.view == View::List { visible() } else { ((path_y() - list_y()) / self.row_h()).max(1) as usize }
    }
    /// The cell of entry `i` (which may lie outside the view).
    fn cell(&self, i: usize) -> Rect {
        let per = self.per_row();
        let y = list_y() + ((i / per) as i32 - self.scroll as i32) * self.row_h();
        if self.view == View::List {
            return Rect::new(list_x(), y, list_w() as u32, grid::ROW_H as u32);
        }
        let step = list_w() / per as i32;
        let w = step.min(CELL_W);
        Rect::new(list_x() + (i % per) as i32 * step + (step - w) / 2, y, w as u32, self.row_h() as u32)
    }

    /// The button for the folder above, at the left of the path row.
    fn up_button(&self) -> Option<Rect> {
        self.dir.parent().map(|_| Rect::new(list_x(), path_y(), 20, grid::ROW_H as u32))
    }

    fn reload(&mut self, select: Option<&str>) {
        self.stamp = self.folder_time();
        match read_dir(&self.dir, self.hidden, self.view == View::List) {
            Ok(v) => {
                self.entries = v;
                self.error = None;
            }
            Err(e) => {
                self.entries.clear();
                self.error = Some(e);
                if self.view == View::List && self.dir.parent().is_some() {
                    self.entries.push(Entry::up());
                }
            }
        }
        self.cursor = select.and_then(|n| self.entries.iter().position(|e| e.name == n)).unwrap_or(0);
        self.marked = None;
        self.held = None;
        self.band = None;
        self.anchor = self.cursor;
        self.scroll = 0;
        self.follow();
    }

    fn follow(&mut self) {
        self.scroll = widgets::follow_scroll(self.cursor / self.per_row(), self.scroll, self.shown_rows(), self.rows());
    }

    fn up(&mut self) {
        if let Some(p) = self.dir.parent().map(Path::to_path_buf) {
            let from = self.dir.file_name().map(|n| n.to_string_lossy().into_owned());
            self.dir = p;
            self.reload(from.as_deref());
        }
    }

    fn open(&mut self) -> AppAction {
        let Some(e) = self.entries.get(self.cursor).cloned() else { return AppAction::None };
        if e.parent {
            self.up();
        } else if e.is_dir {
            self.dir.push(&e.name);
            self.reload(None);
        } else {
            let path = self.dir.join(&e.name);
            return match fileops::open_kind(&path) {
                Some(_) => AppAction::Open { app: None, path },
                None => Self::say(format!("{}. {}", crate::launcher::i18n::tr_s(&fileops::cannot_open_reason(&path)), crate::launcher::i18n::tr("Try Open With in the menu"))),
            };
        }
        AppAction::None
    }

    fn is_selected(&self, i: usize) -> bool {
        match &self.marked {
            None => i == self.cursor,
            Some(m) => self.entries.get(i).is_some_and(|e| !e.parent && m.contains(&e.name)),
        }
    }

    /// The selected entries and their paths, in the order shown (never the ".." row).
    fn selection(&self) -> Vec<(Entry, PathBuf)> {
        self.entries.iter().enumerate().filter(|(i, e)| !e.parent && self.is_selected(*i)).map(|(_, e)| (e.clone(), self.dir.join(&e.name))).collect()
    }

    /// The selection when it is exactly one item.
    fn selected(&self) -> Option<(Entry, PathBuf)> {
        let mut v = self.selection();
        if v.len() == 1 { v.pop() } else { None }
    }

    /// What is selected, as names to change one by one.
    fn names(&self) -> BTreeSet<String> {
        self.selection().into_iter().map(|(e, _)| e.name).collect()
    }

    /// "x", or "3 items".
    fn called(items: &[(Entry, PathBuf)]) -> String {
        match items {
            [(e, _)] => e.name.clone(),
            _ => crate::launcher::i18n::tr_s(&format!("{} items", items.len())),
        }
    }

    /// Select everything from the anchor to the cursor.
    fn select_range(&mut self) {
        let (a, b) = (self.anchor.min(self.cursor), self.anchor.max(self.cursor));
        self.marked = Some(self.entries.iter().skip(a).take(b - a + 1).filter(|e| !e.parent).map(|e| e.name.clone()).collect());
    }

    fn select_all(&mut self) {
        self.marked = Some(self.entries.iter().filter(|e| !e.parent).map(|e| e.name.clone()).collect());
    }

    /// The area the files are listed in.
    fn area(&self) -> Rect {
        Rect::new(list_x(), list_y(), list_w() as u32, (path_y() - list_y()) as u32)
    }

    /// The folder a drop at (x, y) goes into: the folder or ".." under the pointer, the button for
    /// the folder above, else the folder shown.
    fn folder_at(&self, x: i32, y: i32) -> Option<PathBuf> {
        let above = || self.dir.parent().map(Path::to_path_buf);
        if self.up_button().is_some_and(|b| contains(b, x, y)) {
            return above();
        }
        if !contains(self.area(), x, y) {
            return None;
        }
        match self.row_at(x, y).map(|i| (i, &self.entries[i])) {
            Some((_, e)) if e.parent => above(),
            // Not into one of the items being dragged.
            Some((i, e)) if e.is_dir && !(self.held.is_some() && self.is_selected(i)) => Some(self.dir.join(&e.name)),
            _ => Some(self.dir.clone()),
        }
    }

    /// Pull the band to (x, y) and select what it touches.
    fn pull_band(&mut self, x: i32, y: i32) {
        let dy = self.scroll as i32 * self.row_h();
        let Some(b) = &mut self.band else { return };
        b.pos = (x, y + dy);
        b.moved |= (b.pos.0 - b.start.0).abs() > home::DRAG_SLOP || (b.pos.1 - b.start.1).abs() > home::DRAG_SLOP;
        if !b.moved {
            return;
        }
        let (x0, x1, y0, y1) = (b.start.0.min(b.pos.0), b.start.0.max(b.pos.0), b.start.1.min(b.pos.1), b.start.1.max(b.pos.1));
        let mut m = b.base.clone();
        for (i, e) in self.entries.iter().enumerate() {
            let r = self.cell(i);
            // Icons are smaller than their cells: the band has to reach the middle part.
            let inset = if self.view == View::Icons { 12 } else { 0 };
            if !e.parent && r.x() + inset <= x1 && r.right() - inset > x0 && r.y() + dy <= y1 && r.bottom() + dy > y0 {
                m.insert(e.name.clone());
                self.cursor = i;
            }
        }
        self.marked = Some(m);
    }

    fn say(msg: impl Into<String>) -> AppAction {
        AppAction::Toast(crate::launcher::i18n::tr_s(&msg.into()))
    }

    /// "Pasted x" in English, "x: (verb)" in Japanese: a past-tense verb and a file name.
    fn note(verb: &'static str, name: &str) -> String {
        if crate::launcher::i18n::get() == crate::launcher::i18n::Lang::Ja {
            format!("{name}: {}", crate::launcher::i18n::tr(verb))
        } else {
            format!("{verb} {name}")
        }
    }

    /// Reload and put the cursor on `name`, else near where it was.
    fn refresh(&mut self, name: Option<&str>) {
        let old = self.cursor;
        self.reload(name);
        self.over = None;
        if name.is_none() || !self.entries.get(self.cursor).map_or(false, |e| Some(e.name.as_str()) == name) {
            self.cursor = old.min(self.entries.len().saturating_sub(1));
            self.follow();
        }
    }

    fn in_trash(&self, p: &Path) -> bool {
        self.trash.as_deref().map_or(false, |t| fileops::in_trash(p, t))
    }

    /// `trash/files`, where trashed items sit (and can be restored from).
    fn trash_files(&self) -> Option<PathBuf> {
        self.trash.as_ref().map(|t| t.join("files"))
    }

    /// The selection, when it sits directly in the Trash and so can be put back.
    fn restorable(&self) -> Vec<PathBuf> {
        let files = self.trash_files();
        self.selection().into_iter().map(|(_, p)| p).filter(|p| p.parent().map(Path::to_path_buf) == files).collect()
    }

    /// Drop these from what waits for Paste (they are gone, or somewhere else now).
    fn forget(&mut self, gone: &dyn Fn(&Path) -> bool) {
        if let Some((c, _)) = &mut self.clip {
            c.retain(|p| !gone(p));
            if c.is_empty() {
                self.clip = None;
            }
        }
    }

    fn restore(&mut self) -> AppAction {
        let (items, Some(t)) = (self.restorable(), self.trash.clone()) else { return AppAction::None };
        let (mut done, mut failed) = (Vec::new(), None);
        for p in &items {
            match fileops::restore(p, &t) {
                Ok(to) => done.push(to),
                Err(e) => failed = Some(e),
            }
        }
        self.forget(&|c| items.iter().any(|p| p == c));
        self.refresh(None);
        match (failed, done.as_slice()) {
            (Some(e), _) => Self::say(e),
            (None, [one]) => Self::say(Self::note("Restored", &file_name(one))),
            (None, []) => AppAction::None,
            (None, _) => Self::say(Self::note("Restored", &crate::launcher::i18n::tr_s(&format!("{} items", done.len())))),
        }
    }

    fn ask_empty_trash(&mut self) -> AppAction {
        let Some(files) = self.trash_files() else { return Self::say("No Trash folder (HOME is not set)") };
        let empty = std::fs::read_dir(&files).map_or(true, |mut rd| rd.next().is_none());
        if empty {
            return Self::say("The Trash is empty");
        }
        self.modal = Some(Dialog::confirm(vec!["Empty the Trash?".into(), "Everything in it is removed for good.".into()], "Delete", Ask::EmptyTrash));
        AppAction::None
    }

    fn show_info(&mut self) -> AppAction {
        let Some((_, p)) = self.selected() else { return AppAction::None };
        match fileops::item_info(&p) {
            Ok(i) => {
                self.info = Some(InfoCard { title: i.name.clone(), rows: info_rows(&i) });
                AppAction::None
            }
            Err(e) => Self::say(e),
        }
    }

    fn ask_new_folder(&mut self) {
        self.modal = Some(Dialog::name("New folder name:", "untitled folder", Ask::NewFolder));
    }

    fn ask_rename(&mut self) {
        if let Some((e, p)) = self.selected() {
            self.modal = Some(Dialog::name("Rename to:", &e.name, Ask::Rename(p)));
        }
    }

    fn ask_delete(&mut self) {
        let items = self.selection();
        let Some((_, first)) = items.first() else { return };
        let what = match items.as_slice() {
            [(e, _)] => format!("\"{}\"", e.name),
            _ => format!("{} items", items.len()),
        };
        let (lines, label, forever) = if self.in_trash(first) {
            (vec![format!("Delete {what}?"), "It is removed for good.".to_string()], "Delete", true)
        } else {
            (vec![format!("Move {what} to the Trash?"), "Get it back from Go to Trash.".to_string()], "Trash", false)
        };
        self.modal = Some(Dialog::confirm(lines, label, Ask::Delete(items.into_iter().map(|i| i.1).collect(), forever)));
    }

    fn ask_open_with(&mut self) {
        let Some((e, p)) = self.selected() else { return };
        if e.is_dir {
            return;
        }
        let rows: Vec<String> = open_with_apps().iter().map(|s| s.to_string()).collect();
        let title = format!("Open \"{}\" with:", e.name);
        self.modal = Some(Dialog::new(DialogKind::Pick(ListPicker::new(&title, rows).with_button("Open")), Ask::OpenWith(p)));
    }

    fn copy_or_cut(&mut self, cut: bool) -> AppAction {
        let items = self.selection();
        if items.is_empty() {
            return AppAction::None;
        }
        let what = Self::called(&items);
        self.clip = Some((items.into_iter().map(|i| i.1).collect(), cut));
        Self::say(Self::note(if cut { "Cut" } else { "Copied" }, &what))
    }

    fn paste(&mut self) -> AppAction {
        let Some((srcs, cut)) = self.clip.clone() else { return Self::say("Nothing to paste") };
        let there: Vec<&PathBuf> = srcs.iter().filter(|p| std::fs::symlink_metadata(p).is_ok()).collect();
        if there.is_empty() {
            self.clip = None;
            return Self::say("The copied item is gone");
        }
        if cut && there.iter().all(|p| p.parent() == Some(self.dir.as_path())) {
            return Self::say("It is already here");
        }
        let (mut done, mut failed) = (Vec::new(), None);
        for src in there {
            match if cut { fileops::move_to(src, &self.dir) } else { fileops::copy_to(src, &self.dir) } {
                Ok(p) => done.push(file_name(&p)),
                Err(e) => failed = Some(e),
            }
        }
        if cut && failed.is_none() {
            self.clip = None;
        }
        self.refresh(done.first().map(String::as_str));
        if done.len() > 1 {
            self.marked = Some(done.iter().cloned().collect());
        }
        let verb = if cut { "Moved" } else { "Pasted" };
        match (failed, done.as_slice()) {
            (Some(e), _) => Self::say(e),
            (None, [one]) => Self::say(Self::note(verb, one)),
            (None, _) => Self::say(Self::note(verb, &crate::launcher::i18n::tr_s(&format!("{} items", done.len())))),
        }
    }

    /// The answer of the open dialog.
    fn finish(&mut self, out: DialogOut) -> AppAction {
        let Some(d) = self.modal.take() else { return AppAction::None };
        match (d.tag, out) {
            (_, DialogOut::Cancel) => {}
            (Ask::NewFolder, DialogOut::Name(n)) => match fileops::new_folder(&self.dir, &n) {
                Ok(p) => {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.refresh(Some(&name));
                    return Self::say(self.hidden_note("Created", &name));
                }
                Err(e) => {
                    self.modal = Some(Dialog::name("New folder name:", &n, Ask::NewFolder));
                    return Self::say(e);
                }
            },
            (Ask::Rename(path), DialogOut::Name(n)) => match fileops::rename(&path, &n) {
                Ok(p) => {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if let Some((c, _)) = &mut self.clip {
                        c.iter_mut().filter(|c| **c == path).for_each(|c| *c = p.clone());
                    }
                    self.refresh(Some(&name));
                    return Self::say(self.hidden_note("Renamed to", &name));
                }
                Err(e) => {
                    self.modal = Some(Dialog::name("Rename to:", &n, Ask::Rename(path)));
                    return Self::say(e);
                }
            },
            (Ask::Delete(paths, forever), DialogOut::Ok) => {
                let (mut gone, mut failed) = (Vec::new(), None);
                for path in &paths {
                    let r = match (&self.trash, forever) {
                        (Some(t), true) => fileops::delete_from_trash(path, t),
                        (None, true) => fileops::remove_any(path).map_err(|e| e.to_string()),
                        (Some(t), false) => fileops::trash(path, t).map(|_| ()),
                        (None, false) => Err("No Trash folder (HOME is not set)".to_string()),
                    };
                    match r {
                        Ok(()) => gone.push(path),
                        Err(e) => failed = Some(e),
                    }
                }
                self.forget(&|c| gone.iter().any(|p| *p == c));
                self.refresh(None);
                return match failed {
                    Some(e) => Self::say(e),
                    None => Self::say(if forever { "Deleted" } else { "Moved to the Trash" }),
                };
            }
            (Ask::EmptyTrash, DialogOut::Ok) => {
                let Some(t) = self.trash.clone() else { return AppAction::None };
                let r = fileops::empty_trash(&t);
                self.forget(&|c| fileops::in_trash(c, &t));
                // Inside a trashed folder that is now gone: back to the Trash itself.
                if self.in_trash(&self.dir) && !self.dir.is_dir() {
                    self.dir = t.join("files");
                }
                let _ = std::fs::create_dir_all(t.join("files"));
                self.refresh(None);
                return match r {
                    Ok(_) => Self::say("Emptied the Trash"),
                    Err(e) => Self::say(e),
                };
            }
            (Ask::OpenWith(path), DialogOut::Pick(i)) => {
                if let Some(n) = open_with_apps().get(i) {
                    return AppAction::Open { app: Some((*n).to_string()), path };
                }
            }
            _ => {}
        }
        AppAction::None
    }

    /// "Created x", plus a hint when the new name is hidden by the current setting.
    fn hidden_note(&self, verb: &'static str, name: &str) -> String {
        let hidden = name.starts_with('.') && !self.hidden;
        let note = Self::note(verb, name);
        if hidden { format!("{note} ({})", crate::launcher::i18n::tr("hidden")) } else { note }
    }

    fn modal_key(&mut self, key: Keycode) -> AppAction {
        let out = self.modal.as_mut().and_then(|d| d.key(key));
        match out {
            Some(o) => self.finish(o),
            None => AppAction::None,
        }
    }

    fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        let per = self.per_row();
        let first = self.scroll * per;
        (first..self.entries.len().min(first + self.shown_rows() * per)).find(|&i| contains(self.cell(i), x, y))
    }

    fn scrollbar(&self) -> ScrollBar {
        let r = Rect::new(bar_x(), list_y(), grid::scroll_w() as u32, (path_y() - list_y()) as u32);
        ScrollBar::new(r, self.rows(), self.shown_rows(), self.scroll)
    }

    /// Up or down by rows, staying in the column; past the end, the last row.
    fn move_row(&mut self, delta: isize) {
        let per = self.per_row() as isize;
        let (row, col) = (self.cursor as isize / per, self.cursor as isize % per);
        let to = (row + delta).clamp(0, self.rows().saturating_sub(1) as isize);
        self.move_cursor(to * per + col - self.cursor as isize);
    }

    fn move_cursor(&mut self, delta: isize) {
        self.marked = None;
        let max = self.entries.len().saturating_sub(1) as isize;
        self.cursor = (self.cursor as isize + delta).clamp(0, max) as usize;
        self.follow();
    }
}

impl LauncherApp for Files {
    fn sizing(&self) -> crate::launcher::app::Sizing {
        crate::launcher::app::Sizing::Flexible
    }

    fn resize_cell(&self) -> bool {
        true
    }

    fn help(&self) -> Vec<(String, String)> {
        let k = |a: &str, b: &str| (a.to_string(), b.to_string());
        vec![
            k("Up / Down", "Move the selection"),
            k("Return", "Open"),
            k("Shift+Up / Down", "Select more"),
            k("Ctrl+A", "Select All"),
            k("Backspace", "Go up"),
            k("Ctrl+1 / 2", "Icons / list"),
            k("F2", "Rename"),
            k("Ctrl+C / X / V", "Copy / cut / paste"),
            k("Ctrl+N", "New Folder..."),
            k("Ctrl+O", "Open With..."),
            k("Ctrl+I", "Info"),
        ]
    }

    fn title(&self) -> String {
        crate::launcher::i18n::app_name("files")
    }

    fn window_title(&self) -> String {
        if Some(&self.dir) == self.trash_files().as_ref() {
            return crate::launcher::i18n::tr("Trash").to_string();
        }
        self.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into())
    }

    /// Look at the folder now and then: what other apps put there or took away shows by itself.
    fn tick(&mut self, _ctx: &Ctx) -> bool {
        if self.looked.elapsed() < Duration::from_secs(1) || self.modal.is_some() || self.info.is_some() || self.sb_drag {
            return false;
        }
        self.looked = Instant::now();
        if self.folder_time() == self.stamp {
            return false;
        }
        if self.held.is_some() || self.band.is_some() {
            return false;
        }
        let (name, scroll, marked) = (self.entries.get(self.cursor).map(|e| e.name.clone()), self.scroll, self.marked.take());
        self.refresh(name.as_deref());
        self.marked = marked.map(|m| m.into_iter().filter(|n| self.entries.iter().any(|e| e.name == *n)).collect());
        self.scroll = scroll.min(self.rows().saturating_sub(self.shown_rows()));
        true
    }

    fn describe(&self) -> String {
        if let Some(e) = &self.error {
            return format!("Files: {} (cannot read: {e})", self.dir.display());
        }
        let mut out = format!("Files: {}\n", self.dir.display());
        for (i, e) in self.entries.iter().take(30).enumerate() {
            let name = if e.parent { "..".to_string() } else if e.is_dir { format!("{}/", e.name) } else { format!("{} ({} bytes)", e.name, e.size) };
            out.push_str(&format!("{} {}\n", if self.is_selected(i) { ">" } else { " " }, name));
        }
        if self.entries.len() > 30 {
            out.push_str(&format!("[{} more]\n", self.entries.len() - 30));
        }
        out.push_str("(> marks what is selected)");
        if let Some(i) = &self.info {
            out.push_str(&format!("\nInfo card for {}:", i.title));
            for (k, v) in &i.rows {
                out.push_str(&format!("\n  {k}: {v}"));
            }
        }
        if self.modal.is_some() {
            out.push_str("\nA dialog is open (Esc cancels).");
        }
        out
    }

    fn menu(&self) -> Vec<MenuItem> {
        let mut v = Vec::new();
        let many = self.selection().len() > 1;
        if many {
            v.push(MenuItem::new("copy", "Copy"));
            v.push(MenuItem::new("cut", "Cut"));
            v.push(MenuItem::new("delete", "Delete..."));
        }
        if let Some((e, _)) = self.selected() {
            v.push(MenuItem::new("open", if e.is_dir { "Open folder" } else { "Open" }));
            if !e.is_dir {
                v.push(MenuItem::new("with", "Open With..."));
            } else if roomy() {
                v.push(MenuItem::new("newwin", "Open in New Window"));
            }
            v.push(MenuItem::new("rename", "Rename..."));
            v.push(MenuItem::new("copy", "Copy"));
            v.push(MenuItem::new("cut", "Cut"));
        }
        if self.clip.is_some() {
            v.push(MenuItem::new("paste", "Paste"));
        }
        if !self.restorable().is_empty() {
            v.push(MenuItem::new("restore", "Restore"));
        }
        if self.selected().is_some() {
            v.push(MenuItem::new("delete", "Delete..."));
            v.push(MenuItem::new("info", "Info..."));
        }
        if self.in_trash(&self.dir) {
            v.push(MenuItem::new("empty", "Empty Trash..."));
        }
        v.push(MenuItem::new("newdir", "New Folder..."));
        v.push(MenuItem::new("all", "Select All"));
        v.push(MenuItem::new("view", if self.view == View::Icons { "View as List" } else { "View as Icons" }));
        v.push(MenuItem::new("hidden", if self.hidden { "Hide hidden files" } else { "Show hidden files" }));
        v.push(MenuItem::new("home", "Go Home"));
        v.push(MenuItem::new("trash", "Go to Trash"));
        v.push(MenuItem::new("root", "Go to /"));
        v
    }

    fn context_menu(&mut self, x: i32, y: i32, _ctx: &Ctx) -> Option<Vec<MenuItem>> {
        if self.modal.is_some() || self.info.is_some() {
            return Some(Vec::new());
        }
        let at = self.row_at(x, y);
        // On one of the selected items the menu is for all of them.
        if let Some(i) = at.filter(|&i| !self.is_selected(i)) {
            self.cursor = i;
            self.marked = None;
        }
        let mut v = Vec::new();
        if at.is_some() && self.selection().len() > 1 {
            v.extend([MenuItem::new("delete", "Delete..."), MenuItem::new("copy", "Copy"), MenuItem::new("cut", "Cut")]);
        // Between the icons the menu is the folder's own.
        } else if self.selected().is_some() && (at.is_some() || self.view == View::List) {
            v.push(MenuItem::new("open", "Open"));
            if self.selected().is_some_and(|(e, _)| !e.is_dir) {
                v.push(MenuItem::new("with", "Open With..."));
            } else if roomy() {
                v.push(MenuItem::new("newwin", "Open in New Window"));
            }
            v.extend([
                MenuItem::new("rename", "Rename..."),
                MenuItem::new("delete", "Delete..."),
                MenuItem::new("info", "Info..."),
                MenuItem::new("copy", "Copy"),
                MenuItem::new("cut", "Cut"),
            ]);
        } else {
            v.push(MenuItem::new("newdir", "New Folder..."));
            if self.clip.is_some() {
                v.push(MenuItem::new("paste", "Paste"));
            }
        }
        v.push(MenuItem::new("up", "Go up"));
        Some(v)
    }

    fn open_path(&mut self, path: &Path) -> Result<(), String> {
        let dir = if path.is_dir() { path } else { path.parent().ok_or("No folder")? };
        self.dir = dir.to_path_buf();
        self.modal = None;
        self.info = None;
        let name = if path.is_dir() { None } else { path.file_name().map(|n| n.to_string_lossy().into_owned()) };
        self.reload(name.as_deref());
        Ok(())
    }

    fn menu_action(&mut self, id: &str, _ctx: &Ctx) -> AppAction {
        match id {
            "open" => return self.open(),
            "all" => self.select_all(),
            "with" => self.ask_open_with(),
            "newwin" => {
                if let Some((_, path)) = self.selected().filter(|(e, _)| e.is_dir) {
                    return AppAction::Open { app: None, path };
                }
            }
            "view" => self.set_view(if self.view == View::Icons { View::List } else { View::Icons }),
            "rename" => self.ask_rename(),
            "delete" => self.ask_delete(),
            "restore" => return self.restore(),
            "empty" => return self.ask_empty_trash(),
            "info" => return self.show_info(),
            "copy" => return self.copy_or_cut(false),
            "cut" => return self.copy_or_cut(true),
            "paste" => return self.paste(),
            "newdir" => self.ask_new_folder(),
            "trash" => match &self.trash {
                Some(t) => {
                    let t = t.join("files");
                    match std::fs::create_dir_all(&t) {
                        Ok(()) => {
                            self.dir = t;
                            self.reload(None);
                        }
                        Err(e) => return Self::say(format!("Trash: {e}")),
                    }
                }
                None => return Self::say("No Trash folder (HOME is not set)"),
            },
            "up" => self.up(),
            "hidden" => {
                self.hidden = !self.hidden;
                self.reload(None);
            }
            "home" => {
                if let Some(h) = std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_dir()) {
                    self.dir = h;
                    self.reload(None);
                }
            }
            "root" => {
                self.dir = PathBuf::from("/");
                self.reload(None);
            }
            _ => {}
        }
        AppAction::None
    }

    fn key(&mut self, key: Keycode, mods: Mod, _repeat: bool, _ctx: &Ctx) -> AppAction {
        if self.modal.is_some() {
            return self.modal_key(key);
        }
        if self.info.is_some() {
            // Any key closes the card (Esc closes only the card, not the app).
            self.info = None;
            return AppAction::None;
        }
        if mods.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD) {
            match key {
                Keycode::I => return self.show_info(),
                Keycode::C => return self.copy_or_cut(false),
                Keycode::X => return self.copy_or_cut(true),
                Keycode::V => return self.paste(),
                Keycode::N => self.ask_new_folder(),
                Keycode::O => self.ask_open_with(),
                Keycode::Num1 => self.set_view(View::Icons),
                Keycode::Num2 => self.set_view(View::List),
                Keycode::A => self.select_all(),
                _ => {}
            }
            return AppAction::None;
        }
        if self.held.is_some() || self.band.is_some() {
            if key == Keycode::Escape {
                self.held = None;
                self.band = None;
            }
            return AppAction::None;
        }
        // Shift with a move selects from where it started.
        if mods.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD) {
            let k = arrow_alias(key);
            let grid = self.view == View::Icons;
            if matches!(k, Keycode::Up | Keycode::Down | Keycode::Home | Keycode::End) || (grid && matches!(k, Keycode::Left | Keycode::Right)) {
                let anchor = if self.marked.is_some() { self.anchor } else { self.cursor };
                match k {
                    Keycode::Up => self.move_row(-1),
                    Keycode::Down => self.move_row(1),
                    Keycode::Left => self.move_cursor(-1),
                    Keycode::Right => self.move_cursor(1),
                    Keycode::Home => self.move_cursor(-(self.cursor as isize)),
                    _ => self.move_cursor(self.entries.len() as isize),
                }
                self.anchor = anchor;
                self.select_range();
                return AppAction::None;
            }
        }
        match arrow_alias(key) {
            Keycode::F2 => self.ask_rename(),
            Keycode::Delete => self.ask_delete(),
            Keycode::Escape => return AppAction::Quit,
            Keycode::Up => self.move_row(-1),
            Keycode::Down => self.move_row(1),
            Keycode::PageUp => self.move_row(-(self.shown_rows() as isize)),
            Keycode::PageDown => self.move_row(self.shown_rows() as isize),
            Keycode::Left if self.view == View::Icons => self.move_cursor(-1),
            Keycode::Right if self.view == View::Icons => self.move_cursor(1),
            Keycode::Home => self.move_cursor(-(self.cursor as isize)),
            Keycode::End => self.move_cursor(self.entries.len() as isize),
            Keycode::Left | Keycode::Backspace => self.up(),
            Keycode::Right | Keycode::Return | Keycode::KpEnter => return self.open(),
            _ => {}
        }
        AppAction::None
    }

    fn text(&mut self, text: &str, _ctx: &Ctx) -> AppAction {
        if let Some(d) = &mut self.modal {
            d.text(text);
        }
        AppAction::None
    }

    fn pointer(&mut self, ev: PointerEvent, _ctx: &Ctx) -> AppAction {
        if let Some(d) = &mut self.modal {
            match ev {
                PointerEvent::Down { x, y, button: 0, .. } => {
                    let out = d.click(x, y);
                    if let Some(o) = out {
                        return self.finish(o);
                    }
                }
                PointerEvent::Wheel { dy, .. } => d.wheel(dy),
                _ => {}
            }
            return AppAction::None;
        }
        if self.info.is_some() {
            if matches!(ev, PointerEvent::Down { .. }) {
                self.info = None;
            }
            return AppAction::None;
        }
        match ev {
            PointerEvent::Move { x, y } => self.hover = self.row_at(x, y),
            PointerEvent::Wheel { dy, .. } => {
                let max = self.rows().saturating_sub(self.shown_rows());
                self.scroll = if dy > 0 { self.scroll.saturating_sub(1) } else { (self.scroll + 1).min(max) };
            }
            PointerEvent::Down { x, y, button: 0, clicks } => {
                let (toggle, shift) = std::mem::take(&mut self.mods);
                let sb = self.scrollbar();
                match sb.hit(x, y) {
                    Some(SbPart::Up) => self.scroll = self.scroll.saturating_sub(1),
                    Some(SbPart::Down) => self.scroll = (self.scroll + 1).min(self.rows().saturating_sub(self.shown_rows())),
                    Some(SbPart::PageUp) => self.scroll = self.scroll.saturating_sub(self.shown_rows()),
                    Some(SbPart::PageDown) => self.scroll = (self.scroll + self.shown_rows()).min(self.rows().saturating_sub(self.shown_rows())),
                    Some(SbPart::Thumb) => self.sb_drag = true,
                    None => {
                        if self.up_button().is_some_and(|b| contains(b, x, y)) {
                            self.up();
                        } else if let Some(i) = self.row_at(x, y) {
                            let held = Held { idx: i, start: (x, y), pos: (x, y), active: false, outside: false };
                            if shift {
                                if self.marked.is_none() {
                                    self.anchor = self.cursor;
                                }
                                self.cursor = i;
                                self.select_range();
                            } else if toggle {
                                let mut m = self.names();
                                let e = &self.entries[i];
                                if !e.parent && !m.remove(&e.name) {
                                    m.insert(e.name.clone());
                                }
                                self.cursor = i;
                                self.anchor = i;
                                self.marked = Some(m);
                            } else if clicks >= 2 {
                                self.cursor = i;
                                self.marked = None;
                                return self.open();
                            } else {
                                // A press on one of several selected keeps them all, to drag them.
                                if !(self.marked.is_some() && self.is_selected(i)) {
                                    self.marked = None;
                                }
                                self.cursor = i;
                                self.anchor = i;
                                self.held = (!self.entries[i].parent).then_some(held);
                            }
                        } else if contains(self.area(), x, y) {
                            let base = if toggle || shift { self.names() } else { BTreeSet::new() };
                            let y = y + self.scroll as i32 * self.row_h();
                            self.band = Some(Band { start: (x, y), pos: (x, y), base: base.clone(), moved: false });
                            self.marked = Some(base);
                        }
                    }
                }
            }
            PointerEvent::Drag { y, .. } if self.sb_drag => self.scroll = self.scrollbar().offset_for_y(y),
            PointerEvent::Drag { x, y, .. } if self.band.is_some() => self.pull_band(x, y),
            PointerEvent::Drag { x, y, .. } => {
                if let Some(h) = &mut self.held {
                    h.pos = (x, y);
                    h.outside = false;
                    h.active |= (x - h.start.0).abs() > home::DRAG_SLOP || (y - h.start.1).abs() > home::DRAG_SLOP;
                }
            }
            PointerEvent::Up { x, y, .. } => {
                self.sb_drag = false;
                self.band = None;
                let Some(h) = self.held else { return AppAction::None };
                if !h.active {
                    // A plain click on one of several selected leaves just that one.
                    self.held = None;
                    self.marked = None;
                    self.cursor = h.idx;
                    return AppAction::None;
                }
                let dir = if h.outside { None } else { self.folder_at(x, y) };
                let files = self.dragged();
                self.held = None;
                if let Some(dir) = dir.filter(|d| *d != self.dir) {
                    let text = move_items(&files, &dir);
                    self.refresh(None);
                    return AppAction::Toast(text);
                }
            }
            _ => {}
        }
        AppAction::None
    }

    fn click_mods(&mut self, toggle: bool, shift: bool) {
        self.mods = (toggle, shift);
    }

    fn dragged(&self) -> Vec<PathBuf> {
        match self.held {
            Some(h) if h.active => self.selection().into_iter().map(|i| i.1).collect(),
            _ => Vec::new(),
        }
    }

    fn drag_outside(&mut self) {
        if let Some(h) = &mut self.held {
            h.outside = true;
        }
    }

    fn drag_end(&mut self) {
        self.held = None;
    }

    fn drop_dir(&self, x: i32, y: i32) -> Option<PathBuf> {
        // Anywhere else in the window (its path row) means the folder shown.
        self.folder_at(x, y).or_else(|| Some(self.dir.clone()))
    }

    fn drag_over(&mut self, at: Option<(i32, i32)>) {
        self.over = at;
    }

    fn draw(&mut self, c: &mut Canvas, assets: &mut AssetStore, ctx: &Ctx) {
        // The window may have been resized since the last key: other cells to a row, other rows in view.
        self.scroll = self.scroll.min(self.rows().saturating_sub(self.shown_rows()));
        let (tm, fs) = (ctx.tm, ctx.fs);
        let ink = tm.get_color("foreground");
        let paper = tm.get_color("list_bg");
        let faint = crate::launcher::widgets::secondary_ink(tm);
        let line = tm.get_color("line");
        let alt = if tm.relief().is_some() { tm.get_color("home_bg") } else { tm.get_color("surface_alt") };
        let soft = tm.get_color("accent_soft");
        ui::fill_rect(c, Rect::new(0, grid::BAR_H, grid::sw() as u32, (grid::sh() - grid::BAR_H) as u32), tm.get_color("home_bg"));

        // Path bar, boxed, along the bottom.
        let bar = Rect::new(list_x(), path_y(), path_w() as u32, grid::ROW_H as u32);
        ui::fill_rect(c, bar, alt);
        // The folder above: an arrow in a cell of its own.
        let px = match self.up_button() {
            Some(b) => {
                for i in 0..5 {
                    ui::fill_rect(c, Rect::new(b.x() + 10 - i, b.y() + 4 + i, (2 * i + 1) as u32, 1), ink);
                }
                ui::fill_rect(c, Rect::new(b.x() + 9, b.y() + 9, 3, 3), ink);
                ui::fill_rect(c, Rect::new(b.right() - 1, b.y(), 1, b.height()), line);
                b.right() + 5
            }
            None => bar.x() + 6,
        };
        let mut room = bar.right() - px - 6;
        if let Some((p, cut)) = &self.clip {
            let name = match p.as_slice() {
                [one] => file_name(one),
                _ => crate::launcher::i18n::tr_s(&format!("{} items", p.len())),
            };
            let tag = chrome::fit_text(fs, &format!("{}: {name}", crate::launcher::i18n::tr(if *cut { "Cut" } else { "Copy" })), 96);
            let w = fs.measure_text(&tag);
            fs.draw_text(c, bar.right() - w - 6, bar.y() + 1, &tag, faint);
            room -= w + 8;
        } else if self.error.is_none() {
            let n = self.entries.iter().filter(|e| !e.parent).count();
            let count = crate::launcher::i18n::tr_s(&if n == 1 { "1 item".to_string() } else { format!("{n} items") });
            let w = fs.measure_text(&count);
            fs.draw_text(c, bar.right() - w - 6, bar.y() + 1, &count, faint);
            room -= w + 8;
        }
        // "~/Documents/work": the home folder short, and the end of a long path kept (the folder
        // you are in matters more than where it starts).
        let shown = chrome::fit_text_end(fs, &crate::launcher::fileops::tilde(&self.dir), room);
        fs.draw_text(c, px, bar.y() + 1, &shown, ink);
        ui::draw_rect(c, bar, line);

        let area = Rect::new(list_x(), list_y(), list_w() as u32, (path_y() + 1 - list_y()) as u32);
        ui::fill_rect(c, area, paper);
        if self.entries.iter().all(|e| e.parent) {
            // Nothing but ".." (or nothing at all): say so on the row below it.
            let msg = self.error.as_deref().map(|e| format!("Cannot read: {e}")).unwrap_or_else(|| "Empty folder".into());
            let msg = crate::launcher::i18n::tr_s(&msg);
            let row = if self.entries.is_empty() { 0 } else { 1 };
            fs.draw_text(c, area.x() + 20, widgets::text_origin(area.y() + row * grid::ROW_H, grid::ROW_H), &msg, faint);
        }
        // The folder a drag would drop into is lit, the button for the folder above too.
        let drag = self.held.filter(|h| h.active && !h.outside);
        let target = drag.map(|h| h.pos).or(self.over).and_then(|(x, y)| {
            if self.up_button().is_some_and(|b| contains(b, x, y)) {
                return Some(None);
            }
            self.row_at(x, y).filter(|&i| self.entries[i].is_dir && !(drag.is_some() && self.is_selected(i))).map(Some)
        });
        let per = self.per_row();
        for (n, e) in self.entries.iter().enumerate().skip(self.scroll * per).take(self.shown_rows() * per) {
            let row = self.cell(n);
            let sel = self.is_selected(n) || target == Some(Some(n));
            if self.view == View::Icons {
                let col = if e.name.starts_with('.') { faint } else { ink };
                home::draw_file_tile(c, assets, fs, tm, &e.name, e.is_dir.then_some(e.icon), (row.x() + 2, row.y(), row.width() as i32 - 4), sel, col);
                continue;
            }
            if sel {
                widgets::draw_row_plate(c, tm, row);
            } else if Some(n) == self.hover {
                ui::fill_rect(c, row, soft);
            }
            let fg = if sel { widgets::selection(tm).fg } else if e.name.starts_with('.') && !e.parent { faint } else { ink };
            // A small folder, or a small page with its corner cut.
            if e.is_dir {
                home::draw_folder_glyph(c, row.x() + 5, row.y() + 3, fg);
            } else {
                let (x, y) = (row.x() + 6, row.y() + 3);
                for (dx, dy, w, h) in [(0, 0, 6, 1), (0, 0, 1, 10), (0, 9, 8, 1), (7, 2, 1, 8), (6, 1, 1, 1), (5, 0, 1, 3), (5, 2, 3, 1)] {
                    ui::fill_rect(c, Rect::new(x + dx, y + dy, w, h), fg);
                }
            }
            let size = if e.is_dir { String::new() } else { format_size(e.size) };
            let sw = fs.measure_text(&size);
            // Name, date, size: the date and the size each in a column of their own.
            let date = e.modified.map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d").to_string()).unwrap_or_default();
            let date_x = row.right() - 6 - fs.measure_text("1023 MB") - 12 - fs.measure_text("2026-12-22");
            let name = chrome::fit_text(fs, &e.name, date_x - row.x() - 28);
            let ty = widgets::text_origin(row.y(), row.height() as i32);
            fs.draw_text(c, row.x() + 20, ty, &name, fg);
            fs.draw_text(c, date_x, ty, &date, if sel { fg } else { faint });
            fs.draw_text(c, row.right() - sw - 6, ty, &size, if sel { fg } else { faint });
            widgets::draw_row_rule(c, tm, row);
        }
        ui::draw_rect(c, area, line);
        if target == Some(None) {
            if let Some(b) = self.up_button() {
                ui::draw_rect(c, b, ink);
            }
        }
        if let Some(b) = self.band.as_ref().filter(|b| b.moved) {
            let dy = self.scroll as i32 * self.row_h();
            let a = self.area();
            let x0 = b.start.0.min(b.pos.0).clamp(a.x(), a.right() - 1);
            let x1 = b.start.0.max(b.pos.0).clamp(a.x(), a.right() - 1);
            let y0 = (b.start.1.min(b.pos.1) - dy).clamp(a.y(), a.bottom() - 1);
            let y1 = (b.start.1.max(b.pos.1) - dy).clamp(a.y(), a.bottom() - 1);
            ui::draw_rect(c, Rect::new(x0, y0, (x1 - x0 + 1) as u32, (y1 - y0 + 1) as u32), ink);
        }
        self.scrollbar().draw(c, tm, if self.sb_drag { Some(SbPart::Thumb) } else { None });
        if let Some(i) = &self.info {
            draw_info(c, ctx, i);
        }
        if let Some(d) = &self.modal {
            d.draw(c, fs, tm);
        }
        if let Some(h) = drag {
            draw_drag_tag(c, fs, tm, h.pos, &self.dragged());
        }
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Move `files` into `dir` and say what happened (nothing is ever written over).
pub fn move_items(files: &[PathBuf], dir: &Path) -> String {
    let (mut done, mut failed) = (0, None);
    for f in files {
        if f.parent() == Some(dir) {
            continue;
        }
        match fileops::move_to(f, dir) {
            Ok(_) => done += 1,
            Err(e) => failed = Some(e),
        }
    }
    crate::launcher::i18n::tr_s(&match (failed, files) {
        (Some(e), _) => e,
        (None, _) if done == 0 => "It is already here".to_string(),
        (None, [one]) => format!("Moved \"{}\" into \"{}\"", file_name(one), file_name(dir)),
        (None, _) => format!("Moved {done} items into \"{}\"", file_name(dir)),
    })
}

/// What is being dragged, in a small label by the pointer.
pub fn draw_drag_tag(c: &mut Canvas, fs: &crate::font::FontSystem, tm: &crate::theme::ThemeManager, at: (i32, i32), files: &[PathBuf]) {
    let text = match files {
        [] => return,
        [one] => chrome::fit_text(fs, &file_name(one), 120),
        _ => crate::launcher::i18n::tr_s(&format!("{} items", files.len())),
    };
    let r = Rect::new(at.0 + 8, at.1 + 6, fs.measure_text(&text) as u32 + 8, grid::ROW_H as u32);
    let sel = widgets::selection(tm);
    widgets::draw_row_plate(c, tm, r);
    ui::draw_rect(c, r, tm.get_color("foreground"));
    fs.draw_text(c, r.x() + 4, widgets::text_origin(r.y(), grid::ROW_H), &text, sel.fg);
}

/// The Info card: a panel with the name as its title and label / value rows; the location wraps
/// onto a second row when it is long.
fn draw_info(c: &mut Canvas, ctx: &Ctx, card: &InfoCard) {
    use crate::launcher::i18n::tr;
    let (tm, fs) = (ctx.tm, ctx.fs);
    let r = Rect::new(12, grid::BAR_H + 8, (grid::sw() - 24) as u32, 136);
    widgets::draw_panel(c, tm, r);
    let ink = tm.get_color("foreground");
    let faint = widgets::secondary_ink(tm);
    let inner = r.width() as i32 - 20;
    fs.draw_display_text(c, r.x() + 10, r.y() + 7, &chrome::fit_display_text(fs, &card.title, inner), ink);
    let label_w = card.rows.iter().map(|(k, _)| fs.measure_text(tr(k))).max().unwrap_or(0) + 8;
    let vx = r.x() + 10 + label_w;
    let vw = r.right() - 10 - vx;
    let mut y = r.y() + 28;
    for (k, v) in &card.rows {
        fs.draw_text(c, r.x() + 10, y, tr(k), faint);
        let lines = wrap_chars(fs, v, vw, 3);
        for l in &lines {
            fs.draw_text(c, vx, y, l, ink);
            y += 14;
        }
        if lines.is_empty() {
            y += 14;
        }
    }
}

/// Break `s` into at most `max` lines of width `w` (by character, for paths); the last line is
/// shortened with an ellipsis when it still does not fit.
fn wrap_chars(fs: &crate::font::FontSystem, s: &str, w: i32, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        cur.push(chars[i]);
        if fs.measure_text(&cur) > w && cur.chars().count() > 1 {
            cur.pop();
            if out.len() + 1 == max {
                let rest: String = chars[i - cur.chars().count()..].iter().collect();
                out.push(chrome::fit_text(fs, &rest, w));
                return out;
            }
            out.push(std::mem::take(&mut cur));
            continue;
        }
        i += 1;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The apps "Open With" lists, in order. The ones after Music only when they are registered.
fn open_with_apps() -> Vec<&'static str> {
    let mut v = vec!["Text Editor", "Images", "Sheet", "Music"];
    v.extend(["Paint", "Stacks", "Graph"].into_iter().filter(|n| registered(n)));
    v
}

fn registered(name: &str) -> bool {
    crate::launcher::apps::REGISTRY.iter().any(|d| d.name == name)
}

/// "Edit in Paint" only exists when the Paint app is registered.
pub fn paint_installed() -> bool {
    registered("Paint")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &str, dir: bool) -> Entry {
        Entry { name: name.into(), is_dir: dir, size: 0, parent: false, modified: None, icon: "icons/Folder" }
    }

    #[test]
    fn sizes_are_human_readable() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1.0 KB");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(10 * 1024), "10 KB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_size(3 * 1024u64.pow(3)), "3.0 GB");
    }

    #[test]
    fn folders_sort_before_files_case_insensitively() {
        let mut v = vec![e("b.txt", false), e("Zed", true), e("a.txt", false), e("apple", true)];
        v.push(Entry::up());
        sort_entries(&mut v);
        let names: Vec<_> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["..", "apple", "Zed", "a.txt", "b.txt"]);
    }

    #[test]
    fn browses_a_real_directory() {
        let base = std::env::temp_dir().join(format!("harbour_files_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("a.txt"), b"hello").unwrap();
        std::fs::write(base.join(".hid"), b"x").unwrap();
        let mut f = Files::new(base.clone());
        let names: Vec<_> = f.entries.iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, ["..", "sub", "a.txt"], "hidden files are not listed");
        assert_eq!(f.entries[2].size, 5);
        f.cursor = 1;
        f.open();
        assert_eq!(f.dir, base.join("sub"));
        f.up();
        assert_eq!(f.dir, base);
        assert_eq!(f.entries[f.cursor].name, "sub", "going up re-selects the folder we left");
        f.hidden = true;
        f.reload(None);
        assert!(f.entries.iter().any(|e| e.name == ".hid"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cursor_scrolls_into_view() {
        let mut f = Files::new(PathBuf::from("/nonexistent_dir_for_test"));
        f.entries = (0..30).map(|i| e(&format!("f{i}"), false)).collect();
        f.cursor = 29;
        f.follow();
        assert_eq!(f.scroll, 30 - visible());
        f.cursor = 0;
        f.follow();
        assert_eq!(f.scroll, 0);
    }

    fn sandbox(tag: &str) -> (PathBuf, Files) {
        let base = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("harbour_files_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("work")).unwrap();
        let mut f = Files::new(base.join("work"));
        f.trash = Some(base.join("Trash"));
        (base, f)
    }

    fn select(f: &mut Files, name: &str) {
        f.cursor = f.entries.iter().position(|e| e.name == name).unwrap_or_else(|| panic!("{name} not listed"));
    }

    fn type_name(f: &mut Files, name: &str) {
        f.modal.as_mut().unwrap().text(name);
    }

    #[test]
    fn new_folder_creates_selects_and_refuses_bad_names() {
        let (base, mut f) = sandbox("newdir");
        f.ask_new_folder();
        type_name(&mut f, "Docs");
        let a = f.modal_key(Keycode::Return);
        assert!(matches!(a, AppAction::Toast(t) if t.contains("Created Docs")));
        assert!(base.join("work/Docs").is_dir());
        assert_eq!(f.entries[f.cursor].name, "Docs");
        // A clash keeps the prompt open with the typed name.
        f.ask_new_folder();
        type_name(&mut f, "Docs");
        let a = f.modal_key(Keycode::Return);
        assert!(matches!(a, AppAction::Toast(t) if t.contains("already exists")));
        assert!(f.modal.is_some(), "the prompt comes back so the name can be fixed");
        f.modal_key(Keycode::Escape);
        // A slash is refused.
        f.ask_new_folder();
        type_name(&mut f, "a/b");
        let a = f.modal_key(Keycode::Return);
        assert!(matches!(a, AppAction::Toast(_)));
        assert!(!base.join("work/a").exists());
        // A hidden name says so.
        f.modal = None;
        f.ask_new_folder();
        type_name(&mut f, ".cache");
        let a = f.modal_key(Keycode::Return);
        assert!(matches!(a, AppAction::Toast(t) if t.contains("hidden")));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rename_keeps_the_selection_and_japanese_names_work() {
        let (base, mut f) = sandbox("rename");
        std::fs::write(base.join("work/a.txt"), "A").unwrap();
        std::fs::write(base.join("work/b.txt"), "B").unwrap();
        f.reload(None);
        select(&mut f, "a.txt");
        f.ask_rename();
        type_name(&mut f, "日本語のメモ.txt");
        f.modal_key(Keycode::Return);
        assert!(base.join("work/日本語のメモ.txt").exists() && !base.join("work/a.txt").exists());
        assert_eq!(f.entries[f.cursor].name, "日本語のメモ.txt");
        // Renaming onto an existing name never overwrites.
        f.ask_rename();
        type_name(&mut f, "b.txt");
        let a = f.modal_key(Keycode::Return);
        assert!(matches!(a, AppAction::Toast(t) if t.contains("already exists")));
        assert_eq!(std::fs::read_to_string(base.join("work/b.txt")).unwrap(), "B");
        f.modal_key(Keycode::Escape);
        // The ".." row cannot be renamed or deleted.
        f.cursor = 0;
        assert!(f.entries[0].parent);
        f.ask_rename();
        f.ask_delete();
        assert!(f.modal.is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn delete_asks_first_defaults_to_cancel_and_goes_to_the_trash() {
        let (base, mut f) = sandbox("delete");
        std::fs::write(base.join("work/a.txt"), "A").unwrap();
        f.reload(None);
        select(&mut f, "a.txt");
        f.ask_delete();
        // Enter alone cancels.
        f.modal_key(Keycode::Return);
        assert!(base.join("work/a.txt").exists(), "Enter on the default button keeps the file");
        f.ask_delete();
        f.modal_key(Keycode::Escape);
        assert!(base.join("work/a.txt").exists());
        f.ask_delete();
        f.modal_key(Keycode::Right);
        let a = f.modal_key(Keycode::Return);
        assert!(matches!(a, AppAction::Toast(t) if t.contains("Trash")));
        assert!(!base.join("work/a.txt").exists());
        assert_eq!(std::fs::read_to_string(base.join("Trash/files/a.txt")).unwrap(), "A", "recoverable");
        // In the Trash the second delete is for good.
        f.dir = base.join("Trash/files");
        f.reload(None);
        select(&mut f, "a.txt");
        f.ask_delete();
        assert!(matches!(&f.modal.as_ref().unwrap().tag, Ask::Delete(_, true)));
        f.modal_key(Keycode::Right);
        f.modal_key(Keycode::Return);
        assert!(!base.join("Trash/files/a.txt").exists());
        assert!(!base.join("Trash/info/a.txt.trashinfo").exists(), "its .trashinfo goes too");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn restore_brings_a_trashed_item_back() {
        let fs = crate::font::FontSystem::new();
        let tm = crate::theme::ThemeManager::new(crate::theme::Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = crate::system::mock::MockBackend::new();
        let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
        let (base, mut f) = sandbox("restore");
        std::fs::write(base.join("work/a.txt"), "A").unwrap();
        f.reload(None);
        select(&mut f, "a.txt");
        assert!(f.restorable().is_empty(), "nothing to restore outside the Trash");
        assert!(!f.menu().iter().any(|m| m.id == "restore" || m.id == "empty"));
        f.ask_delete();
        f.modal_key(Keycode::Right);
        f.modal_key(Keycode::Return);
        // Something new took the name meanwhile.
        std::fs::write(base.join("work/a.txt"), "NEW").unwrap();
        f.menu_action("trash", &ctx);
        assert_eq!(f.dir, base.join("Trash/files"));
        select(&mut f, "a.txt");
        let ids: Vec<_> = f.menu().iter().map(|m| m.id).collect();
        assert!(ids.contains(&"restore") && ids.contains(&"empty"));
        let a = f.restore();
        assert!(matches!(a, AppAction::Toast(t) if t.contains("a copy.txt")));
        assert_eq!(std::fs::read_to_string(base.join("work/a.txt")).unwrap(), "NEW", "never overwrites");
        assert_eq!(std::fs::read_to_string(base.join("work/a copy.txt")).unwrap(), "A");
        assert!(!base.join("Trash/info/a.txt.trashinfo").exists());
        assert!(f.entries.iter().all(|e| e.parent), "the Trash is empty again");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn empty_trash_asks_then_removes_everything() {
        let (base, mut f) = sandbox("emptytrash");
        let t = base.join("Trash");
        assert!(matches!(f.ask_empty_trash(), AppAction::Toast(m) if m.contains("empty")));
        assert!(f.modal.is_none());
        for n in ["a", "b"] {
            std::fs::write(base.join("work").join(n), n).unwrap();
            fileops::trash(&base.join("work").join(n), &t).unwrap();
        }
        f.dir = t.join("files");
        f.reload(None);
        f.ask_empty_trash();
        f.modal_key(Keycode::Return);
        assert_eq!(std::fs::read_dir(t.join("files")).unwrap().count(), 2, "Enter alone cancels");
        f.ask_empty_trash();
        f.modal_key(Keycode::Right);
        let a = f.modal_key(Keycode::Return);
        assert!(matches!(a, AppAction::Toast(m) if m.contains("Emptied")));
        assert_eq!(std::fs::read_dir(t.join("files")).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(t.join("info")).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn info_card_shows_the_facts_and_any_key_closes_it() {
        let fs = crate::font::FontSystem::new();
        let tm = crate::theme::ThemeManager::new(crate::theme::Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = crate::system::mock::MockBackend::new();
        let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
        let (base, mut f) = sandbox("info");
        std::fs::create_dir_all(base.join("work/d")).unwrap();
        std::fs::write(base.join("work/d/x"), vec![0u8; 2048]).unwrap();
        f.reload(None);
        select(&mut f, "d");
        f.show_info();
        let card = f.info.clone().expect("card");
        assert_eq!(card.title, "d");
        let row = |k: &str| card.rows.iter().find(|r| r.0 == k).map(|r| r.1.clone()).unwrap();
        assert_eq!(row("Kind"), "Folder");
        assert_eq!(row("Size"), "2.0 KB (2048 B)");
        assert_eq!(row("Location"), base.join("work").to_string_lossy());
        assert!(row("Permissions").starts_with("rwx"));
        assert!(f.describe().contains("Info card"));
        f.key(Keycode::Escape, Mod::NOMOD, false, &ctx);
        assert!(f.info.is_none(), "Esc closes the card");
        f.cursor = 0;
        f.show_info();
        assert!(f.info.is_none(), "no card for the .. row");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn copy_cut_paste_never_overwrite() {
        let (base, mut f) = sandbox("paste");
        std::fs::create_dir_all(base.join("work/dst")).unwrap();
        std::fs::write(base.join("work/a.txt"), "A").unwrap();
        f.reload(None);
        select(&mut f, "a.txt");
        f.copy_or_cut(false);
        assert!(matches!(f.paste(), AppAction::Toast(t) if t.contains("a copy.txt")), "pasting next to the original renames");
        assert_eq!(std::fs::read_to_string(base.join("work/a copy.txt")).unwrap(), "A");
        // Cut, go into dst, paste: moved.
        select(&mut f, "a copy.txt");
        f.copy_or_cut(true);
        assert!(matches!(f.paste(), AppAction::Toast(t) if t.contains("already here")));
        select(&mut f, "dst");
        f.open();
        f.paste();
        assert!(base.join("work/dst/a copy.txt").exists() && !base.join("work/a copy.txt").exists());
        assert!(f.clip.is_none(), "a cut is used up by its paste");
        // A copy pasted over a same-named file keeps both.
        std::fs::write(base.join("work/dst/a.txt"), "OTHER").unwrap();
        f.dir = base.join("work");
        f.reload(None);
        select(&mut f, "a.txt");
        f.copy_or_cut(false);
        f.dir = base.join("work/dst");
        f.reload(None);
        f.paste();
        assert_eq!(std::fs::read_to_string(base.join("work/dst/a.txt")).unwrap(), "OTHER");
        assert_eq!(std::fs::read_to_string(base.join("work/dst/a copy 2.txt")).unwrap(), "A");
        // The source vanished: a toast, not a crash.
        std::fs::remove_file(base.join("work/a.txt")).unwrap();
        assert!(matches!(f.paste(), AppAction::Toast(t) if t.contains("gone")));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn enter_opens_by_type_and_explains_what_it_cannot_open() {
        let (base, mut f) = sandbox("open");
        for n in ["n.txt", "p.png", "t.csv", "s.mp3", "g.graph", "x.bin", "README"] {
            std::fs::write(base.join("work").join(n), "x").unwrap();
        }
        f.reload(None);
        for n in ["n.txt", "p.png", "t.csv", "s.mp3", "g.graph"] {
            select(&mut f, n);
            assert_eq!(f.open(), AppAction::Open { app: None, path: base.join("work").join(n) }, "{n}");
        }
        select(&mut f, "x.bin");
        assert!(matches!(f.open(), AppAction::Toast(t) if t.contains(".bin") && t.contains("Open With")));
        select(&mut f, "README");
        assert!(matches!(f.open(), AppAction::Toast(t) if t.contains("extension")));
        // Open With offers the apps and returns the chosen one.
        select(&mut f, "x.bin");
        f.ask_open_with();
        f.modal_key(Keycode::Down); // Images
        let a = f.modal_key(Keycode::Return);
        assert_eq!(a, AppAction::Open { app: Some("Images".into()), path: base.join("work/x.bin") });
        // The row chosen is the app opened, down to the last one.
        select(&mut f, "t.csv");
        f.ask_open_with();
        for _ in 1..open_with_apps().len() {
            f.modal_key(Keycode::Down);
        }
        let a = f.modal_key(Keycode::Return);
        assert_eq!(a, AppAction::Open { app: Some("Graph".into()), path: base.join("work/t.csv") });
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_menu_follows_the_selection_and_the_clipboard() {
        let (base, mut f) = sandbox("menu");
        std::fs::write(base.join("work/a.txt"), "A").unwrap();
        f.reload(None);
        let ids = |f: &Files| f.menu().iter().map(|m| m.id).collect::<Vec<_>>();
        f.cursor = 0; // ".."
        assert!(!ids(&f).contains(&"delete") && !ids(&f).contains(&"rename") && ids(&f).contains(&"newdir"));
        select(&mut f, "a.txt");
        assert!(ids(&f).contains(&"with") && ids(&f).contains(&"delete") && !ids(&f).contains(&"paste"));
        f.copy_or_cut(false);
        assert!(ids(&f).contains(&"paste"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn an_empty_folder_lists_only_the_parent_row_and_a_long_name_is_listed_whole() {
        let (base, mut f) = sandbox("empty");
        assert_eq!(f.entries.len(), 1);
        assert!(f.entries[0].parent);
        assert!(f.selected().is_none());
        // Linux file names are at most 255 bytes; 7 x 10 Japanese characters is 210 bytes plus the extension.
        let long = format!("{}.txt", "とても長いファイル名".repeat(7));
        std::fs::write(base.join("work").join(&long), "x").unwrap();
        f.reload(None);
        assert_eq!(f.entries[1].name, long);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn icons_move_in_four_directions_and_the_view_is_kept() {
        let (base, _) = sandbox("icons");
        for i in 0..10 {
            std::fs::write(base.join("work").join(format!("f{i}.txt")), "x").unwrap();
        }
        let file = base.join("data/files-view");
        assert_eq!(load_view(&file), View::Icons, "icons unless the list was chosen");
        let mut f = Files::new(base.join("work"));
        f.view_file = Some(file.clone());
        f.set_view(View::Icons);
        assert!(f.entries.iter().all(|e| !e.parent), "no .. among the icons");
        let per = f.per_row();
        assert_eq!((per, f.rows(), f.shown_rows()), (4, 3, 3), "the Cardputer Zero's screen");
        f.move_cursor(1);
        f.move_row(1);
        assert_eq!(f.cursor, 5);
        f.move_row(1);
        assert_eq!(f.cursor, 9);
        f.move_row(1);
        assert_eq!(f.cursor, 9, "the last row is the end");
        // What is drawn in a cell is what a click there hits.
        for i in 0..10 {
            let r = f.cell(i);
            assert_eq!(f.row_at(r.x() + 36, r.y() + 20), Some(i));
        }
        f.set_view(View::List);
        assert_eq!(f.entries[f.cursor].name, "f9.txt", "the selection stays");
        assert_eq!(load_view(&file), View::List);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn what_changes_in_the_folder_shows_by_itself() {
        let fs = crate::font::FontSystem::new();
        let tm = crate::theme::ThemeManager::new(crate::theme::Theme::load_from_yaml("assets/themes/theme-paper.yaml").unwrap());
        let sys = crate::system::mock::MockBackend::new();
        let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: chrono::Local::now() };
        let (base, mut f) = sandbox("watch");
        std::fs::write(base.join("work/b.txt"), "x").unwrap();
        f.reload(Some("b.txt"));
        std::fs::write(base.join("work/a.txt"), "x").unwrap();
        // As if read long ago (a file system may keep whole seconds only).
        f.stamp = Some(SystemTime::UNIX_EPOCH);
        assert!(!f.tick(&ctx), "not on every frame");
        f.looked = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
        assert!(f.tick(&ctx));
        assert_eq!(f.entries.len(), 3);
        assert_eq!(f.entries[f.cursor].name, "b.txt", "the selection stays on its file");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn several_are_selected_and_cut_pasted_and_trashed_together() {
        let (base, mut f) = sandbox("many");
        for n in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(base.join("work").join(n), n).unwrap();
        }
        std::fs::create_dir(base.join("work/sub")).unwrap();
        f.reload(None);
        select(&mut f, "a.txt");
        f.move_cursor(0);
        let (tm, fs, sys) = (crate::theme::ThemeManager::new(crate::theme::Theme::load_from_yaml("assets/themes/theme-black.yaml").unwrap()), crate::font::FontSystem::new(), crate::system::mock::MockBackend::new());
        let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: crate::rt::now() };
        f.key(Keycode::Down, Mod::LSHIFTMOD, false, &ctx);
        assert_eq!(f.selection().len(), 2);
        assert!(f.selected().is_none(), "Rename and Info are for one item");
        f.copy_or_cut(true);
        select(&mut f, "sub");
        f.marked = None;
        f.open();
        f.paste();
        assert!(base.join("work/sub/a.txt").exists() && base.join("work/sub/b.txt").exists() && !base.join("work/a.txt").exists());
        f.select_all();
        f.ask_delete();
        f.modal_key(Keycode::Right);
        f.modal_key(Keycode::Return);
        assert!(!base.join("work/sub/a.txt").exists() && base.join("Trash/files/b.txt").exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_drag_onto_a_folder_moves_the_selection_there() {
        let (base, mut f) = sandbox("drag");
        for n in ["a.txt", "b.txt"] {
            std::fs::write(base.join("work").join(n), n).unwrap();
        }
        std::fs::create_dir(base.join("work/sub")).unwrap();
        f.reload(None);
        let (tm, fs, sys) = (crate::theme::ThemeManager::new(crate::theme::Theme::load_from_yaml("assets/themes/theme-black.yaml").unwrap()), crate::font::FontSystem::new(), crate::system::mock::MockBackend::new());
        let ctx = Ctx { fs: &fs, tm: &tm, sys: &sys, now: crate::rt::now() };
        let mid = |f: &Files, n: &str| {
            let r = f.cell(f.entries.iter().position(|e| e.name == n).unwrap());
            (r.x() + 30, r.y() + 4)
        };
        f.select_all();
        f.marked.as_mut().unwrap().remove("sub");
        let ((x, y), (tx, ty)) = (mid(&f, "a.txt"), mid(&f, "sub"));
        f.pointer(PointerEvent::Down { x, y, button: 0, clicks: 1 }, &ctx);
        f.pointer(PointerEvent::Drag { x: tx, y: ty, dx: 0, dy: 0 }, &ctx);
        assert_eq!(f.dragged().len(), 2);
        f.pointer(PointerEvent::Up { x: tx, y: ty, button: 0 }, &ctx);
        assert!(base.join("work/sub/a.txt").exists() && base.join("work/sub/b.txt").exists());
        // Ctrl-click adds and takes away; a press on empty space lets go of everything.
        let (x, y) = mid(&f, "sub");
        f.click_mods(true, false);
        f.pointer(PointerEvent::Down { x, y, button: 0, clicks: 1 }, &ctx);
        assert!(f.selection().is_empty(), "it was the selected one");
        f.pointer(PointerEvent::Down { x, y: f.area().bottom() - 1, button: 0, clicks: 1 }, &ctx);
        f.pointer(PointerEvent::Drag { x: x + 20, y: f.area().y(), dx: 0, dy: 0 }, &ctx);
        assert_eq!(f.selection().len(), 1, "the band reaches the folder");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn the_window_is_named_after_the_folder() {
        let (base, mut f) = sandbox("title");
        assert_eq!(f.window_title(), "work");
        f.dir = PathBuf::from("/");
        assert_eq!(f.window_title(), "/");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn help_rows_are_filled_in() {
        crate::launcher::help::check_app_rows("Files", &Files::new(std::env::temp_dir()).help());
    }
}
