//! Devices: the device tree and USB, the wired ports (Serial, I2C, GPIO, 1-Wire, Grove) and the
//! sensor log.
//! The pages share their widgets and state with Interceptor (the network / wireless half), so this
//! app is the same core opened on another [`Side`](super::interceptor::Side).

use crate::launcher::app::LauncherApp;

use super::interceptor::{make_side, Side};

pub fn make() -> Box<dyn LauncherApp> {
    make_side(Side::Hardware)
}
