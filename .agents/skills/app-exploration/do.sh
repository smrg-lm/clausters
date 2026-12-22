#!/bin/sh
# do.sh NAME STEP...: take steps in a session up.sh opened; `stop` ends it.
HERE="$(cd "$(dirname "$0")" && pwd -P)"
WORK="$(cd "$HERE/../../.." && pwd -P)/target/explore"
exec "$WORK/venv/bin/python" "$HERE/hand.py" do "$@"
