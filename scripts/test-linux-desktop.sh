#!/usr/bin/env bash
# Exercise the actual packaged GUI in an isolated X server with synthetic media.
set -euo pipefail
root=$(realpath "${1:?Pass the unpacked Origin folder}")
out=$(realpath -m "${2:?Pass a fresh output folder}")
mkdir "$out"
cd "$out"
mkdir media config data cache
export XDG_CONFIG_HOME=$out/config XDG_DATA_HOME=$out/data XDG_CACHE_HOME=$out/cache
export ORIGIN_DESKTOP_DB=$out/test.db
export ORIGIN_PACKS_DIR=$out/packs
unset WAYLAND_DISPLAY ORIGIN_MODEL_DIR ORIGIN_CLAP_DIR ORIGIN_LANGUAGE_DIR
ffmpeg -nostdin -v error -f lavfi -i testsrc2=size=640x360:rate=25:duration=45 \
    -c:v libx264 -preset ultrafast -pix_fmt yuv420p media/demo.mp4
ffmpeg -nostdin -v error -f lavfi -i smptebars=size=640x360 -frames:v 1 -threads 1 media/image.png
"$root/origin" --db "$ORIGIN_DESKTOP_DB" index "$out/media"
"$root/origin" --db "$ORIGIN_DESKTOP_DB" posters "$out/media"
export root
timeout 90s xvfb-run -a -s '-screen 0 1440x920x24 -nolisten tcp' dbus-run-session -- bash -eu <<'SESSION'
"$root/Origin" >desktop.log 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
id=$(timeout 15s xdotool search --sync --onlyvisible --pid "$pid" --name "Media search" | head -1)
test -n "$id"
xdotool windowfocus "$id"
capture() {
    sleep 0.6
    import -window "$id" "$1.png"
    tesseract "$1.png" "$1" 2>/dev/null
}
click() { xdotool mousemove --window "$id" "$1" "$2" click 1; }
capture gallery
grep -qi 'All media' gallery.txt
xdotool key ctrl+2
sleep 0.3
xdotool type demo
xdotool key Return
capture filter
grep -qi 'matching' filter.txt
grep -qi 'demo.mp4' filter.txt
click 350 230
sleep 2
click 440 367
capture paused
click 524 367
capture forward
click 356 367
capture backward
xdotool key f
capture fullscreen
grep -qi 'exit fullscreen' fullscreen.txt
xdotool key Escape
sleep 0.4
xdotool key Escape
sleep 0.5
click 183 39
capture light
grep -qi 'matching' light.txt
grep -q light "$XDG_CONFIG_HOME/Origin/appearance.txt"
# Exercise the native setup screen without initiating network requests.
click 82 690
capture models
grep -qi 'Multilingual' models.txt
xdotool key Escape
capture library
grep -qi 'matching' library.txt
# An unavailable search offers the relevant installer, without downloading anything.
xdotool key ctrl+3
sleep 0.4
xdotool key Return
capture soundsetup
grep -qi 'CLAP' soundsetup.txt
xdotool key Escape
capture restored
grep -qi 'demo.mp4' restored.txt
# Change the next import without losing the current results or enabling a missing model.
click 92 760
capture options
grep -qi 'Scan video scenes' options.txt
click 240 192
sleep 0.3
click 578 283
capture audio_setup
grep -qi 'CLAP' audio_setup.txt
xdotool key Escape
capture options_back
grep -qi 'video poster' options_back.txt
xdotool key Escape
capture options_closed
grep -qi 'demo.mp4' options_closed.txt
test ! -d "$ORIGIN_PACKS_DIR"
SESSION
python3 - <<'PY'
from pathlib import Path
import json
import re
import sqlite3


with sqlite3.connect("file:test.db.jobs?mode=ro", uri=True) as queue:
    settings = json.loads(queue.execute("SELECT settings FROM preferences WHERE id=1").fetchone()[0])
    if not settings["quick"] or settings["tracks"]:
        raise SystemExit(f"Unexpected import options: {settings}")


def position(name):
    # The test pattern has no timecode. Read the player clock next to the duration.
    body = Path(name + ".txt").read_text()
    match = re.search(r"00:00:(\d\d)[.,]\d{3}\s*/", body)
    if not match:
        raise SystemExit(f"Cannot read the player clock in {name}: {body}")
    return int(match[1])


a, b, c = map(position, ["paused", "forward", "backward"])
print(f"Paused playback at {a}s, skipped to {b}s, returned to {c}s")
if not (0 < a < 35 and b == a + 10 and a == c):
    raise SystemExit("Unexpected playback positions")
PY
