//! Infrared frames: the protocols a remote speaks (NEC, NECext, Samsung32, Sony SIRC, Philips RC5 /
//! RC5X / RC6, Panasonic Kaseikyo) read from the pulse / space lengths `/dev/lirc*` gives, and the
//! name of the button from `assets/data/irdb.tsv` (built from Flipper-IRDB, CC0-1.0, by
//! `tools/build_irdb.py`). Address and command are read the way Flipper reads them, so a frame
//! and an IRDB row of the same button match.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

/// One decoded frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IrCode {
    pub proto: &'static str,
    pub addr: u32,
    pub cmd: u32,
}

impl IrCode {
    /// "NEC  A:04 C:08" (the width of each field follows the protocol).
    pub fn text(&self) -> String {
        let w = |bits: u32| ((bits + 3) / 4) as usize;
        let (aw, cw) = match self.proto {
            "NEC" | "Samsung32" | "RC6" | "SIRC15" => (w(8), w(8)),
            "NECext" => (w(16), w(16)),
            "SIRC" | "RC5" | "RC5X" => (w(8), w(8)),
            "SIRC20" => (w(16), w(8)),
            "Kaseikyo" => (w(32), w(12)),
            _ => (2, 2),
        };
        format!("{}  A:{:0aw$X} C:{:0cw$X}", self.proto, self.addr, self.cmd, aw = aw, cw = cw)
    }
}

fn near(v: u32, target: u32) -> bool {
    let t = target as i64;
    (v as i64 - t).abs() <= t * 30 / 100
}

/// A pulse-distance frame (NEC, Samsung32, Kaseikyo): a header, then `bits` bits sent least
/// significant first, each a short mark and a short (0) or long (1) space. The bits as bytes.
fn pulse_distance(e: &[u32], hdr: (u32, u32), mark: u32, one: u32, bits: usize) -> Option<Vec<u8>> {
    if e.len() < 2 + bits * 2 || !near(e[0], hdr.0) || !near(e[1], hdr.1) {
        return None;
    }
    let mut out = vec![0u8; (bits + 7) / 8];
    for i in 0..bits {
        let (m, s) = (e[2 + i * 2], e[3 + i * 2]);
        if !near(m, mark) {
            return None;
        }
        if near(s, one) {
            out[i / 8] |= 1 << (i % 8);
        } else if !near(s, mark) {
            return None;
        }
    }
    Some(out)
}

/// Mark / space lengths as half-bit levels of `unit` µs (true = mark), from the first edge on.
fn halves(e: &[u32], unit: u32, max: u32) -> Option<Vec<bool>> {
    let mut v = Vec::new();
    for (i, &d) in e.iter().enumerate() {
        let n = (d + unit / 2) / unit;
        if n == 0 || n > max || !near(d, n * unit) {
            return None;
        }
        v.extend(std::iter::repeat(i % 2 == 0).take(n as usize));
    }
    Some(v)
}

fn msb(bits: &[bool]) -> u32 {
    bits.iter().fold(0, |v, &b| v << 1 | b as u32)
}

/// Philips RC5: 14 bi-phase bits of 2 x 889 µs (1 = space then mark): start, field (0 = RC5X),
/// toggle, 5 address bits, 6 command bits.
fn rc5(e: &[u32]) -> Option<IrCode> {
    let mut h = halves(e, 889, 2)?;
    // The first bit is a 1: its space half comes before the first mark, unseen.
    h.insert(0, false);
    if h.len() % 2 == 1 {
        h.push(false);
    }
    if h.len() != 28 {
        return None;
    }
    let bits: Vec<bool> = h.chunks(2).map(|p| (!p[0] && p[1]).then_some(true).or((p[0] && !p[1]).then_some(false))).collect::<Option<_>>()?;
    if !bits[0] {
        return None;
    }
    Some(IrCode { proto: if bits[1] { "RC5" } else { "RC5X" }, addr: msb(&bits[3..8]), cmd: msb(&bits[8..14]) })
}

