//! Capture: what this device itself is talking to. No packets are read: `ss` lists the device's
//! own sockets once a second, and the byte counters of each TCP connection give how busy it is.
//!
//! * Conns: the connections open now (peer, service, program, how much goes each way).
//!   Return opens one; P pings its peer.
//! * Open: the ports this device listens on, and who can reach each (the network, or only itself).

use super::*;
use std::net::Ipv4Addr;

/// One socket from `ss -tunapiH`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Sock {
    pub tcp: bool,
    /// `ESTAB`, `LISTEN`, `UNCONN`, `TIME-WAIT`...
    pub state: String,
    pub local: String,
    pub lport: u16,
    pub peer: String,
    pub pport: u16,
    pub prog: Option<String>,
    pub pid: Option<u32>,
    /// The systemd service the socket belongs to (`ss -e` gives it without root, when the
    /// program itself is another user's and stays hidden).
    pub unit: Option<String>,
    pub sent: Option<u64>,
    pub recv: Option<u64>,
    /// Round trip in ms (TCP).
    pub rtt: Option<f32>,
}

/// "192.168.3.94:22", "[fe80::1%wlan0]:546", "*:111", "0.0.0.0:*" -> (address, port).
fn split_addr(s: &str) -> (String, u16) {
    let (a, p) = s.rsplit_once(':').unwrap_or((s, ""));
    let a = a.trim_start_matches('[').trim_end_matches(']');
    let a = a.split('%').next().unwrap_or(a);
    (a.to_string(), p.parse().unwrap_or(0))
}

impl Sock {
    /// The program, or else the service it runs in.
    pub fn who(&self) -> Option<String> {
        self.prog.clone().or_else(|| self.unit.clone())
    }
}

/// `cgroup:/system.slice/musegadget.service` -> `musegadget`. Sessions, scopes and the user
/// manager itself name no service.
fn unit_of(fields: &[&str]) -> Option<String> {
    let path = fields.iter().find_map(|f| f.strip_prefix("cgroup:"))?;
    let last = path.rsplit('/').next()?;
    let name = last.strip_suffix(".service")?;
    (!name.is_empty() && !name.contains('@')).then(|| name.to_string())
}

/// `users:(("sshd",pid=812,fd=3),...)` -> the first program and its pid.
fn parse_users(s: &str) -> (Option<String>, Option<u32>) {
    let Some(i) = s.find("((\"") else { return (None, None) };
    let rest = &s[i + 3..];
    let name = rest.split('"').next().map(|n| n.to_string());
    let pid = rest.split("pid=").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse().ok());
    (name, pid)
}

fn info_field<T: std::str::FromStr>(line: &str, key: &str) -> Option<T> {
    line.split_whitespace().find_map(|w| w.strip_prefix(key)).and_then(|v| v.split('/').next()).and_then(|v| v.parse().ok())
}

/// The output of `ss -tunapiH`: a line per socket, TCP ones followed by an indented info line.
pub(super) fn parse_ss(text: &str) -> Vec<Sock> {
    let mut out: Vec<Sock> = Vec::new();
    for l in text.lines() {
        if l.starts_with(char::is_whitespace) {
            if let Some(s) = out.last_mut().filter(|s| s.tcp) {
                s.sent = info_field(l, "bytes_sent:").or(s.sent);
                s.recv = info_field(l, "bytes_received:").or(s.recv);
                s.rtt = info_field(l, "rtt:").or(s.rtt);
            }
            continue;
        }
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 6 || !matches!(f[0], "tcp" | "udp") {
            continue;
        }
        let (local, lport) = split_addr(f[4]);
        let (peer, pport) = split_addr(f[5]);
        let (prog, pid) = f.get(6..).map(|r| parse_users(&r.join(" "))).unwrap_or((None, None));
        let unit = unit_of(&f[6.min(f.len())..]);
        out.push(Sock { tcp: f[0] == "tcp", state: f[1].to_string(), local, lport, peer, pport, prog, pid, unit, ..Default::default() });
    }
    out
}

