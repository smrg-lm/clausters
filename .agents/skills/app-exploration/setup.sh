#!/bin/sh
# setup.sh [NAME]: make what the exploration runs on, all of it under the
# git-ignored target/explore/. Run it again after a change: it rebuilds only
# what moved, and copies the host to bin/NAME ("host" unless given), so two
# builds stand side by side under two names.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd -P)"
REPO="$(cd "$HERE/../../.." && pwd -P)"
WORK="$REPO/target/explore"
NAME="${1:-host}"
JOBS="${JOBS:-10}"
mkdir -p "$WORK/bin" "$WORK/made/editors" "$WORK/material/multitrack"
cd "$REPO"

echo "the host"
CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_OPT_LEVEL=2 nice -n 10 cargo build -q -j "$JOBS" \
  -p clausters-gui --features standalone-faust,score,plugin-clap,plugin-vst3 --target-dir "$WORK/build-opt"
cp "$WORK/build-opt/debug/clausters-gui" "$WORK/bin/$NAME"

echo "the library the client binds"
CARGO_INCREMENTAL=0 nice -n 10 cargo build -q -j "$JOBS" \
  -p clausters-ffi --features verovio --target-dir "$WORK/build-ffi"

echo "a sound card that is not there, on a clock, with an input"
cc -shared -fPIC -O2 -o "$WORK/pace.so" "$HERE/pace.c" -lasound -ldl -lm

[ -x "$WORK/venv/bin/python" ] || python3 -m venv "$WORK/venv"
"$WORK/venv/bin/python" -c "import numpy, PIL" 2>/dev/null ||
  "$WORK/venv/bin/python" -m pip install -q numpy pillow

if [ ! -e "$WORK/material/multitrack/edit_multitrack.clmt" ]; then
  echo "a multitrack to work on"
  # from a copy of the example, so what it writes is not the example's own output
  cp clients/python/examples/editors/edit_multitrack.py "$WORK/made/editors/"
  CLAUSTERS_GUI_BIN="$WORK/bin/$NAME" PYTHONPATH=clients/python \
    CLAUSTERS_FFI_LIB="$WORK/build-ffi/debug/libclausters_ffi.so" \
    "$WORK/venv/bin/python" scripts/look.py "$WORK/made/editors/edit_multitrack.py" > /dev/null
  cp "$WORK"/made/out/edit_multitrack*.wav "$WORK/made/out/edit_multitrack.clmt" \
    "$WORK/material/multitrack/"
fi
[ -e "$WORK/material/take.wav" ] || {
  echo "a recording of four minutes"
  PYTHONPATH="$HERE" "$WORK/venv/bin/python" -c \
    "import sys, scenes; scenes._record(sys.argv[1])" "$WORK/material/take.wav"
}
echo "ready: $HERE/up.sh NAME SCENE $NAME"