/// Philips RC6 mode 0: a 2666 / 889 µs leader, then bi-phase bits of 2 x 444 µs (1 = mark then
/// space): start, 3 mode bits, a toggle bit twice as long, 8 address bits, 8 command bits.
fn rc6(e: &[u32]) -> Option<IrCode> {
    if e.len() < 4 || !near(e[0], 2666) || !near(e[1], 889) {
        return None;
    }
    let mut h = halves(&e[2..], 444, 3)?;
    if h.len() % 2 == 1 {
        h.push(false);
    }
    if h.len() != 44 {
        return None;
    }
    let bit = |p: &[bool]| (p[0] && !p[1]).then_some(true).or((!p[0] && p[1]).then_some(false));
    let head: Vec<bool> = h[..8].chunks(2).map(bit).collect::<Option<_>>()?;
    if !head[0] || msb(&head[1..4]) != 0 {
        return None;
    }
    // The toggle bit: two units of one level, then two of the other.
    if h[8] != h[9] || h[10] != h[11] || h[9] == h[10] {
        return None;
    }
    let data: Vec<bool> = h[12..].chunks(2).map(bit).collect::<Option<_>>()?;
    Some(IrCode { proto: "RC6", addr: msb(&data[..8]), cmd: msb(&data[8..16]) })
}

/// Sony SIRC: a 2400 µs mark, then 12, 15 or 20 bits (least significant first): a 600 µs space
/// and a 600 (0) or 1200 µs (1) mark. Command 7 bits, then the address.
fn sirc(e: &[u32]) -> Option<IrCode> {
    if e.len() < 25 || !near(e[0], 2400) {
        return None;
    }
    let bits = (e.len() - 1) / 2;
    let proto = match bits {
        12 => "SIRC",
        15 => "SIRC15",
        20 => "SIRC20",
        _ => return None,
    };
    let mut v: u32 = 0;
    for i in 0..bits {
        let (sp, pu) = (e[1 + i * 2], e[2 + i * 2]);
        if !near(sp, 600) {
            return None;
        }
        if near(pu, 1200) {
            v |= 1 << i;
        } else if !near(pu, 600) {
            return None;
        }
    }
    Some(IrCode { proto, addr: v >> 7, cmd: v & 0x7F })
}

/// Panasonic / Kaseikyo: 48 bits after a 3456 / 1728 µs header; read as Flipper does (vendor,
/// genre and id into the address, 10 command bits), and only with both parity checks right.
fn kaseikyo(e: &[u32]) -> Option<IrCode> {
    let d = pulse_distance(e, (3456, 1728), 432, 1296, 48)?;
    let vendor = u16::from_le_bytes([d[0], d[1]]) as u32;
    let vp = d[0] ^ d[1];
    if d[2] & 0x0F != (vp & 0x0F) ^ (vp >> 4) || d[5] != d[2] ^ d[3] ^ d[4] {
        return None;
    }
    let (genre1, genre2) = ((d[2] >> 4) as u32, (d[3] & 0x0F) as u32);
    let cmd = (d[3] >> 4) as u32 | ((d[4] & 0x3F) as u32) << 4;
    let id = (d[4] >> 6) as u32;
    Some(IrCode { proto: "Kaseikyo", addr: id << 24 | vendor << 8 | genre1 << 4 | genre2, cmd })
}

/// The protocol and code of a frame; None when it is none of the known ones (or a repeat code).
pub fn decode(e: &[u32]) -> Option<IrCode> {
    if let Some(b) = pulse_distance(e, (9000, 4500), 560, 1690, 32) {
        return Some(if b[0] == !b[1] && b[2] == !b[3] {
            IrCode { proto: "NEC", addr: b[0] as u32, cmd: b[2] as u32 }
        } else {
            IrCode { proto: "NECext", addr: u16::from_le_bytes([b[0], b[1]]) as u32, cmd: u16::from_le_bytes([b[2], b[3]]) as u32 }
        });
    }
    if let Some(b) = pulse_distance(e, (4500, 4500), 560, 1690, 32) {
        if b[0] == b[1] && b[2] == !b[3] {
            return Some(IrCode { proto: "Samsung32", addr: b[0] as u32, cmd: b[2] as u32 });
        }
    }
    kaseikyo(e).or_else(|| sirc(e)).or_else(|| rc6(e)).or_else(|| rc5(e))
}

