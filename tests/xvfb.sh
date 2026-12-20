#!/bin/sh
# End-to-end test of the real window in a private Xvfb (never the user's
# display): start a skirmish against the computer with the keyboard, let
# the computer deploy, deploy automatically, fire a shell, wait for the
# computer's answer, and keep the last frame as a PNG. The battle is kept
# on exit; the test checks it holds both shots.
#
#   sh tests/xvfb.sh PROGRAM DISPLAY_NUMBER OUT_DIR
set -eu
prog=$1
num=${2:-97}
out=${3:-/tmp/nirutank-xvfb}
mkdir -p "$out"
home=$(mktemp -d)
trap 'kill $xvfb 2>/dev/null || true; rm -rf "$home"' EXIT
Xvfb ":$num" -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &
xvfb=$!
sleep 1
export DISPLAY=":$num" HOME="$home" NIRUTANK_NO_AUDIO=1 NIRUTANK_DEBUG_KEYS=1
unset XDG_CONFIG_HOME XDG_DATA_HOME WAYLAND_DISPLAY
mkdir -p "$home/.config/nirutank"
# The player fires first, so the test knows whose turn it is.
printf 'first = "you"\n' > "$home/.config/nirutank/config.toml"
"$prog" --windowed --exit-after 16 --dump-frame "$out/frame.png" &
game=$!
sleep 2
win=$(xdotool search --sync --name NIRUTANK | head -1)
# XTEST input to the focused window (synthetic events are ignored).
xdotool windowfocus --sync "$win" 2>/dev/null || xdotool windowfocus "$win"
key() { for k in "$@"; do xdotool key "$k"; sleep 0.25; done; }
key Return                  # title -> main menu
key Down Return             # skirmish
key Down Down Down Down     # map, board, computer, first shot -> start
key Return
sleep 0.5
key a f                     # deploy automatically, ready
sleep 0.5
key Return                  # fire a shell at the centre
sleep 4                     # the shell lands, the computer answers
xdotool mousemove 300 300
sleep 6
wait $game
test -s "$out/frame.png"
saved="$home/.local/share/nirutank/battle.json"
test -s "$saved" || { echo "xvfb: the battle was not kept" >&2; exit 1; }
shots=$(grep -o '"turn":[0-9]*,"side"' "$saved" | wc -l)
[ "$shots" -ge 2 ] || { echo "xvfb: expected two shots, found $shots" >&2; head -c 2000 "$saved" >&2; exit 1; }
test -s "$home/.config/nirutank/config.toml"
echo "xvfb: ok, $shots shots, frame in $out/frame.png"
