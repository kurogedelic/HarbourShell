#!/bin/zsh
# readme_gif.sh: a walk through Devices > Audio (tour.gif), for posts (run from the repo root). The README
# shows the pictures from feature_gifs.sh.
#   tools/readme_gif.sh [binary]    headless, mock backend; records a short walk through Devices and
#                                   writes docs/screenshots/tour.gif at 2x (needs ffmpeg)
BIN=${1:-target/release/harbour-shell}
OUT=docs/screenshots/tour.gif
FPS=15
[[ -x $BIN ]] || { echo "build first: cargo build --release --bin harbour-shell" >&2; exit 2; }
S=/tmp/harbour-gif
rm -rf $S; mkdir -p $S/data $S/rec $S/home/.config/harbour $S/home/Documents $S/ime
echo '{"harbour_lang":0,"harbour_theme":1,"harbour_theme_invert":0,"harbour_lock_style":0}' > $S/cfg.json
# Home -> Devices -> Audio: its tabs on the strip, then into Tone, the waves with K, and back out to Home.
KEYS="wait:900,goto:Devices,wait:700,Return,wait:1100"
KEYS+=",Right,wait:350,Right,wait:350,Right,wait:800,Return,wait:1100"
KEYS+=",Right,wait:700,Right,wait:700,Right,wait:700,Left,wait:300,Left,wait:300,Left,wait:800"
KEYS+=",Return,wait:800,K,wait:700,K,wait:700,K,wait:700,K,wait:1000"
KEYS+=",Escape,wait:700,Escape,wait:700,Escape,wait:800,Escape,wait:900"
env TZ=UTC HOME=$S/home HARBOUR_FROZEN=1 HARBOUR_HEADLESS=1 HARBOUR_MOCK=1 HARBOUR_NO_EVDEV=1 \
    HARBOUR_SCREEN=320x170 HARBOUR_CONFIG=$S/cfg.json HARBOUR_DATA=$S/data HARBOUR_ORDER_FILE=$S/order.txt \
    HARBOUR_IME_DIR=$S/ime HARBOUR_REC_DIR=$S/rec HARBOUR_REC_FPS=$FPS HARBOUR_SCRIPT="$KEYS" \
    timeout 120 $BIN >$S/log 2>&1
grep -E 'unknown key|panick' $S/log | head -3
# A palette made from the frames themselves (few colours: the themes are flat), no dithering.
ffmpeg -loglevel error -y -f rawvideo -pix_fmt rgb565le -video_size 320x170 -framerate $FPS -i $S/rec/frames.rgb565 \
  -vf "scale=640:340:flags=neighbor,split[a][b];[a]palettegen=max_colors=32:stats_mode=full[p];[b][p]paletteuse=dither=none" \
  -loop 0 $OUT
ls -la $OUT
rm -rf $S
