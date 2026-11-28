#!/usr/bin/env bash
#
# Reproducible vendored build of verovio for Clausters.
#
# The verovio source is NOT committed (it is heavy and git-ignored under
# third_party/verovio); reproducibility comes from this script plus third_party/
# verovio.pin, which pins the exact commit. One recipe, shared by local
# development and CI, so what we build is deterministic instead of "whatever the
# build host had" -- the same arrangement as build-faust.sh next to it.
#
# One artifact: the shared libverovio.so, its headers and the SMuFL/CSS resource
# data, installed into a prefix -- exactly the arrangement build-faust.sh uses
# for libfaust, down to the default prefix, and consumed the same way
# (clients/python/build_native.py stages the library and its resources into the
# wheel, as it already does for libfaust).
#
# Deliberately *only* the library. verovio also ships a SWIG Python module, and
# building that would mean a second compile of the same sources, a second copy
# in site-packages, and a distribution literally named `verovio` that pip can
# replace with the published one -- whose score editor is dead (see verovio.pin).
# Every consumer goes through this one .so instead: the Python client binds its C
# API (tools/c_wrapper.h) with ctypes, and a wasm build would reuse the same
# surface.
#
# The resource path is baked into the binary at configure time from the prefix,
# so the prefix is self-contained; a copy staged elsewhere is told where its data
# is at runtime.
#
# Usage:
#   third_party/build-verovio.sh [--prefix DIR]
#
# Environment (all optional):
#   VEROVIO_PREFIX          install prefix (default: $HOME/.local); --prefix wins
#   VEROVIO_SRC             source tree (default: third_party/verovio)
#   VEROVIO_BUILD           cmake build dir (default: <src>/build-clausters)
#   VEROVIO_ORIGIN          git remote to fetch from (default: whatever
#                           verovio.pin sets; an env value still wins)
#   VEROVIO_SKIP_FETCH=1    build VEROVIO_SRC as-is, skipping the fetch/checkout
#                           of the pin (for iterating on an existing checkout)
#   VEROVIO_ALLOW_CHECKOUT=1  allow checking out the pinned SHA over an existing,
#                           different HEAD (otherwise a working clone is
#                           protected)
#
# Requirements (system packages): cmake, make, a C++20 compiler. That is the
# whole list -- verovio vendors its dependencies in-tree and has no submodules,
# and nothing here is language-specific, so there is no SWIG and no Python
# development headers to hunt for.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# The pin, the source tree, the importers left out and the fetch, shared with
# the page's build.
# shellcheck source=verovio-source.sh
. "$here/verovio-source.sh"
prefix="${VEROVIO_PREFIX:-$HOME/.local}"

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) prefix="$2"; shift 2 ;;
    --prefix=*) prefix="${1#*=}"; shift ;;
    -h|--help) sed -n '2,46p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

build="${VEROVIO_BUILD:-$src/build-clausters}"

verovio_fetch

# --- The shared library ------------------------------------------------------
# BUILD_AS_LIBRARY switches the cmake project from the command-line tool to a
# shared libverovio.so (it adds tools/c_wrapper.cpp) and turns on the install
# rules for the headers and the pkg-config file. CMAKE_INSTALL_PREFIX has to be
# right at *configure* time, not just at install: the resource directory is
# baked into the binary then (add_compile_definitions RESOURCE_DIR=...), and a
# toolkit that cannot find its SMuFL data engraves nothing.
echo ">> building libverovio from $src"
cmake -S "$src/cmake" -B "$build" \
  -DCMAKE_BUILD_TYPE=Release \
  -DBUILD_AS_LIBRARY=ON \
  -DCMAKE_INSTALL_PREFIX="$prefix" \
  "${vrv_options[@]}"
cmake --build "$build" --parallel "$(nproc)"
echo ">> installing into $prefix"
cmake --install "$build"

echo ">> done. Sanity check:"
ls -l "$prefix/lib/libverovio."*
PKG_CONFIG_PATH="$prefix/lib/pkgconfig" pkg-config --modversion verovio \
  || echo "(pkg-config not available; skipped the version check)"
