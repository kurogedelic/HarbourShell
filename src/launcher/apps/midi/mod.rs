//! MIDI: the MIDI monitor (Listen) and the ALSA port list (Connect), moved out of Devices. The
//! pages share their workers and parsers with Interceptor, so this app is the same core opened on
//! the MIDI [`Side`](super::interceptor::Side).

use crate::launcher::app::LauncherApp;

use super::interceptor::{make_side, Side};

pub fn make() -> Box<dyn LauncherApp> {
    make_side(Side::Midi)
}
