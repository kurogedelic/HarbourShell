#!/bin/zsh
# device_shots.sh: screenshots from a real Cardputer Zero, driven by key scripts.
#
#   tools/device_shots.sh [scenarios.txt] [out-dir]
#
# For each scenario (a line "name<TAB>script" or "name: script"; # starts a comment) it runs the
# installed Harbour on the device with HARBOUR_SCRIPT=<script> (the keys of harbour-shell's
# scripted runs: Return, Down, text:abc, wait:500, goto:App, shot:name ...), on the real panel and
# the real network / hardware, then fetches the shots as PNG and puts a contact sheet next to them.
# The device's harbour-shell service is stopped for the run and always started again.
#
#   HARBOUR_DEVICE   ssh target (default pi@CardputerZero.local)
#   HARBOUR_APP=1    run as the store edition does (--app) instead of as the replacement launcher
#
# The scenarios run with the device's own settings (theme, language): set those on the device.
set -u
SCEN=${1:-tools/device_shots.txt}
OUT=${2:-device-shots}
H=${HARBOUR_DEVICE:-pi@CardputerZero.local}
LOCK=/tmp/harbour-device.lock
[[ -f $SCEN ]] || { echo "no scenarios: $SCEN" >&2; exit 2; }
mkdir $LOCK 2>/dev/null || { echo "the device is busy ($LOCK); remove it if no run is going" >&2; exit 3; }
trap 'rmdir $LOCK 2>/dev/null' EXIT
mkdir -p $OUT
SSH=(ssh -o BatchMode=yes -o ConnectTimeout=8 $H)

# The device side: a small sh script fed on stdin, with the scenarios after it.
REMOTE='
set -u
OUT=/tmp/harbour-device-shots
rm -rf $OUT; mkdir -p $OUT
export PATH=/usr/local/sbin:/usr/sbin:$PATH
systemctl --user stop harbour-shell 2>/dev/null
trap "systemctl --user start harbour-shell" EXIT
cd /usr/share/harbour-shell || exit 1
ARGS=""; [ "${APP:-0}" = 1 ] && ARGS="--app"
while IFS= read -r line; do
  case "$line" in ""|\#*) continue ;; esac
  name=${line%%	*}; script=${line#*	}
  [ "$name" = "$line" ] && { name=${line%%:*}; script=${line#*: }; }
  rm -f ~/.config/harbour/*-place.txt
  HARBOUR_FB=/dev/fb0 HARBOUR_ROOT=/usr/share/harbour-shell HARBOUR_SHOT_DIR=$OUT \
    HARBOUR_SCRIPT="wait:1200,$script,shot:$name" timeout 120 ./bin/harbour-shell $ARGS > $OUT/$name.log 2>&1
  echo "$name: exit $?"
done < /tmp/harbour-device-shots.txt
'
scp -q -o BatchMode=yes $SCEN "$H:/tmp/harbour-device-shots.txt" || { echo "cannot reach $H" >&2; exit 1; }
print -r -- "$REMOTE" | ${SSH[@]} "APP=${HARBOUR_APP:-0} sh -s" 2>&1 | grep -v "valid user\|rptl.io\|^$"
scp -q -o BatchMode=yes "$H:/tmp/harbour-device-shots/*.bmp" $OUT/ 2>/dev/null
scp -q -o BatchMode=yes "$H:/tmp/harbour-device-shots/*.log" $OUT/ 2>/dev/null
for f in $OUT/*.bmp(N); do magick $f ${f%.bmp}.png && rm $f; done
pngs=($OUT/*.png(N))
(( ${#pngs} )) || { echo "no shots came back" >&2; exit 1; }
magick montage ${pngs[@]} -tile 3x -geometry 320x170+3+3 -background '#444' $OUT/contact-sheet.png
echo "${#pngs} shots in $OUT (contact-sheet.png)"