/// The AEHA format (家製協, the Japanese makers' one: air conditioners, lights, TVs): a header
/// of about 8 T / 4 T (T ≈ 425 µs), then bits of a T mark and a T (0) or 3 T (1) space, least
/// significant first, as many bytes as the device needs. Reading stops at the first long space
/// (an air conditioner sends its frame twice, a few ms apart). None under 2 bytes.
pub fn aeha_bytes(e: &[u32]) -> Option<Vec<u8>> {
    if e.len() < 4 || !(2900..=4000).contains(&e[0]) || !(1300..=2100).contains(&e[1]) {
        return None;
    }
    let mut bits = Vec::new();
    let mut i = 2;
    while i + 1 < e.len() {
        let (m, s) = (e[i], e[i + 1]);
        if !near(m, 450) {
            break;
        }
        if near(s, 1300) {
            bits.push(true);
        } else if near(s, 425) {
            bits.push(false);
        } else {
            break;
        }
        i += 2;
    }
    let bytes: Vec<u8> = bits.chunks_exact(8).map(|b| b.iter().enumerate().fold(0u8, |v, (k, &on)| v | (on as u8) << k)).collect();
    (bytes.len() >= 2).then_some(bytes)
}

/// One byte field: `(bytes[byte] >> shift) & mask`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    pub byte: usize,
    pub shift: u8,
    pub mask: u8,
}

impl Field {
    fn get(&self, b: &[u8]) -> Option<u8> {
        b.get(self.byte).map(|v| (v >> self.shift) & self.mask)
    }
}

/// How one maker's air conditioner frame is laid out (a row of `assets/data/ir-ac.tsv`): its
/// length and first bytes, its checksum, and where power, mode, temperature and fan are.
#[derive(Clone, Debug, PartialEq)]
pub struct AcLayout {
    pub name: String,
    pub len: usize,
    pub sig: Vec<u8>,
    /// Sum of bytes `from..=to` (wrapping) stored at `at`.
    pub sum: Option<(usize, usize, usize)>,
    pub power: Option<Field>,
    pub mode: Option<(Field, Vec<(u8, String)>)>,
    pub temp: Option<(Field, i32)>,
    pub fan: Option<Field>,
}

fn hexbyte(t: &str) -> Option<u8> {
    u8::from_str_radix(t.trim_start_matches(['&', '>']).trim_start_matches("0x"), 16).ok()
}

/// "6 >>3 &07" (byte, shift, mask; shift and mask may be left out).
fn field(t: &str) -> Option<(Field, Vec<&str>)> {
    let mut it = t.split_whitespace();
    let byte = it.next()?.parse().ok()?;
    let (mut shift, mut mask) = (0u8, 0xFFu8);
    let mut rest = Vec::new();
    for w in it {
        if let Some(v) = w.strip_prefix(">>") {
            shift = v.parse().ok()?;
        } else if w.starts_with('&') {
            mask = hexbyte(w)?;
        } else {
            rest.push(w);
        }
    }
    Some((Field { byte, shift, mask }, rest))
}

/// The layouts' text: name, length, first bytes, checksum, power, mode, temperature, fan
/// (tab separated, "-" for a field not known). See `assets/data/ir-ac.tsv`.
pub fn parse_ac(text: &str) -> Vec<AcLayout> {
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').map(str::trim).collect();
            if f.len() < 8 {
                return None;
            }
            fn opt(t: &str) -> Option<&str> {
                (t != "-").then_some(t)
            }
            let sig = (0..f[2].len() / 2).map(|i| u8::from_str_radix(&f[2][i * 2..i * 2 + 2], 16).ok()).collect::<Option<Vec<u8>>>()?;
            let sum = opt(f[3]).and_then(|t| {
                // "sum 0-16 17"
                let w: Vec<&str> = t.split_whitespace().collect();
                let (a, b) = w.get(1)?.split_once('-')?;
                Some((a.parse().ok()?, b.parse().ok()?, w.get(2)?.parse().ok()?))
            });
            let mode = opt(f[5]).and_then(|t| {
                let (fl, rest) = field(t)?;
                let names = rest.join(" ").split(',').filter_map(|kv| kv.split_once('=').and_then(|(k, v)| Some((k.trim().parse().ok()?, v.trim().to_string())))).collect();
                Some((fl, names))
            });
            let temp = opt(f[6]).and_then(|t| {
                let (fl, rest) = field(t)?;
                Some((fl, rest.first().and_then(|o| o.trim_start_matches('+').parse().ok()).unwrap_or(0)))
            });
            Some(AcLayout {
                name: f[0].to_string(),
                len: f[1].parse().ok()?,
                sig,
                sum,
                power: opt(f[4]).and_then(|t| field(t).map(|x| x.0)),
                mode,
                temp,
                fan: opt(f[7]).and_then(|t| field(t).map(|x| x.0)),
            })
        })
        .collect()
}