/// A well-known port's name, or the number.
pub(super) fn service(port: u16) -> String {
    let n = match port {
        20 | 21 => "ftp",
        22 => "ssh",
        23 => "telnet",
        25 | 587 => "smtp",
        53 => "dns",
        67 | 68 => "dhcp",
        80 => "http",
        110 => "pop3",
        111 => "rpc",
        123 => "ntp",
        137..=139 => "netbios",
        143 => "imap",
        161 => "snmp",
        443 => "https",
        445 => "smb",
        546 | 547 => "dhcpv6",
        631 => "ipp",
        853 => "dns-tls",
        993 => "imaps",
        995 => "pop3s",
        1883 => "mqtt",
        1900 => "ssdp",
        3478 => "stun",
        5004 | 5005 => "rtp-midi",
        5353 => "mdns",
        5355 => "llmnr",
        5900 => "vnc",
        8080 => "http-alt",
        8883 => "mqtts",
        _ => return port.to_string(),
    };
    n.to_string()
}

/// The service a connection is for: the named port of its two ends (the peer's first: a web
/// page is "https" whatever port this side took), else the peer's port number.
pub(super) fn conn_service(s: &Sock) -> String {
    let named = |p: u16| Some(service(p)).filter(|n| *n != p.to_string());
    named(s.pport).or_else(|| named(s.lport)).unwrap_or_else(|| s.pport.to_string())
}

/// An address masked like MACs are: only the last part stays (`*.*.*.1`, `*:9026`).
/// Addresses of this device itself (any, loopback) are not hidden: they say nothing about the user.
pub(super) fn mask_ip(a: &str, on: bool) -> String {
    if !on || matches!(a, "*" | "0.0.0.0" | "::" | "127.0.0.1" | "::1") {
        return a.to_string();
    }
    if a.contains('.') && !a.contains(':') {
        return format!("*.*.*.{}", a.rsplit('.').next().unwrap_or(""));
    }
    format!("*:{}", a.rsplit(':').next().unwrap_or(""))
}

/// Who can reach a listening address.
pub(super) fn reach(local: &str) -> &'static str {
    match local {
        "*" | "0.0.0.0" | "::" => "network",
        a if a.starts_with("127.") || a == "::1" => "this device",
        a if a.starts_with("fe80:") => "local link",
        _ => "one address",
    }
}

/// States that are a connection being made or in use (not a listener, not one already closing).
fn live(s: &Sock) -> bool {
    matches!(s.state.as_str(), "ESTAB" | "SYN-SENT" | "SYN-RECV" | "FIN-WAIT-1" | "FIN-WAIT-2" | "CLOSE-WAIT" | "LAST-ACK")
}

fn closing(s: &Sock) -> bool {
    matches!(s.state.as_str(), "TIME-WAIT" | "CLOSING")
}

type Key = (bool, String, u16, String, u16);

fn key(s: &Sock) -> Key {
    (s.tcp, s.local.clone(), s.lport, s.peer.clone(), s.pport)
}

/// A connection as the Conns page shows it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Conn {
    pub s: Sock,
    /// Bytes per second in / out since the reading before.
    pub rate_in: f64,
    pub rate_out: f64,
    /// When it was first seen (`now_ms`).
    pub since: u64,
}

impl Conn {
    pub fn new_for(&self, now: u64) -> bool {
        self.since > 0 && now.saturating_sub(self.since) < 5_000
    }
}

/// A listening port as the Open page shows it (IPv4 and IPv6 of the same port are one row).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct OpenPort {
    pub tcp: bool,
    pub port: u16,
    pub reach: &'static str,
    pub local: String,
    pub prog: Option<String>,
}

pub(super) struct CaptureView {
    pub conns: Vec<Conn>,
    pub open: Vec<OpenPort>,
    pub closing: usize,
    /// 0 all, 1 TCP, 2 UDP.
    pub kind: usize,
    pub detail: bool,
    pub err: Option<String>,
    pub loaded: bool,
    seen: HashMap<Key, u64>,
    prev: HashMap<Key, (u64, u64)>,
    prev_ms: u64,
    pub mock_t: Option<Instant>,
}

pub(super) const KINDS: [&str; 3] = ["All", "TCP", "UDP"];

impl CaptureView {
    pub fn new() -> Self {
        CaptureView { conns: Vec::new(), open: Vec::new(), closing: 0, kind: 0, detail: false, err: None, loaded: false, seen: HashMap::new(), prev: HashMap::new(), prev_ms: 0, mock_t: None }
    }

    /// The connections the page lists (the type filter applied), in cursor order.
    pub fn shown(&self) -> Vec<&Conn> {
        self.conns.iter().filter(|c| self.kind == 0 || (self.kind == 1) == c.s.tcp).collect()
    }

