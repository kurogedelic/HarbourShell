#!/bin/sh
# Build the store edition: harbour_<version>_arm64.deb for the Cardputer Zero App Store
# (run packaging/build_arm64.sh and packaging/make_bundle.sh first). See packaging/store/README.md.
#
# It differs from packaging/build_deb.sh (the GitHub package) on purpose:
#   * one app of the official launcher: /usr/bin/harbour started by APPLaunch with --app,
#     not a replacement started by a systemd user unit;
#   * every file under a path the store allows: /usr/bin/<pkg>, /usr/share/<pkg>/,
#     /usr/share/APPLaunch/, /usr/share/doc/<pkg>/;
#   * no systemd unit, no harbourctl, no boot picture, no maintainer scripts.
set -eu
export COPYFILE_DISABLE=1
cd "$(dirname "$0")/../.."
PKG=${HARBOUR_STORE_PKG:-harbour}
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if [ "${HARBOUR_RELEASE:-0}" != 1 ] && [ "$(git describe --exact-match --tags HEAD 2>/dev/null)" != "v$VERSION" ]; then
  VERSION="$VERSION+git$(date -u +%Y%m%d%H%M).$(git rev-parse --short HEAD 2>/dev/null || echo local)"
fi
RELEASE_HIDE=""
case "$VERSION" in *+git*) ;; *) RELEASE_HIDE="${HARBOUR_RELEASE_HIDE-yacht}" ;; esac
BIN=dist/arm64/harbour-shell
[ -x "$BIN" ] || { echo "build the binary first: packaging/build_arm64.sh" >&2; exit 1; }
OUT=dist/arm64/${PKG}_${VERSION}_arm64.deb
tar cf - --exclude=assets/icons-src --exclude=assets/statusbar-src --exclude=.DS_Store --exclude="._*" --exclude="assets/images/icons/Test*.png" "$BIN" dist/arm64/harbour_ime_dict assets apps packaging LICENSE NOTICE THIRD_PARTY.md THIRD_PARTY_LICENSES.md |
docker run -i --rm rust:trixie sh -c '
  set -eu
  mkdir /work && tar xf - -C /work && cd /work
  PKG='"$PKG"'; VERSION='"$VERSION"'
  R=/pkg
  D=$R/usr/share/$PKG
  mkdir -p $R/DEBIAN $R/usr/bin $D/bin $R/usr/share/APPLaunch/applications $R/usr/share/APPLaunch/share/images $R/usr/share/doc/$PKG
  install -m755 dist/arm64/harbour-shell $R/usr/bin/$PKG
  install -m755 dist/arm64/harbour_ime_dict $D/bin/harbour_ime_dict
  install -m755 packaging/ime_install.sh $D/ime_install.sh
  cp -r assets $D/assets
  cp -r apps $D/apps
  for a in '"$RELEASE_HIDE"'; do rm -rf "$D/apps/$a"; done
  sed "s|/usr/bin/harbour |/usr/bin/$PKG |" packaging/store/harbour.desktop > $R/usr/share/APPLaunch/applications/$PKG.desktop
  sed -i "s|share/images/harbour.png|share/images/$PKG.png|" $R/usr/share/APPLaunch/applications/$PKG.desktop
  install -m644 packaging/store/harbour-launcher-icon.png $R/usr/share/APPLaunch/share/images/$PKG.png
  cp LICENSE NOTICE THIRD_PARTY.md THIRD_PARTY_LICENSES.md $R/usr/share/doc/$PKG/
  cat > $R/DEBIAN/control <<CTL
Package: $PKG
Version: $VERSION
Section: utils
Priority: optional
Architecture: arm64
Depends: libsdl2-2.0-0, libsdl2-image-2.0-0
Recommends: network-manager, bluez
Maintainer: kurogedelic
Homepage: https://github.com/kurogedelic/HarbourShell
Description: Harbour: a desktop, apps and tools for the Cardputer Zero
 Started from the official launcher, Harbour opens its own home screen with
 Settings, Files, a Terminal, Text Editor, Sheet, Paint, a sensor log, network
 and device tools (Interceptor, Devices, MIDI). "Switch to the official
 launcher" in its menu goes back to the launcher.
CTL
  dpkg-deb --root-owner-group --build $R /tmp/out.deb >&2
  cat /tmp/out.deb
' > "$OUT.tmp"
mv "$OUT.tmp" "$OUT"
ls -la "$OUT"
