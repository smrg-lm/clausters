#!/bin/sh
# up.sh NAME SCENE [HOST]: open a session in the background and wait until it
# answers. SCENE is a function of scenes.py; HOST a build setup.sh made. The
# scene `page` is the editor as a page in a browser (page.mjs), as
# crates/clausters-editor/page/build.sh left it, and takes no HOST.
# Refused with four sessions open or less than 8 GB of memory free: a session
# holds about half a gigabyte, most of it the graphics card's, which on an
# integrated one is the machine's own.
HERE="$(cd "$(dirname "$0")" && pwd -P)"
WORK="$(cd "$HERE/../../.." && pwd -P)/target/explore"
[ $# -ge 2 ] || { sed -n '2,8p' "$0"; exit 2; }
[ -e "$WORK/$1" ] && { echo "$1 is taken: give the session another name"; exit 1; }
exec 9> "$WORK/up.lock"
flock 9 # one at a time, so two calls do not both take the last place
OPEN=$(pgrep -fc "$HERE/(hand.py serve|page.mjs) ") || true
FREE=$(awk '/^MemAvailable:/ {print int($2 / 1048576)}' /proc/meminfo)
if [ "$OPEN" -ge 4 ] || [ "$FREE" -lt 8 ]; then
  echo "refused: $OPEN sessions open, $FREE GB free. Stop one of yours (do.sh NAME stop), or wait"
  exit 1
fi
# A plugin draws its own window on whatever display it finds: a session has none.
unset DISPLAY WAYLAND_DISPLAY
LOG="$WORK/$1.log"
if [ "$2" = page ]; then set -- "$1" node "$HERE/page.mjs" "$1"
else set -- "$1" "$WORK/venv/bin/python" "$HERE/hand.py" serve "$1" "$2" "${3:-host}"; fi
NAME="$1"; shift
setsid "$@" > "$LOG" 2>&1 < /dev/null 9>&- &
P=$!
for _ in $(seq 120); do
  [ -e "$WORK/$NAME/ready" ] && { cat "$LOG"; exit 0; }
  kill -0 $P 2>/dev/null || break
  sleep 0.25
done
echo "did not start"; tail -8 "$LOG"; exit 1