    pub fn total_rates(&self) -> (f64, f64) {
        self.conns.iter().fold((0.0, 0.0), |(i, o), c| (i + c.rate_in, o + c.rate_out))
    }

    /// A new reading of every socket at `now` (ms).
    pub fn update(&mut self, socks: Vec<Sock>, now: u64) {
        let dt = now.saturating_sub(self.prev_ms) as f64 / 1000.0;
        let first = !self.loaded;
        self.loaded = true;
        self.err = None;
        self.closing = socks.iter().filter(|s| closing(s)).count();
        let mut seen = HashMap::new();
        let mut prev = HashMap::new();
        let mut conns = Vec::new();
        for s in socks.iter().filter(|s| live(s)) {
            let k = key(s);
            // What was there when the page opened is not "new".
            let since = *self.seen.get(&k).unwrap_or(&if first { 0 } else { now });
            seen.insert(k.clone(), since);
            let (sent, recv) = (s.sent.unwrap_or(0), s.recv.unwrap_or(0));
            let (rate_in, rate_out) = match self.prev.get(&k) {
                Some(&(ps, pr)) if dt > 0.0 => (rate(pr, recv, dt), rate(ps, sent, dt)),
                _ => (0.0, 0.0),
            };
            prev.insert(k, (sent, recv));
            conns.push(Conn { s: s.clone(), rate_in, rate_out, since });
        }
        // Steady order: established first, then by when they appeared.
        conns.sort_by(|a, b| (a.s.state != "ESTAB", a.since, key(&a.s)).cmp(&(b.s.state != "ESTAB", b.since, key(&b.s))));
        self.conns = conns;
        self.seen = seen;
        self.prev = prev;
        self.prev_ms = now;
        let mut open: Vec<OpenPort> = Vec::new();
        for s in socks.iter().filter(|s| s.state == "LISTEN" || (!s.tcp && s.state == "UNCONN")) {
            let r = reach(&s.local);
            if let Some(o) = open.iter_mut().find(|o| o.tcp == s.tcp && o.port == s.lport) {
                // The widest reach of the IPv4 and IPv6 sockets wins.
                if r == "network" {
                    o.reach = r;
                    o.local = s.local.clone();
                }
                if o.prog.is_none() {
                    o.prog = s.who();
                }
                continue;
            }
            open.push(OpenPort { tcp: s.tcp, port: s.lport, reach: r, local: s.local.clone(), prog: s.who() });
        }
        open.sort_by_key(|o| (o.reach != "network", !o.tcp, o.port));
        self.open = open;
    }
}

/// A made-up device for the mock backend and the screenshots; the counters grow with `t` (s).
pub(super) fn mock_ss(t: u64) -> String {
    let b = |base: u64, per: u64| base + per * t;
    format!(
        "tcp ESTAB 0 0 192.168.1.40:22 192.168.1.12:51522 users:((\"sshd\",pid=812,fd=4))\n\tcubic rtt:6.1/2 bytes_sent:{} bytes_received:{}\n\
tcp ESTAB 0 0 192.168.1.40:41960 140.82.112.21:443 users:((\"git\",pid=2201,fd=5))\n\tcubic rtt:31.4/4 bytes_sent:{} bytes_received:{}\n\
tcp ESTAB 0 0 192.168.1.40:52204 151.101.1.140:443 ino:7311 sk:30 cgroup:/system.slice/apt-daily.service <->\n\tcubic rtt:18.0/3 bytes_sent:{} bytes_received:{}\n\
tcp ESTAB 0 0 192.168.1.40:39020 192.168.1.20:1883 users:((\"harbour-shell\",pid=901,fd=21))\n\tcubic rtt:4.2/1 bytes_sent:{} bytes_received:{}\n\
udp ESTAB 0 0 192.168.1.40:68 192.168.1.1:67\n\
tcp SYN-SENT 0 1 192.168.1.40:40112 93.184.215.14:80\n\
tcp TIME-WAIT 0 0 192.168.1.40:44038 1.1.1.1:53\n\
tcp TIME-WAIT 0 0 192.168.1.40:44042 1.1.1.1:53\n\
tcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:((\"sshd\",pid=812,fd=3))\n\
tcp LISTEN 0 128 [::]:22 [::]:* users:((\"sshd\",pid=812,fd=4))\n\
tcp LISTEN 0 4096 0.0.0.0:111 0.0.0.0:* ino:120 sk:2 cgroup:/system.slice/rpcbind.service <->\n\
tcp LISTEN 0 10 127.0.0.1:631 0.0.0.0:*\n\
udp UNCONN 0 0 0.0.0.0:5353 0.0.0.0:* users:((\"avahi-daemon\",pid=420,fd=12))\n\
udp UNCONN 0 0 *:5004 *:* users:((\"rtpmidid\",pid=774,fd=6))\n\
udp UNCONN 0 0 *:5005 *:* users:((\"rtpmidid\",pid=774,fd=7))\n\
udp UNCONN 0 0 [fe80::32cb:b0e8:5420:1ad%wlan0]:546 *:*\n\
udp UNCONN 0 0 127.0.0.1:323 0.0.0.0:*\n",
        b(8_000, 90 + (t % 7) * 40),
        b(3_900, 60),
        b(7_100, 5),
        b(52_000, if t % 4 == 0 { 0 } else { 18_000 }),
        b(900, 0),
        b(1_400_000, 120_000 + (t % 5) * 30_000),
        b(2_000, 30),
        b(1_800, 12),
    )
}

