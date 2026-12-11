//! What this host can really do versus what it must simulate.
//!
//! Apps used to mix `cfg!(not(target_os = "linux"))` and `HARBOUR_MOCK` inconsistently.
//! Prefer these helpers so desktop, mock, and device builds agree.

use std::sync::OnceLock;

/// How a capability is provided on this host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    /// Talk to real hardware / OS services.
    Real,
    /// Believable sample data or a synthetic device (desktop, web, or `HARBOUR_MOCK`).
    Simulated,
    /// Not available on this host.
    Unsupported,
}

/// Snapshot of the process environment and target OS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeCapabilities {
    /// `HARBOUR_MOCK` is on (1/true/yes/on).
    pub mock_env: bool,
    /// Built for Linux (Cardputer / Pi image).
    pub linux: bool,
    /// Emscripten web build.
    pub web: bool,
}

impl RuntimeCapabilities {
    pub fn current() -> Self {
        static C: OnceLock<RuntimeCapabilities> = OnceLock::new();
        *C.get_or_init(|| Self {
            mock_env: env_flag("HARBOUR_MOCK"),
            linux: cfg!(target_os = "linux"),
            web: crate::rt::WEB,
        })
    }

    /// Use simulated camera, ALSA capture, interceptor samples, and the mock system backend.
    pub fn simulate_hardware(&self) -> bool {
        self.mock_env || !self.linux || self.web
    }

    /// Force fixture/sample app content (browser fixtures, radio sample stations, music delays).
    /// Unlike [`Self::simulate_hardware`], a normal macOS desktop can still use the network.
    pub fn force_mock_content(&self) -> bool {
        self.mock_env
    }

    pub fn system_backend(&self) -> Cap {
        if self.simulate_hardware() {
            Cap::Simulated
        } else {
            Cap::Real
        }
    }

    pub fn camera(&self) -> Cap {
        if self.simulate_hardware() {
            Cap::Simulated
        } else {
            Cap::Real
        }
    }

    pub fn audio_capture(&self) -> Cap {
        if self.simulate_hardware() {
            Cap::Simulated
        } else {
            Cap::Real
        }
    }

    /// Short label for About / empty states ("Simulated" on desktop hosts).
    pub fn hardware_label(&self) -> &'static str {
        if self.simulate_hardware() {
            "Simulated"
        } else {
            "Live"
        }
    }
}

fn env_flag(name: &str) -> bool {
    matches!(std::env::var(name).as_deref(), Ok("1" | "true" | "yes" | "on"))
}

/// Convenience: [`RuntimeCapabilities::current`].
pub fn caps() -> RuntimeCapabilities {
    RuntimeCapabilities::current()
}

/// Prefer simulated hardware backends (camera, recorder, interceptor, system Backend).
pub fn simulate_hardware() -> bool {
    caps().simulate_hardware()
}

/// `HARBOUR_MOCK` content fixtures only.
pub fn force_mock_content() -> bool {
    caps().force_mock_content()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_env_forces_hardware_simulation() {
        let c = RuntimeCapabilities { mock_env: true, linux: true, web: false };
        assert!(c.simulate_hardware());
        assert!(c.force_mock_content());
        assert_eq!(c.camera(), Cap::Simulated);
    }

    #[test]
    fn non_linux_simulates_hardware_but_not_content_fixtures() {
        let c = RuntimeCapabilities { mock_env: false, linux: false, web: false };
        assert!(c.simulate_hardware());
        assert!(!c.force_mock_content());
        assert_eq!(c.hardware_label(), "Simulated");
    }

    #[test]
    fn linux_without_mock_is_live() {
        let c = RuntimeCapabilities { mock_env: false, linux: true, web: false };
        assert!(!c.simulate_hardware());
        assert_eq!(c.system_backend(), Cap::Real);
        assert_eq!(c.hardware_label(), "Live");
    }
}
