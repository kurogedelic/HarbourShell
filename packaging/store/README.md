# Harbour in the Cardputer Zero App Store

The store edition is the package `harbour`: one app of the official launcher (APPLaunch). The
GitHub package `harbour-shell` stays what it is, a replacement for the launcher with its own
systemd user service. Both can be installed side by side.

| | GitHub (`harbour-shell`) | Store (`harbour`) |
| --- | --- | --- |
| Started by | `harbour-shell.service` (systemd user unit) | APPLaunch, from its icon (`Exec=/usr/bin/harbour --app`) |
| Files | `/usr/share/harbour-shell/`, `/usr/bin/harbourctl`, the unit | `/usr/bin/harbour`, `/usr/share/harbour/`, `/usr/share/APPLaunch/`, `/usr/share/doc/harbour/` |
| Boot picture, `fb_load` drop-in | yes (sudo, once) | no |
| "Switch to the official launcher" | starts `APPLaunch.service` | quits; APPLaunch is waiting underneath |
| A tab that needs a package | the install card (asks for the password) | says which command to run (`sudo apt install i2c-tools`) |

## App mode (`--app`)

`harbour --app` is how the store's `.desktop` starts it. APPLaunch runs an app as the user, in the
home folder, with no special environment, and hands it the panel. So in app mode Harbour

- finds its data folder from the binary (`/usr/bin/harbour` -> `/usr/share/harbour`), see
  `rt::find_root`;
- draws on `/dev/fb0` unless told otherwise (`HARBOUR_FB`, `HARBOUR_HEADLESS`);
- quits instead of starting `APPLaunch.service` (`rt::request_quit`);
- asks for no password: an install request becomes a note of the command.

APPLaunch stops an app when Esc is held for 3 seconds (SIGTERM, then SIGKILL 3 s later). Harbour
leaves its main loop cleanly on SIGTERM.

## Open Harbour at startup

Settings > System > "Open Harbour at startup" works in the store edition too, without a unit in the
package: it writes `~/.config/systemd/user/harbour.service` (marked as Harbour's own; started
without `--app`, as the launcher), enables it and disables `APPLaunch.service`. Turning it off
enables `APPLaunch.service` again, disables the unit and removes that file. The unit falls back to
the official launcher if Harbour fails (`OnFailure=`, a start limit). With the GitHub package
installed, its `harbour-shell.service` is used instead. See `src/system/bootunit.rs`.

## Build and check

```sh
packaging/build_arm64.sh && packaging/make_bundle.sh
packaging/store/build_store_deb.sh            # dist/arm64/harbour_<version>_arm64.deb
python3 -I packaging/store/check_store_deb.py dist/arm64/harbour_*_arm64.deb packaging/store/meta.json
```

`HARBOUR_RELEASE=1` builds the plain version (the tag's), as for the GitHub package.
`HARBOUR_STORE_PKG` changes the package name if `harbour` is taken.

`check_store_deb.py` follows the store's own checks, as read on 2026-12-02
(`CardputerZero/packages`, `.github/scripts/install_path_policy.py`, `store_meta_policy.py`,
`validate-package-pr.sh`):

- `Architecture` arm64 or all; the package name `[a-z0-9][a-z0-9.+-]+`; a real `Maintainer`.
- Files only at `usr/bin/<pkg…>`, `usr/share|usr/lib|opt|var/lib/<pkg…>/…`, `etc/<pkg…>`,
  `usr/share/APPLaunch/…`, `usr/share/doc/…`, or a Debian place under the package's name.
  Not `usr/local`, `bin/`, `lib/`…, not `usr/lib/systemd/user/` (its folder is `systemd`).
- A system unit only as `lib/systemd/system/<pkg…>.service` with a `User=` other than root.
- No setuid / setgid, no device files; maintainer scripts without `rm -r /…`, `curl … | sh`,
  `mkfs`, `/etc/passwd|shadow|sudoers`, `dd of=/dev/…`.
- A `usr/share/APPLaunch/applications/*.desktop` whose `Exec` program and `Icon` are in the
  package, `Exec` under 512 characters without `| & ; < > $` or backquotes.
- 80 MB at most through the web portal.
- `meta.json`: title, summary (80 characters at most), 1-2 categories of the store's list, SPDX
  license, a 4-character share code, the 7 permissions, 1-6 screenshots of 320 × 170 PNG, a square
  icon of 128-512 px.

The GitHub package fails it, as it should (the user unit, `harbourctl`, no `.desktop`).

## Store information

`meta.json`, `harbour_icon.png` (256 px) and `screenshots/` are what goes to the store.

- Permissions: camera (Camera), microphone (Voice Memo), network (LAN, Ping, Wi-Fi, update
  check, IR tables), additional hardware (IR, I2C, GPIO, 1-Wire, Grove). Not: IMU (only listed in
  the device tree), background service (the store edition runs none), external display.
- Screenshots come from the mock backend, so no real network names or addresses show:

  ```sh
  cargo build --release --bin harbour-shell
  packaging/store/shots.sh
  ```

- The icon is a placeholder drawn from the status bar's anchor; replace it with the real one
  (`harbour_icon.png` 256 px for the store, `harbour-launcher-icon.png` ~96 px for APPLaunch).

## Submitting

1. Build, check, and run it on a device from APPLaunch: open, use, quit back to the launcher.
2. Publish with `czdev publish` or on dev.cardputer.cc; it opens a pull request on
   `CardputerZero/packages` with `pool/main/harbour/meta.json`, the icon and the screenshots.
3. The first submission needs a video in the pull request: **filmed with a camera, on the device**,
   showing it start from the launcher, being used, and quitting. Screen or framebuffer recordings
   are refused (several pull requests were closed for it on 2026-11-29 – 12-01).

## Before the first submission

- The title "Harbour", the package `harbour` and the share code `HRBR` were free on 2026-12-02
  (290 packages); look again just before submitting.
- An app that works like a launcher (lists and starts other apps) has no written rule, but the
  store already carries one: Octet Desktop (`octet`, "windows, desktop, apps", published
  2026-11-13). Asking the maintainers first is still polite, not required.
- "IR: update the tables (internet)" downloads data files (not code) from this repository when
  the user picks it. No written rule either; drop it from the store edition if it is a problem.
- Run the store's own scripts (`CardputerZero/packages/.github/scripts/`) on the package once
  before submitting; the rules above were read on 2026-12-02.