pub(super) fn start_capture(tx: Sender<Ev>) -> Worker {
    let w = Worker::new();
    let stop = w.stop.clone();
    std::thread::spawn(move || {
        while !stop.load(Ordering::SeqCst) {
            let ev = match run_capture("ss", &["-tunapieH"]) {
                Some(t) => Ev::Socks(Ok(parse_ss(&t))),
                None => Ev::Socks(Err("ss is missing (iproute2)".into())),
            };
            if tx.send(ev).is_err() {
                return;
            }
            sleep_unless(&stop, 1000);
        }
    });
    w
}

/// Activity as a 20 x 8 meter: log scale, 100 B/s to 10 MB/s.
fn activity(c: &mut Canvas, ctx: &Ctx, x: i32, y: i32, bps: f64) {
    let f = if bps < 1.0 { 0.0 } else { ((bps.log10() - 2.0) / 5.0).clamp(0.05, 1.0) as f32 };
    draw_meter(c, ctx.tm, Rect::new(x, y + 4, 20, 8), f);
}

impl Interceptor {
    pub(super) fn capture_apply(&mut self, r: Result<Vec<Sock>, String>) {
        match r {
            Ok(socks) => {
                // The cursor stays on the same connection while rows come and go.
                let sel = self.capture.shown().get(self.cur[PAGE_CONNS]).map(|c| key(&c.s));
                let now = self.now_ms();
                self.capture.update(socks, now);
                if let Some(k) = sel {
                    if let Some(i) = self.capture.shown().iter().position(|c| key(&c.s) == k) {
                        self.cur[PAGE_CONNS] = i;
                    } else if self.capture.detail && self.page == PAGE_CONNS {
                        // The one being looked at has closed: back to the list.
                        self.capture.detail = false;
                    }
                }
            }
            Err(e) => self.capture.err = Some(e),
        }
        self.sync_cursor();
    }

    /// The mock backend: a reading a second.
    pub(super) fn capture_tick(&mut self) -> bool {
        if !self.mock || !matches!(self.page, PAGE_CONNS | PAGE_OPEN) || self.group.is_none() {
            return false;
        }
        let t0 = *self.capture.mock_t.get_or_insert_with(Instant::now);
        let secs = t0.elapsed().as_secs();
        if self.capture.loaded && self.capture.prev_ms / 1000 == self.now_ms() / 1000 {
            return false;
        }
        self.capture_apply(Ok(parse_ss(&mock_ss(secs + 1))));
        true
    }

    fn conn_selected(&self) -> Option<Conn> {
        self.capture.shown().get(self.cur[PAGE_CONNS]).map(|c| (*c).clone())
    }

    /// The name the LAN page knows the peer by.
    fn peer_name(&self, ip: &str) -> Option<String> {
        let ip: Ipv4Addr = ip.parse().ok()?;
        self.lan.devices.iter().find(|d| d.ip == Some(ip)).map(|d| d.title())
    }

    /// P: ping the peer of the open connection (Esc comes back here).
    pub(super) fn conn_ping(&mut self) -> bool {
        let Some(c) = self.conn_selected() else { return false };
        if c.s.peer.is_empty() || c.s.peer == "*" {
            return false;
        }
        self.set_page(PAGE_PING);
        self.back_to = Some(PAGE_CONNS);
        self.ping_host(&c.s.peer);
        true
    }

