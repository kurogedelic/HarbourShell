#!/bin/zsh
# feature_gifs.sh: short moving pictures of single features (run from the repo root).
#   tools/feature_gifs.sh [binary] [name ...]   headless, mock backend; writes docs/screenshots/gif/<name>.gif at 2x
# The mock microphone sings up a scale, sliding into each note, so Input and Tuner move by themselves
# (only with a running clock: a frozen one stills the microphone for screenshots). Needs ffmpeg.
BIN=${1:-target/release/harbour-shell}; shift 2>/dev/null
OUT=docs/screenshots/gif
FPS=15
[[ -x $BIN ]] || { echo "build first: cargo build --release --bin harbour-shell" >&2; exit 2; }
mkdir -p $OUT

gif() { # gif <name> <theme> <invert> <script> [live]   live: no frozen clock (key hints need it)
  local N=$1 T=$2 I=$3 KEYS=$4 LIVE=$5 S=/tmp/harbour-fgif
  (( $#WANT )) && (( ! ${WANT[(Ie)$N]} )) && return
  rm -rf $S; mkdir -p $S/data $S/rec $S/home/.config/harbour $S/home/Documents $S/ime
  echo "{\"harbour_lang\":0,\"harbour_theme\":$T,\"harbour_theme_invert\":$I,\"harbour_lock_style\":0}" > $S/cfg.json
  env TZ=UTC HOME=$S/home ${${LIVE:+HARBOUR_LIVE=1}:-HARBOUR_FROZEN=1} HARBOUR_HEADLESS=1 HARBOUR_MOCK=1 HARBOUR_NO_EVDEV=1 \
      HARBOUR_SCREEN=320x170 HARBOUR_CONFIG=$S/cfg.json HARBOUR_DATA=$S/data HARBOUR_ORDER_FILE=$S/order.txt \
      HARBOUR_IME_DIR=$S/ime HARBOUR_REC_DIR=$S/rec HARBOUR_REC_FPS=$FPS HARBOUR_SCRIPT="$KEYS" \
      timeout 120 $BIN >$S/log 2>&1
  grep -E 'unknown key|panick' $S/log | head -3
  ffmpeg -loglevel error -y -f rawvideo -pix_fmt rgb565le -video_size 320x170 -framerate $FPS -i $S/rec/frames.rgb565 \
    -vf "scale=640:340:flags=neighbor,split[a][b];[a]palettegen=max_colors=32:stats_mode=full[p];[b][p]paletteuse=dither=none" \
    -loop 0 $OUT/$N.gif
  ls -la $OUT/$N.gif
  rm -rf $S
}
WANT=($@)

AUDIO="wait:600,goto:Devices,Return,wait:600,4,wait:800,Return,wait:400"
# Tuner: the note, the needle and the strobe band follow the singing voice; K raises A4, A puts it back.
gif tuner 4 0 "$AUDIO,Tab,Tab,wait:7500,K,wait:400,K,wait:400,K,wait:2400,A,wait:2500" live
# Input: level, waveform, then V for the spectrum.
gif input 2 0 "$AUDIO,Tab,wait:3500,V,wait:3500" live
# MIDI Play: Return to play with the keys, a little tune on the letter row, Return again, then K on a row.
gif midi 1 0 "wait:600,goto:MIDI,Return,wait:600,2,wait:800,Return,wait:700,hold:Z:250,hold:X:250,hold:C:250,hold:V:250,hold:B:450,hold:B:450,hold:N:250,hold:N:250,hold:N:250,hold:N:250,hold:B:700,wait:500,Return,wait:500,Down,wait:300,Down,wait:300,K,wait:300,K,wait:300,K,wait:1200"
# Capture: this device's connections, a card for one, then the open ports.
gif capture 3 0 "wait:600,goto:Interceptor,Return,wait:600,4,wait:1500,Return,wait:1200,Down,wait:300,Down,wait:400,Return,wait:2200,Escape,wait:500,Tab,wait:2500"
# Key hints: stop for a moment and the keys slide in; the next key sends them away.
gif keyhints 0 0 "wait:600,goto:Paint,Return,wait:5000,Down,wait:1200,Down,wait:4500" live
