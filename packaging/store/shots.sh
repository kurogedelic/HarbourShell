#!/bin/zsh
# The store's screenshots (320 x 170 PNG) from the mock backend: no real network names or
# addresses. Run from the repo root after `cargo build --release --bin harbour-shell`.
BIN=${1:-target/release/harbour-shell}
OUT=packaging/store/screenshots
[[ -x $BIN ]] || { echo "build first: cargo build --release --bin harbour-shell" >&2; exit 2; }
S=$(mktemp -d)
mkdir -p $S/t $S/home/.config/harbour $S/data $OUT
echo '{"harbour_lang":0}' > $S/cfg.json
run() {
  env TZ=UTC HOME=$S/home HARBOUR_FROZEN=1 HARBOUR_HEADLESS=1 HARBOUR_MOCK=1 HARBOUR_NO_EVDEV=1 \
      HARBOUR_SCREEN=320x170 HARBOUR_CONFIG=$S/cfg.json HARBOUR_DATA=$S/data HARBOUR_SHOT_DIR=$S/t \
      HARBOUR_SCRIPT="$1" timeout 90 $BIN >/dev/null 2>&1
}
run "wait:500,shot:1-home"
run "goto:Interceptor,Return,wait:600,Return,wait:400,Right,wait:900,Return,wait:2500,shot:2-lan,wait:300,Down,wait:300,Return,wait:400,shot:3-card"
run "goto:Interceptor,Return,wait:600,2,wait:600,4,wait:1500,shot:4-ir"
run "goto:Devices,Return,wait:600,2,wait:600,Right,wait:1500,shot:5-i2c"
run "goto:Sheet,Return,wait:900,text:12,Return,text:30,Return,text:=A1+A2,Return,wait:300,Up,Up,Up,wait:300,shot:6-sheet"
for f in $S/t/*.bmp(N); do magick $f $OUT/screenshot-${${f:t}%.bmp}.png; done
rm -rf $S
ls $OUT
