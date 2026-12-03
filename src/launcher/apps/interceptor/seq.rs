//! Sending MIDI: Harbour's own ALSA sequencer client ("Harbour", port "Out"). It is connected to
//! the chosen destination (a USB instrument, Midi Through, rtpmidid's network port...) and every
//! message goes to whoever is subscribed, so other programs can listen to Harbour too.
//!
//! Off Linux (and in tests) [`Out`] only remembers what it would have sent.

/// Writable sequencer ports from `aconnect -o`: ("client:port", "client name: port name").
pub fn parse_aconnect_o(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut client: Option<(u32, String)> = None;
    for l in text.lines() {
        if let Some(rest) = l.strip_prefix("client ") {
            let (num, rest) = rest.split_once(':').unwrap_or(("", ""));
            let name = rest.split('\'').nth(1).unwrap_or("").to_string();
            client = num.trim().parse().ok().map(|n| (n, name));
        } else if let Some((c, cname)) = &client {
            let t = l.trim_start();
            let Some((pnum, prest)) = t.split_once(' ') else { continue };
            let Ok(p) = pnum.parse::<u32>() else { continue };
            // The system client and Harbour itself are no destinations.
            if *c == 0 || cname == "Harbour" {
                continue;
            }
            let pname = prest.split('\'').nth(1).unwrap_or("").trim().to_string();
            out.push((format!("{c}:{p}"), if pname.is_empty() || pname == *cname { cname.clone() } else { format!("{cname}: {pname}") }));
        }
    }
    out
}

/// "20:0" -> (20, 0).
pub fn addr(id: &str) -> Option<(i32, i32)> {
    let (c, p) = id.split_once(':')?;
    Some((c.trim().parse().ok()?, p.trim().parse().ok()?))
}

#[cfg(target_os = "linux")]
mod ffi {
    use std::os::raw::{c_char, c_int, c_long, c_uint};

    #[repr(C)]
    pub struct SndSeq {
        _p: [u8; 0],
    }
    #[repr(C)]
    pub struct SndMidiEvent {
        _p: [u8; 0],
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Addr {
        pub client: u8,
        pub port: u8,
    }
    /// `snd_seq_event_t` (28 bytes: the data union is 12, its sysex pointer packed).
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Event {
        pub kind: u8,
        pub flags: u8,
        pub tag: u8,
        pub queue: u8,
        pub time: [u32; 2],
        pub source: Addr,
        pub dest: Addr,
        pub data: [u32; 3],
    }

    pub const OPEN_OUTPUT: c_int = 1;
    pub const CAP_READ: c_uint = 1 << 0;
    pub const CAP_SUBS_READ: c_uint = 1 << 5;
    pub const TYPE_MIDI_GENERIC: c_uint = 1 << 1;
    pub const TYPE_APPLICATION: c_uint = 1 << 20;
    pub const EVENT_NONE: u8 = 255;
    pub const ADDRESS_SUBSCRIBERS: u8 = 254;
    pub const ADDRESS_UNKNOWN: u8 = 253;
    pub const QUEUE_DIRECT: u8 = 253;

    #[link(name = "asound")]
    extern "C" {
        pub fn snd_seq_open(h: *mut *mut SndSeq, name: *const c_char, streams: c_int, mode: c_int) -> c_int;
        pub fn snd_seq_close(h: *mut SndSeq) -> c_int;
        pub fn snd_seq_set_client_name(h: *mut SndSeq, name: *const c_char) -> c_int;
        pub fn snd_seq_create_simple_port(h: *mut SndSeq, name: *const c_char, caps: c_uint, kind: c_uint) -> c_int;
        pub fn snd_seq_connect_to(h: *mut SndSeq, my_port: c_int, client: c_int, port: c_int) -> c_int;
        pub fn snd_seq_disconnect_to(h: *mut SndSeq, my_port: c_int, client: c_int, port: c_int) -> c_int;
        pub fn snd_seq_event_output_direct(h: *mut SndSeq, ev: *mut Event) -> c_int;
        pub fn snd_midi_event_new(bufsize: usize, dev: *mut *mut SndMidiEvent) -> c_int;
        pub fn snd_midi_event_free(dev: *mut SndMidiEvent);
        pub fn snd_midi_event_encode(dev: *mut SndMidiEvent, buf: *const u8, count: c_long, ev: *mut Event) -> c_long;
        pub fn snd_midi_event_reset_encode(dev: *mut SndMidiEvent);
        pub fn snd_strerror(err: c_int) -> *const c_char;
    }