impl AcLayout {
    /// What the frame says, when it is this maker's (length, first bytes and checksum right).
    pub fn describe(&self, b: &[u8]) -> Option<String> {
        if b.len() != self.len || !b.starts_with(&self.sig) {
            return None;
        }
        if let Some((from, to, at)) = self.sum {
            if b.get(from..=to)?.iter().fold(0u8, |s, x| s.wrapping_add(*x)) != *b.get(at)? {
                return None;
            }
        }
        let tr = |s: &str| crate::launcher::i18n::tr_s(s);
        let mut parts = vec![self.name.clone()];
        if let Some(v) = self.power.and_then(|f| f.get(b)) {
            parts.push(tr(if v != 0 { "on" } else { "off" }));
        }
        if let Some((f, names)) = &self.mode {
            if let Some(v) = f.get(b) {
                parts.push(names.iter().find(|(k, _)| *k == v).map_or_else(|| format!("mode {v}"), |(_, n)| tr(n)));
            }
        }
        if let Some((f, off)) = self.temp {
            if let Some(v) = f.get(b) {
                parts.push(format!("{}°C", v as i32 + off));
            }
        }
        if let Some(v) = self.fan.and_then(|f| f.get(b)) {
            parts.push(if v == 0 { tr("fan auto") } else { format!("{} {v}", tr("fan")) });
        }
        Some(parts.join("  "))
    }
}

/// What an air conditioner's frame says, by the first layout that takes it.
pub fn describe_ac(b: &[u8]) -> Option<String> {
    tables().ac.iter().find_map(|l| l.describe(b))
}

/// A long frame no short protocol reads: what it says (a known air conditioner), or its bytes.
pub fn describe_long(e: &[u32]) -> Option<String> {
    let b = aeha_bytes(e)?;
    if let Some(t) = describe_ac(&b) {
        return Some(t);
    }
    let head: Vec<String> = b.iter().take(6).map(|x| format!("{x:02X}")).collect();
    Some(format!("AEHA  {}B  {}{}", b.len(), head.join(" "), if b.len() > 6 { " ..." } else { "" }))
}

/// The key of a pulse-distance frame for the raw table (`assets/data/irdb-raw.tsv`): the same
/// rule as `pd_key` in `tools/build_irdb.py`, so a frame and an IRDB capture of the same button
/// meet. After the two header edges, (mark, space) pairs up to the first long space or the end;
/// the marks all alike; a space longer than halfway between the shortest and the longest is a 1;
/// bits least significant first. "<bits>:<hex bytes>".
pub fn pd_key(e: &[u32]) -> Option<String> {
    if e.len() < 2 + 16 * 2 {
        return None;
    }
    let mut pairs = Vec::new();
    let mut i = 2;
    while i + 1 < e.len() {
        let (m, s) = (e[i], e[i + 1]);
        if s > 5000 {
            break;
        }
        pairs.push((m, s));
        i += 2;
    }
    if pairs.len() < 16 {
        return None;
    }
    let (mmin, mmax) = pairs.iter().fold((u32::MAX, 0), |(a, b), &(m, _)| (a.min(m), b.max(m)));
    if mmax as u64 * 10 > mmin as u64 * 18 {
        return None;
    }
    let (lo, hi) = pairs.iter().fold((u32::MAX, 0), |(a, b), &(_, s)| (a.min(s), b.max(s)));
    if (hi as u64) * 10 < (lo as u64) * 18 {
        return None;
    }
    let thr = (lo + hi) / 2;
    let bits: Vec<bool> = pairs.iter().map(|&(_, s)| s > thr).collect();
    let hex: String = bits.chunks(8).map(|b| format!("{:02X}", b.iter().enumerate().fold(0u8, |v, (k, &on)| v | (on as u8) << k))).collect();
    Some(format!("{}:{hex}", bits.len()))
}

pub fn parse_raw_table(text: &str) -> HashMap<String, IrName> {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.len() >= 4).then(|| (f[0].to_string(), IrName { button: f[1].to_string(), remotes: f[2].to_string(), files: f[3].parse().unwrap_or(1) }))
        })
        .collect()
}

/// The button of a frame no protocol decoder reads, if IRDB has a capture of it.
pub fn raw_name(e: &[u32]) -> Option<IrName> {
    tables().raw.get(&pd_key(e)?).cloned()
}

