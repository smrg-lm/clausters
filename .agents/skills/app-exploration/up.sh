#!/bin/sh
# up.sh NAME SCENE [HOST]: open a session in the background and wait until it
# answers. SCENE is a function of scenes.py; HOST a build setup.sh made.
HERE="$(cd "$(dirname "$0")" && pwd -P)"
WORK="$(cd "$HERE/../../.." && pwd -P)/target/explore"
[ $# -ge 2 ] || { sed -n '2,3p' "$0"; exit 2; }
[ -e "$WORK/$1" ] && { echo "$1 is taken: give the session another name"; exit 1; }
LOG="$WORK/$1.log"
setsid "$WORK/venv/bin/python" "$HERE/hand.py" serve "$1" "$2" "${3:-host}" > "$LOG" 2>&1 < /dev/null &
P=$!
for _ in $(seq 120); do
  [ -e "$WORK/$1/ready" ] && { cat "$LOG"; exit 0; }
  kill -0 $P 2>/dev/null || break
  sleep 0.25
done
echo "did not start"; tail -8 "$LOG"; exit 1