    pub fn err(e: c_int) -> String {
        unsafe {
            let p = snd_strerror(e);
            if p.is_null() {
                format!("ALSA error {e}")
            } else {
                std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
    }
}

/// The sending side. Opened on first use; every message is sent at once.
pub struct Out {
    #[cfg(target_os = "linux")]
    seq: *mut ffi::SndSeq,
    #[cfg(target_os = "linux")]
    enc: *mut ffi::SndMidiEvent,
    #[cfg(target_os = "linux")]
    port: i32,
    /// The destination connected to ("20:0").
    pub dest: Option<String>,
    /// Bytes sent (off Linux: kept for tests), the newest last; at most a few hundred.
    pub sent: Vec<Vec<u8>>,
}

// The handles are only used from the app's thread; the app itself is moved between threads once.
unsafe impl Send for Out {}

impl Out {
    #[cfg(target_os = "linux")]
    pub fn open() -> Result<Out, String> {
        use std::ffi::CString;
        unsafe {
            let mut seq = std::ptr::null_mut();
            let name = CString::new("default").unwrap();
            let r = ffi::snd_seq_open(&mut seq, name.as_ptr(), ffi::OPEN_OUTPUT, 0);
            if r < 0 {
                return Err(ffi::err(r));
            }
            let cname = CString::new("Harbour").unwrap();
            ffi::snd_seq_set_client_name(seq, cname.as_ptr());
            let pname = CString::new("Out").unwrap();
            let port = ffi::snd_seq_create_simple_port(seq, pname.as_ptr(), ffi::CAP_READ | ffi::CAP_SUBS_READ, ffi::TYPE_MIDI_GENERIC | ffi::TYPE_APPLICATION);
            if port < 0 {
                ffi::snd_seq_close(seq);
                return Err(ffi::err(port));
            }
            let mut enc = std::ptr::null_mut();
            // Room for a whole SysEx dump in one event.
            let r = ffi::snd_midi_event_new(65536, &mut enc);
            if r < 0 {
                ffi::snd_seq_close(seq);
                return Err(ffi::err(r));
            }
            Ok(Out { seq, enc, port, dest: None, sent: Vec::new() })
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn open() -> Result<Out, String> {
        Ok(Out { dest: None, sent: Vec::new() })
    }

    /// A stand-in that sends nothing (the mock backend).
    pub fn mock() -> Out {
        #[cfg(target_os = "linux")]
        {
            Out { seq: std::ptr::null_mut(), enc: std::ptr::null_mut(), port: -1, dest: None, sent: Vec::new() }
        }
        #[cfg(not(target_os = "linux"))]
        {
            Out { dest: None, sent: Vec::new() }
        }
    }

    /// Connect to `id` ("20:0") instead of the destination before.
    pub fn connect(&mut self, id: &str) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        if !self.seq.is_null() {
            unsafe {
                if let Some((c, p)) = self.dest.as_deref().and_then(addr) {
                    ffi::snd_seq_disconnect_to(self.seq, self.port, c, p);
                }
                let (c, p) = addr(id).ok_or("not a port")?;
                let r = ffi::snd_seq_connect_to(self.seq, self.port, c, p);
                if r < 0 {
                    self.dest = None;
                    return Err(ffi::err(r));
                }
            }
        }
        self.dest = Some(id.to_string());
        Ok(())
    }

    /// Send one or more complete MIDI messages.
    pub fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.sent.len() >= 256 {
            self.sent.remove(0);
        }
        self.sent.push(bytes.to_vec());
        #[cfg(target_os = "linux")]
        if !self.seq.is_null() {
            unsafe {
                ffi::snd_midi_event_reset_encode(self.enc);
                let mut off = 0usize;
                while off < bytes.len() {
                    let mut ev = ffi::Event { kind: ffi::EVENT_NONE, ..Default::default() };
                    let n = ffi::snd_midi_event_encode(self.enc, bytes[off..].as_ptr(), (bytes.len() - off) as _, &mut ev);
                    if n <= 0 {
                        return Err(if n < 0 { ffi::err(n as i32) } else { "could not encode".into() });
                    }
                    off += n as usize;
                    if ev.kind != ffi::EVENT_NONE {
                        ev.source.port = self.port as u8;
                        ev.dest = ffi::Addr { client: ffi::ADDRESS_SUBSCRIBERS, port: ffi::ADDRESS_UNKNOWN };
                        ev.queue = ffi::QUEUE_DIRECT;
                        let r = ffi::snd_seq_event_output_direct(self.seq, &mut ev);
                        if r < 0 {
                            return Err(ffi::err(r));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        if !self.seq.is_null() {
            unsafe {
                ffi::snd_midi_event_free(self.enc);
                ffi::snd_seq_close(self.seq);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writable_ports_are_listed_without_the_system_and_harbour() {
        let t = "client 0: 'System' [type=kernel]\n    0 'Timer           '\n    1 'Announce        '\nclient 14: 'Midi Through' [type=kernel]\n    0 'Midi Through Port-0'\nclient 20: 'Arturia KeyStep 32' [type=kernel,card=2]\n    0 'Arturia KeyStep 32 MIDI 1'\nclient 128: 'Harbour' [type=user,pid=9]\n    0 'Out             '\nclient 129: 'rtpmidid' [type=user,pid=774]\n    0 'Network Export  '\n";
        let v = parse_aconnect_o(t);
        assert_eq!(v, vec![
            ("14:0".to_string(), "Midi Through: Midi Through Port-0".to_string()),
            ("20:0".to_string(), "Arturia KeyStep 32: Arturia KeyStep 32 MIDI 1".to_string()),
            ("129:0".to_string(), "rtpmidid: Network Export".to_string()),
        ]);
        assert_eq!(addr("20:0"), Some((20, 0)));
        assert_eq!(addr("x"), None);
    }

    #[test]
    fn the_mock_keeps_what_it_sent() {
        let mut o = Out::mock();
        o.connect("20:0").unwrap();
        o.send(&[0x90, 60, 100]).unwrap();
        assert_eq!(o.sent, vec![vec![0x90, 60, 100]]);
        assert_eq!(o.dest.as_deref(), Some("20:0"));
    }
}