    pub(super) fn capture_key(&mut self, key: Keycode) -> bool {
        let p = self.page;
        match arrow_alias(key) {
            Keycode::T if p == PAGE_CONNS => {
                self.capture.kind = (self.capture.kind + 1) % KINDS.len();
                self.capture.detail = false;
                self.cur[PAGE_CONNS] = 0;
                self.scroll[PAGE_CONNS] = 0;
            }
            Keycode::Return if p == PAGE_CONNS && !self.capture.detail && self.conn_selected().is_some() => self.capture.detail = true,
            Keycode::Escape if p == PAGE_CONNS && self.capture.detail => self.capture.detail = false,
            Keycode::P if p == PAGE_CONNS => return self.conn_ping(),
            _ => return false,
        }
        true
    }

    fn capture_note(&self, c: &mut Canvas, ctx: &Ctx, p: &Pal) -> bool {
        if let Some(e) = &self.capture.err {
            empty_note(c, ctx, p, 1, e, "Install iproute2, then open the page again.");
            return true;
        }
        if !self.capture.loaded {
            empty_note(c, ctx, p, 1, "Looking at the connections...", "");
            return true;
        }
        false
    }

    pub(super) fn draw_conns(&mut self, c: &mut Canvas, ctx: &Ctx, p: &Pal) {
        if self.capture.detail {
            if let Some(cn) = self.conn_selected() {
                return self.draw_conn_detail(c, ctx, p, &cn);
            }
            self.capture.detail = false;
        }
        let shown: Vec<Conn> = self.capture.shown().into_iter().cloned().collect();
        let (rin, rout) = self.capture.total_rates();
        let kind = if self.capture.kind == 0 { String::new() } else { format!("{}  ", KINDS[self.capture.kind]) };
        let mut left = format!("{kind}{}", i18n::tr_s(&format!("{} open", shown.len())));
        if self.capture.closing > 0 {
            left = format!("{left}, {}", i18n::tr_s(&format!("{} closing", self.capture.closing)));
        }
        header_band(c, ctx, p, 0, &left, &format!("RX {}  TX {}", fmt_rate(rin), fmt_rate(rout)));
        if self.capture_note(c, ctx, p) {
            return;
        }
        if shown.is_empty() {
            empty_note(c, ctx, p, 1, "No connections right now.", "They appear here as programs open them.");
            return;
        }
        let vis = (body_rows() - 1) as usize;
        let first = self.scroll[PAGE_CONNS];
        let now = self.now_ms();
        let right_w = 84;
        let svc_w = 44;
        for (i, cn) in shown.iter().enumerate().skip(first).take(vis) {
            let n = (i - first) as i32;
            let row = row_rect(1 + n);
            let (fg, sub) = row_style(c, ctx, p, row, i, i == self.cur[PAGE_CONNS]);
            let svc = conn_service(&cn.s);
            text_data(c, ctx, row.x() + 4, row.y(), svc_w - 6, &svc, sub);
            let mut who = self.peer_name(&cn.s.peer).unwrap_or_else(|| mask_ip(&cn.s.peer, self.mask));
            if cn.s.state != "ESTAB" {
                who = format!("{who}  {}", cn.s.state.to_lowercase());
            }
            if cn.new_for(now) {
                who = format!("+ {who}");
            }
            text_data(c, ctx, row.x() + svc_w, row.y(), list_w() - svc_w - right_w - 8, &who, fg);
            let rx = row.right() - right_w + 4;
            let prog = cn.s.who().unwrap_or_else(|| "-".into());
            text_data(c, ctx, rx, row.y(), right_w - 32, &prog, sub);
            if cn.s.tcp {
                activity(c, ctx, row.right() - 24, row.y(), cn.rate_in + cn.rate_out);
            }
        }
        let rows = shown.len().saturating_sub(first).min(vis);
        vsep_rows(c, p, LIST_X + svc_w - 4, 1, rows);
        vsep_rows(c, p, LIST_X + list_w() - right_w, 1, rows);
        scrollbar(c, ctx, shown.len(), vis, first);
    }