/// A repeat code (the button is still held): NEC's 9000 / 2250 µs and Samsung's 4500 / 4500 µs
/// marks with no data.
pub fn is_repeat(e: &[u32]) -> bool {
    e.len() <= 4 && e.len() >= 3 && ((near(e[0], 9000) && near(e[1], 2250)) || (near(e[0], 4500) && near(e[1], 4500)))
}

/// One button of the IR table.
#[derive(Clone, Debug, PartialEq)]
pub struct IrName {
    pub button: String,
    /// Up to three remotes that send it ("LG TV; Vizio TV").
    pub remotes: String,
    /// How many remote files of IRDB have it.
    pub files: u32,
}

type Table = HashMap<(String, u32, u32), IrName>;

/// Read the table's text (comment lines start with #).
pub fn parse_table(text: &str) -> Table {
    let mut t = HashMap::new();
    for l in text.lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 6 {
            continue;
        }
        let (Ok(a), Ok(c)) = (u32::from_str_radix(f[1], 16), u32::from_str_radix(f[2], 16)) else { continue };
        t.insert((f[0].to_string(), a, c), IrName { button: f[3].to_string(), remotes: f[4].to_string(), files: f[5].parse().unwrap_or(1) });
    }
    t
}

/// The three tables. Each is read from the user's copy (`~/.local/share/harbour/ir/`, put there by
/// "Update the IR tables") when there is one, else from the built-in `assets/data/`.
pub struct Tables {
    pub codes: Table,
    pub raw: HashMap<String, IrName>,
    pub ac: Vec<AcLayout>,
}

/// The files of the IR tables, as the repository and the user's folder name them.
pub const FILES: [&str; 3] = ["irdb.tsv", "irdb-raw.tsv", "ir-ac.tsv"];

/// Where the updated tables go (`HARBOUR_IR_DIR` overrides; tests use their own folder).
pub fn user_dir() -> PathBuf {
    match std::env::var_os("HARBOUR_IR_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".local/share/harbour/ir"),
    }
}

/// A table's text: the user's copy first, else the built-in one.
fn read_table(name: &str) -> String {
    read_table_in(&user_dir(), name)
}

fn read_table_in(dir: &std::path::Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name))
        .ok()
        .filter(|t| t.starts_with('#'))
        .or_else(|| std::fs::read_to_string(PathBuf::from("assets/data").join(name)).ok())
        .unwrap_or_default()
}

static TABLES: RwLock<Option<Arc<Tables>>> = RwLock::new(None);

/// The tables, read on first use (and again after [`reload`]).
pub fn tables() -> Arc<Tables> {
    if let Some(t) = TABLES.read().ok().and_then(|g| g.clone()) {
        return t;
    }
    let t = Arc::new(Tables { codes: parse_table(&read_table(FILES[0])), raw: parse_raw_table(&read_table(FILES[1])), ac: parse_ac(&read_table(FILES[2])) });
    if let Ok(mut g) = TABLES.write() {
        *g = Some(t.clone());
    }
    t
}

/// Forget the tables read so far (new ones arrived); the next use reads them again.
pub fn reload() {
    if let Ok(mut g) = TABLES.write() {
        *g = None;
    }
}

/// The button a code stands for, if the table knows it.
pub fn name(code: &IrCode) -> Option<IrName> {
    tables().codes.get(&(code.proto.to_string(), code.addr, code.cmd)).cloned()
}

/// The address of a table in Harbour's repository (the same files as `assets/data/`).
pub fn table_url(name: &str) -> String {
    format!("https://raw.githubusercontent.com/{}/main/assets/data/{name}", crate::launcher::update::REPO)
}

/// The user has tables of their own (an update was done): "back to the built-in tables" can
/// remove them.
pub fn has_user_tables() -> bool {
    FILES.iter().any(|f| user_dir().join(f).exists())
}

