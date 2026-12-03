//! "Open Harbour at startup" (Settings > System): which user unit starts at boot, Harbour's or the
//! official launcher's (APPLaunch.service). Both are `pi`'s user units, so no sudo is needed.
//!
//! * The GitHub package ships `harbour-shell.service` (`/usr/lib/systemd/user/`): it is enabled,
//!   the official launcher's unit disabled, as `harbourctl enable` does.
//! * The store package may ship no user unit (the store refuses `usr/lib/systemd/user/`), so
//!   Harbour writes `~/.config/systemd/user/harbour.service` itself, marked as its own, and removes
//!   that file again when the setting is turned off (never a unit it did not write).
//!
//! The official launcher is never removed, only not started at boot; if Harbour keeps failing at
//! boot, the unit starts the official launcher instead (OnFailure=, a start limit).

use std::path::{Path, PathBuf};

/// The line that marks a unit file Harbour wrote (and may remove).
pub const MARK: &str = "# Written by Harbour: Settings > System > Open Harbour at startup.";
pub const OFFICIAL: &str = "APPLaunch.service";
pub const PACKAGED: &str = "harbour-shell.service";
pub const OWN: &str = "harbour.service";

/// The unit Harbour writes for itself: the installed binary, its data folder, the panel.
pub fn unit_text(exe: &Path, root: &Path) -> String {
    format!(
        "[Unit]
Description=Harbour (opens at startup instead of the official launcher)
{MARK}
Conflicts={OFFICIAL}
After=pipewire-pulse.service
OnFailure={OFFICIAL}
StartLimitIntervalSec=30
StartLimitBurst=3

[Service]
Type=simple
WorkingDirectory={root}
Environment=HARBOUR_FB=/dev/fb0
Environment=HARBOUR_ROOT={root}
ExecStart={exe}
TimeoutStopSec=3
Restart=on-failure
RestartSec=1

[Install]
WantedBy=default.target
",
        root = root.display(),
        exe = exe.display()
    )
}

/// Which unit starts Harbour at boot: the packaged one when it is installed, else Harbour's own.
pub fn harbour_unit(packaged_exists: bool) -> &'static str {
    if packaged_exists {
        PACKAGED
    } else {
        OWN
    }
}

/// The `systemctl --user` calls for turning the setting on or off, in order.
pub fn plan(on: bool, unit: &str, wrote_own: bool) -> Vec<Vec<String>> {
    let c = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut v = Vec::new();
    if on {
        if unit == OWN {
            v.push(c(&["daemon-reload"]));
        }
        v.push(c(&["enable", unit]));
        v.push(c(&["disable", OFFICIAL]));
    } else {
        v.push(c(&["enable", OFFICIAL]));
        v.push(c(&["disable", unit]));
        if wrote_own {
            v.push(c(&["daemon-reload"]));
        }
    }
    v
}

/// `~/.config/systemd/user/`.
pub fn user_unit_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("systemd/user"))
}

/// The unit file is Harbour's own (it carries [`MARK`]).
pub fn is_own(text: &str) -> bool {
    text.lines().any(|l| l.trim() == MARK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unit_starts_the_installed_harbour_and_falls_back_to_the_launcher() {
        let t = unit_text(Path::new("/usr/bin/harbour"), Path::new("/usr/share/harbour"));
        assert!(is_own(&t));
        for want in ["ExecStart=/usr/bin/harbour", "Environment=HARBOUR_ROOT=/usr/share/harbour", "WorkingDirectory=/usr/share/harbour", "Conflicts=APPLaunch.service", "OnFailure=APPLaunch.service", "WantedBy=default.target"] {
            assert!(t.contains(want), "{want}");
        }
        assert!(!t.contains("--app"), "at boot it is the launcher, not an app of it");
        assert!(!is_own("[Unit]\nDescription=someone else's\n"));
    }

    #[test]
    fn on_and_off_enable_one_launcher_and_disable_the_other() {
        assert_eq!(harbour_unit(true), PACKAGED);
        assert_eq!(harbour_unit(false), OWN);
        let flat = |v: Vec<Vec<String>>| v.into_iter().map(|c| c.join(" ")).collect::<Vec<_>>();
        assert_eq!(flat(plan(true, PACKAGED, false)), ["enable harbour-shell.service", "disable APPLaunch.service"]);
        assert_eq!(flat(plan(true, OWN, true)), ["daemon-reload", "enable harbour.service", "disable APPLaunch.service"]);
        assert_eq!(flat(plan(false, OWN, true)), ["enable APPLaunch.service", "disable harbour.service", "daemon-reload"]);
        // Off always enables the official launcher first: never a boot with neither.
        assert_eq!(plan(false, PACKAGED, false)[0].join(" "), "enable APPLaunch.service");
    }
}