    fn draw_conn_detail(&mut self, c: &mut Canvas, ctx: &Ctx, p: &Pal, cn: &Conn) {
        let s = &cn.s;
        let peer = self.peer_name(&s.peer).map(|n| format!("{n} ({})", mask_ip(&s.peer, self.mask))).unwrap_or_else(|| mask_ip(&s.peer, self.mask));
        header_band(c, ctx, p, 0, &format!("{}  {}", peer, conn_service(s)), if s.tcp { "TCP" } else { "UDP" });
        let opt = |v: Option<u64>| v.map(fmt_bytes).unwrap_or_else(|| "-".into());
        let age = self.now_ms().saturating_sub(cn.since) / 1000;
        let rows: Vec<(&str, String)> = vec![
            ("State", s.state.to_lowercase()),
            ("Program", match (&s.prog, s.pid) {
                (Some(n), Some(pid)) => format!("{n} ({pid})"),
                (Some(n), None) => n.clone(),
                _ => match &s.unit {
                    Some(u) => format!("{u} ({})", i18n::tr_s("service")),
                    None => "- (another user's)".into(),
                },
            }),
            ("Here", format!("{}:{}", mask_ip(&s.local, self.mask), s.lport)),
            ("There", format!("{}:{}", mask_ip(&s.peer, self.mask), s.pport)),
            ("Received", format!("{}  {}", opt(s.recv), fmt_rate(cn.rate_in))),
            ("Sent", format!("{}  {}", opt(s.sent), fmt_rate(cn.rate_out))),
            ("Round trip", s.rtt.map(|r| format!("{r:.1} ms")).unwrap_or_else(|| "-".into())),
            ("Seen for", if cn.since == 0 { format!("{age} s +") } else { format!("{age} s") }),
        ];
        for (i, (k, v)) in rows.iter().enumerate().take(body_rows() as usize - 1) {
            let row = row_rect(1 + i as i32);
            zebra(c, p, row, i);
            ctx.fs.draw_text(c, row.x() + 4, row.y() + 1, &i18n::tr_s(k), p.faint);
            text_data(c, ctx, row.x() + 84, row.y(), list_w() - 92, v, p.ink);
        }
        vsep_rows(c, p, LIST_X + 80, 1, rows.len().min(body_rows() as usize - 1));
    }