/// Download the three tables (the user asked: the menu's "Update the IR tables"), check each,
/// and only then put them in place, all or none. What it got, or why not.
pub fn update_tables() -> Result<String, String> {
    use std::process::{Command, Stdio};
    let dir = user_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut got = Vec::new();
    for name in FILES {
        let tmp = dir.join(format!("{name}.part"));
        let ok = Command::new("curl")
            .args(["--fail", "--silent", "--show-error", "--location", "--max-time", "60", "--connect-timeout", "8", "--max-redirs", "3", "--max-filesize", "16000000", "--proto", "=https", "--proto-redir", "=https", "--user-agent", "HarbourShell", "--output"])
            .arg(&tmp)
            .arg("--")
            .arg(table_url(name))
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("curl: {e}"))?
            .success();
        let text = std::fs::read_to_string(&tmp).unwrap_or_default();
        if !ok || !table_ok(name, &text) {
            for n in FILES {
                let _ = std::fs::remove_file(dir.join(format!("{n}.part")));
            }
            return Err(format!("{name}: not downloaded"));
        }
        got.push((name, tmp, text.lines().filter(|l| !l.starts_with('#')).count()));
    }
    for (name, tmp, _) in &got {
        std::fs::rename(tmp, dir.join(name)).map_err(|e| e.to_string())?;
    }
    reload();
    Ok(got.iter().map(|(_, _, n)| n.to_string()).collect::<Vec<_>>().join(" / "))
}

/// Back to the built-in tables: the downloaded ones are removed.
pub fn use_builtin() {
    for f in FILES {
        let _ = std::fs::remove_file(user_dir().join(f));
    }
    reload();
}

