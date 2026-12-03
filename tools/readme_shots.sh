#!/bin/zsh
# readme_shots.sh: the pictures at the top of README.md / README.ja.md (run from the repo root).
#   tools/readme_shots.sh [binary]    headless, mock backend, frozen clock; writes docs/screenshots/<name>.png at 2x
# Each picture is shot in its own theme (index into settings::THEMES, then invert 0/1), so the set
# shows them all.
BIN=${1:-target/release/harbour-shell}
OUT=docs/screenshots
[[ -x $BIN ]] || { echo "build first: cargo build --release --bin harbour-shell" >&2; exit 2; }

shot() { # shot <name> <theme> <invert> <script> [lock]
  local N=$1 T=$2 I=$3 SCRIPT=$4 KIND=$5 S=/tmp/harbour-readme
  rm -rf $S; mkdir -p $S/data $S/t $S/home/.config/harbour $S/home/Documents $S/ime
  echo "{\"harbour_lang\":0,\"harbour_theme\":$T,\"harbour_theme_invert\":$I,\"harbour_lock_style\":0}" > $S/cfg.json
  env TZ=UTC HOME=$S/home HARBOUR_FROZEN=1 HARBOUR_HEADLESS=1 HARBOUR_MOCK=1 HARBOUR_NO_EVDEV=1 \
      HARBOUR_SCREEN=320x170 HARBOUR_CONFIG=$S/cfg.json HARBOUR_DATA=$S/data HARBOUR_ORDER_FILE=$S/order.txt \
      HARBOUR_IME_DIR=$S/ime HARBOUR_SHOT_DIR=$S/t HARBOUR_SCRIPT="$SCRIPT,shot:$N" \
      ${KIND:+HARBOUR_START_LOCKED=1} timeout 120 $BIN >$S/log 2>&1
  grep -E 'unknown key|no tile|panick' $S/log | head -3
  [[ -f $S/t/$N.bmp ]] && magick $S/t/$N.bmp -filter point -resize 200% $OUT/$N.png || echo "no shot: $N" >&2
  rm -rf $S
}

shot home        0 0 "wait:400"
shot settings    1 0 "goto:Settings,Return,wait:1200"
shot radio       2 0 "goto:Radio,Return,wait:1500"
shot infoscope   3 0 "goto:Infoscope,Return,wait:1600"
shot worldclock  0 1 "goto:Clock,Return,wait:1500"
shot lock        1 1 "wait:600" lock
shot audio       4 0 "goto:Devices,Return,wait:600,4,wait:800,Return,wait:300,Down,wait:200,Down,wait:300"
shot camera      3 1 "goto:Camera,Return,wait:2000"
shot interceptor 2 1 "goto:Interceptor,Return,wait:600,Right,Return,wait:1500,Return,wait:300"
shot calculator  4 1 "goto:Calculator,Return,wait:800,text:355/113,Return,wait:300"