    pub(super) fn draw_open(&mut self, c: &mut Canvas, ctx: &Ctx, p: &Pal) {
        let net = self.capture.open.iter().filter(|o| o.reach == "network").count();
        let left = i18n::tr_s(&format!("{} open ports", self.capture.open.len()));
        header_band(c, ctx, p, 0, &left, &i18n::tr_s(&format!("{net} from the network")));
        if self.capture_note(c, ctx, p) {
            return;
        }
        if self.capture.open.is_empty() {
            empty_note(c, ctx, p, 1, "Nothing is listening.", "");
            return;
        }
        let vis = (body_rows() - 1) as usize;
        let first = self.scroll[PAGE_OPEN];
        let open = self.capture.open.clone();
        let (num_w, right_w) = (60, 84);
        for (i, o) in open.iter().enumerate().skip(first).take(vis) {
            let n = (i - first) as i32;
            let row = row_rect(1 + n);
            let (fg, sub) = row_style(c, ctx, p, row, i, i == self.cur[PAGE_OPEN]);
            text_data(c, ctx, row.x() + 4, row.y(), num_w - 8, &format!("{} {}", if o.tcp { "TCP" } else { "UDP" }, o.port), fg);
            let svc = service(o.port);
            let name = if svc == o.port.to_string() { o.prog.clone().unwrap_or_else(|| "-".into()) } else { format!("{svc}  {}", o.prog.clone().unwrap_or_default()) };
            text_data(c, ctx, row.x() + num_w, row.y(), list_w() - num_w - right_w - 8, name.trim(), if o.prog.is_some() || svc != o.port.to_string() { fg } else { sub });
            let r = if o.reach == "one address" { mask_ip(&o.local, self.mask) } else { o.reach.to_string() };
            let col = if o.reach == "network" { fg } else { sub };
            text_row(c, ctx, row.right() - right_w + 4, row.y(), right_w - 8, &r, col);
        }
        let rows = open.len().saturating_sub(first).min(vis);
        vsep_rows(c, p, LIST_X + num_w - 4, 1, rows);
        vsep_rows(c, p, LIST_X + list_w() - right_w, 1, rows);
        scrollbar(c, ctx, open.len(), vis, first);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ss_lines_become_sockets() {
        let t = "tcp ESTAB 0 44 192.168.3.94:22 192.168.3.110:58851 users:((\"sshd\",pid=812,fd=4))\n\t cubic rtt:25.551/26.997 bytes_sent:7969 bytes_acked:7925 bytes_received:3866\nudp UNCONN 0 0 [fe80::32cb:b0e8:5420:1ad%wlan0]:546 *:*\ntcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:*\n";
        let v = parse_ss(t);
        assert_eq!(v.len(), 3);
        assert_eq!((v[0].peer.as_str(), v[0].pport, v[0].lport), ("192.168.3.110", 58851, 22));
        assert_eq!((v[0].prog.as_deref(), v[0].pid), (Some("sshd"), Some(812)));
        assert_eq!((v[0].sent, v[0].recv), (Some(7969), Some(3866)));
        assert!((v[0].rtt.unwrap() - 25.551).abs() < 0.01);
        assert_eq!((v[1].local.as_str(), v[1].lport, v[1].peer.as_str()), ("fe80::32cb:b0e8:5420:1ad", 546, "*"));
        assert!(!v[1].tcp && v[1].sent.is_none());
        assert_eq!(v[2].state, "LISTEN");
        // Another user's program: the service it runs in still says who it is.
        let t = "tcp ESTAB 0 0 [2400::9026]:35540 [2a03:2880::80aa]:443 ino:73191 sk:3001 cgroup:/system.slice/musegadget.service <->\n\tcubic rtt:19.1/4 bytes_sent:10 bytes_received:20\ntcp ESTAB 0 0 10.0.0.2:22 10.0.0.3:5000 users:((\"sshd\",pid=9,fd=3)) uid:0 ino:1 sk:1 cgroup:/user.slice/user-1000.slice/session-3.scope <->\n";
        let v = parse_ss(t);
        assert_eq!((v[0].unit.as_deref(), v[0].who().as_deref(), v[0].recv), (Some("musegadget"), Some("musegadget"), Some(20)));
        assert_eq!((v[1].unit.as_deref(), v[1].who().as_deref()), (None, Some("sshd")));
    }

    #[test]
    fn rates_new_marks_and_open_ports() {
        let mut cv = CaptureView::new();
        cv.update(parse_ss(&mock_ss(1)), 1_000);
        // ESTAB first, SYN-SENT after; listeners and closing ones are not connections.
        assert_eq!(cv.conns.len(), 6);
        assert_eq!(cv.closing, 2);
        assert_eq!(cv.conns.last().unwrap().s.state, "SYN-SENT");
        assert!(cv.conns.iter().all(|c| !c.new_for(1_000)), "what was there at first is not new");
        cv.update(parse_ss(&mock_ss(2)), 2_000);
        let git = cv.conns.iter().find(|c| c.s.prog.as_deref() == Some("git")).unwrap();
        assert_eq!((git.rate_in, git.rate_out), (18_000.0, 5.0));
        // ssh v4 and v6 are one row; 22 is reachable from the network, 631 only here.
        let ssh: Vec<_> = cv.open.iter().filter(|o| o.port == 22).collect();
        assert_eq!(ssh.len(), 1);
        assert_eq!(ssh[0].reach, "network");
        assert_eq!(cv.open.iter().find(|o| o.port == 631).unwrap().reach, "this device");
        assert_eq!(cv.open.iter().find(|o| o.port == 546).unwrap().reach, "local link");
        // A connection that appears later is new for a few seconds.
        let mut t = mock_ss(3);
        t.push_str("tcp ESTAB 0 0 192.168.1.40:50000 8.8.8.8:853\n");
        cv.update(parse_ss(&t), 3_000);
        let dot = cv.conns.iter().find(|c| c.s.pport == 853).unwrap();
        assert!(dot.new_for(3_000) && !dot.new_for(9_000));
        cv.kind = 2;
        assert!(cv.shown().iter().all(|c| !c.s.tcp));
    }

    #[test]
    fn names_and_masks() {
        assert_eq!(service(443), "https");
        assert_eq!(service(40112), "40112");
        assert_eq!(mask_ip("192.168.3.110", true), "*.*.*.110");
        assert_eq!(mask_ip("2a03:2880:f24e:f1:face:b00c:0:80aa", true), "*:80aa");
        assert_eq!(mask_ip("127.0.0.1", true), "127.0.0.1");
        assert_eq!(mask_ip("192.168.3.110", false), "192.168.3.110");
    }
}