/// A downloaded table is one: a comment first line and at least one row of the right shape.
pub fn table_ok(name: &str, text: &str) -> bool {
    text.starts_with('#')
        && match name {
            "irdb.tsv" => !parse_table(text).is_empty(),
            "irdb-raw.tsv" => !parse_raw_table(text).is_empty(),
            "ir-ac.tsv" => !parse_ac(text).is_empty(),
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pd(hdr: (u32, u32), mark: u32, one: u32, bytes: &[u8]) -> Vec<u32> {
        let mut e = vec![hdr.0, hdr.1];
        for b in bytes {
            for i in 0..8 {
                e.push(mark);
                e.push(if b >> i & 1 == 1 { one } else { mark });
            }
        }
        e.push(mark);
        e
    }

    /// Bi-phase edges from half-bit levels (true = mark); the leading space is dropped and runs merged.
    fn from_halves(h: &[bool], unit: u32) -> Vec<u32> {
        let mut e: Vec<u32> = Vec::new();
        let mut last: Option<bool> = None;
        for &l in h.iter().skip_while(|l| !**l) {
            if Some(l) == last {
                *e.last_mut().unwrap() += unit;
            } else {
                e.push(unit);
            }
            last = Some(l);
        }
        if last == Some(false) {
            e.pop();
        }
        e
    }

    fn bits_msb(v: u32, n: usize) -> Vec<bool> {
        (0..n).rev().map(|i| v >> i & 1 == 1).collect()
    }

    #[test]
    fn nec_and_necext() {
        assert_eq!(decode(&pd((9000, 4500), 560, 1690, &[0x04, 0xFB, 0x08, 0xF7])), Some(IrCode { proto: "NEC", addr: 0x04, cmd: 0x08 }));
        assert_eq!(decode(&pd((9000, 4500), 560, 1690, &[0x00, 0xBF, 0x1A, 0xE5])), Some(IrCode { proto: "NECext", addr: 0xBF00, cmd: 0xE51A }));
        assert!(is_repeat(&[9000, 2250, 560]));
    }

    #[test]
    fn samsung32() {
        assert_eq!(decode(&pd((4500, 4500), 560, 1690, &[0x07, 0x07, 0x02, 0xFD])), Some(IrCode { proto: "Samsung32", addr: 7, cmd: 2 }));
    }

    #[test]
    fn kaseikyo_with_its_parity() {
        // Panasonic vendor 0x2002, genre 0 / 0, command 0x3D, id 0.
        let (v0, v1) = (0x02u8, 0x20u8);
        let vp = v0 ^ v1;
        let d2 = (vp & 0x0F) ^ (vp >> 4);
        let cmd: u32 = 0x3D;
        let d3 = ((cmd & 0x0F) << 4) as u8;
        let d4 = (cmd >> 4) as u8;
        let d5 = d2 ^ d3 ^ d4;
        let e = pd((3456, 1728), 432, 1296, &[v0, v1, d2, d3, d4, d5]);
        assert_eq!(decode(&e), Some(IrCode { proto: "Kaseikyo", addr: 0x2002 << 8, cmd: 0x3D }));
        let mut bad = e.clone();
        let n = bad.len();
        bad[n - 2] = if bad[n - 2] == 432 { 1296 } else { 432 }; // the parity's last bit flipped
        assert_eq!(decode(&bad), None);
    }

    #[test]
    fn sirc_lengths() {
        let e = |v: u32, n: usize| {
            let mut e = vec![2400];
            for i in 0..n {
                e.push(600);
                e.push(if v >> i & 1 == 1 { 1200 } else { 600 });
            }
            e
        };
        assert_eq!(decode(&e(0x15 | 1 << 7, 12)), Some(IrCode { proto: "SIRC", addr: 1, cmd: 0x15 }));
        assert_eq!(decode(&e(0x12 | 0x1A << 7, 15)), Some(IrCode { proto: "SIRC15", addr: 0x1A, cmd: 0x12 }));
    }

    #[test]
    fn rc5_and_rc5x() {
        for (field, proto) in [(true, "RC5"), (false, "RC5X")] {
            let mut bits = vec![true, field, false];
            bits.extend(bits_msb(0x05, 5));
            bits.extend(bits_msb(0x0C, 6));
            let h: Vec<bool> = bits.iter().flat_map(|&b| if b { [false, true] } else { [true, false] }).collect();
            assert_eq!(decode(&from_halves(&h, 889)), Some(IrCode { proto, addr: 5, cmd: 0x0C }), "{proto}");
        }
    }

    #[test]
    fn rc6_mode_0() {
        let mut h = vec![];
        let bit = |b: bool| if b { [true, false] } else { [false, true] };
        h.extend(bit(true));
        for _ in 0..3 {
            h.extend(bit(false));
        }
        h.extend([true, true, false, false]); // toggle 1, twice as long
        for b in bits_msb(0x00, 8).into_iter().chain(bits_msb(0x0C, 8)) {
            h.extend(bit(b));
        }
        let mut e = vec![2666, 889];
        e.extend(from_halves(&h, 444));
        assert_eq!(decode(&e), Some(IrCode { proto: "RC6", addr: 0, cmd: 0x0C }));
    }

    #[test]
    fn a_mitsubishi_air_conditioner_frame_is_read() {
        // Recorded from a Kirigamine remote on the device: dry, power on, sent twice.
        let bytes = [0x23u8, 0xCB, 0x26, 0x01, 0x00, 0x20, 0x50, 0x08, 0x42, 0xDA, 0x6A, 0x00, 0x00, 0x00, 0x10, 0x00, 0x18, 0x3B];
        let mut e = vec![3463, 1650];
        for b in bytes {
            for i in 0..8 {
                e.push(498);
                e.push(if b >> i & 1 == 1 { 1207 } else { 352 });
            }
        }
        e.extend([460, 12864, 3435, 1686]); // the gap and the second copy's start
        assert_eq!(aeha_bytes(&e).unwrap(), bytes.to_vec());
        assert_eq!(decode(&e), None, "no short protocol takes it");
        assert_eq!(describe_long(&e).unwrap(), "Mitsubishi AC  on  dry  24°C  fan 2");
        // Power off: byte 5 and the checksum change.
        let mut off = bytes;
        off[5] = 0x00;
        off[17] = 0x1B;
        assert!(describe_ac(&off).unwrap().contains(" off "));
        // A wrong checksum: only the bytes are shown.
        let mut bad = bytes;
        bad[17] ^= 1;
        assert_eq!(describe_ac(&bad), None);
    }

    #[test]
    fn the_raw_key_matches_the_builder_and_finds_an_irdb_capture() {
        // Mitsubishi AC "Off" as Flipper-IRDB (CC0) recorded it (ACs/Mitsubishi/Mitsubishi_MSH-30RV.ir).
        let d = "3520 1642 515 1199 514 1199 514 383 486 383 486 383 486 1199 514 383 486 383 486 1199 513 1199 514 382 487 1199 513 383 486 383 486 1226 486 1226 486 383 486 1226 486 1226 486 383 486 383 486 1226 486 384 510 359 510 1202 510 360 509 360 509 360 509 361 508 361 508 361 508 361 508 361 508 361";
        let e: Vec<u32> = d.split_whitespace().map(|t| t.parse().unwrap()).collect();
        let k = pd_key(&e).unwrap();
        assert!(k.starts_with("34:23CB2601"), "{k}");
        // The shipped table and a frame of it (taken from the table itself, so this checks the lookup).
        let t = parse_raw_table(&std::fs::read_to_string("assets/data/irdb-raw.tsv").unwrap());
        assert!(t.len() > 10_000);
        let (key, name) = t.iter().find(|(_, n)| n.remotes.contains("Mitsubishi AC") && n.button == "Off").unwrap();
        let (bits, hex) = key.split_once(':').unwrap();
        let bits: usize = bits.parse().unwrap();
        let bytes: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
        let mut e = vec![3500, 1700];
        for i in 0..bits {
            e.push(480);
            e.push(if bytes[i / 8] >> (i % 8) & 1 == 1 { 1250 } else { 400 });
        }
        e.push(480);
        assert_eq!(pd_key(&e).as_deref(), Some(key.as_str()));
        assert_eq!(raw_name(&e).map(|n| n.button), Some(name.button.clone()));
    }

    #[test]
    fn every_mitsubishi_ac_capture_of_irdb_reads_with_its_checksum() {
        // Other people's captures (Flipper-IRDB, CC0) check the reader without buying the units.
        let t = parse_raw_table(&std::fs::read_to_string("assets/data/irdb-raw.tsv").unwrap());
        let mut n = 0;
        for (key, name) in t.iter().filter(|(k, _)| k.starts_with("144:23CB2601")) {
            let hex = key.split_once(':').unwrap().1;
            let b: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
            let text = describe_ac(&b).unwrap_or_else(|| panic!("{key} ({})", name.button));
            if name.button == "Off" {
                assert!(text.contains(" off "), "{text}");
            }
            n += 1;
        }
        assert!(n >= 5, "{n}");
    }

    #[test]
    fn a_users_table_comes_first_and_a_bad_download_is_refused() {
        let dir = std::env::temp_dir().join(format!("harbour-ir-tables-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // No copy of the user's: the built-in table.
        assert!(read_table_in(&dir, "ir-ac.tsv").contains("Mitsubishi AC"));
        // The user's copy wins; one that is not a table (an error page) does not.
        std::fs::write(dir.join("ir-ac.tsv"), "# mine\nTest AC\t2\tAA\t-\t1 &01\t-\t-\t-\n").unwrap();
        assert!(read_table_in(&dir, "ir-ac.tsv").contains("Test AC"));
        std::fs::write(dir.join("ir-ac.tsv"), "<html>404</html>").unwrap();
        assert!(read_table_in(&dir, "ir-ac.tsv").contains("Mitsubishi AC"));
        let _ = std::fs::remove_dir_all(dir);
        // What a download must be to be kept.
        assert!(table_ok("ir-ac.tsv", "# x\nTest AC\t2\tAA\t-\t1 &01\t-\t-\t-\n"));
        assert!(!table_ok("ir-ac.tsv", "<html>404</html>"));
        assert!(!table_ok("irdb.tsv", "# empty\n"));
        assert!(!table_ok("other.tsv", "# x\n"));
        assert_eq!(table_url("irdb.tsv"), "https://raw.githubusercontent.com/kurogedelic/HarbourShell/main/assets/data/irdb.tsv");
        // A layout of a made-up maker reads from data alone.
        let l = &parse_ac("Test AC\t3\tAA\tsum 0-1 2\t1 &01\t1 >>1 &03 1=cool,2=heat\t1 >>4 &0F +16\t-\n")[0];
        assert_eq!(l.describe(&[0xAA, 0x53, 0xFD]).as_deref(), Some("Test AC  on  cool  21°C"));
        assert_eq!(l.describe(&[0xAA, 0x53, 0x00]), None, "checksum");
    }

    #[test]
    fn the_table_names_a_code() {
        let t = parse_table("# c\nNEC\t4\t8\tPower\tLG TV; Vizio TV\t69\nbad line\n");
        assert_eq!(t[&("NEC".to_string(), 4, 8)], IrName { button: "Power".into(), remotes: "LG TV; Vizio TV".into(), files: 69 });
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn the_shipped_table_knows_the_common_power_buttons() {
        let t = parse_table(&std::fs::read_to_string("assets/data/irdb.tsv").expect("assets/data/irdb.tsv"));
        assert!(t.len() > 10_000);
        assert_eq!(t[&("NEC".to_string(), 4, 8)].button, "Power");
        assert_eq!(t[&("Samsung32".to_string(), 7, 2)].button, "Power");
    }
}
