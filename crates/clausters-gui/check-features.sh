#!/usr/bin/env bash
# The GUI host's feature matrix: fmt + clippy + rustdoc + the wasm gate + the
# suite, over the configurations the features exist to make possible.
#
# It is the sibling of `.agents/skills/feature-matrix/check.sh`, which does the
# same job for the server's def families, and it exists for the same reason: CI
# lints this crate exactly once, with its **default** features, so a break that
# only appears with a feature off passes CI and every local habit alike. That is
# not hypothetical -- `--no-default-features` did not compile at all until the
# commit before this script landed, and nothing had noticed.
#
# What the configurations are chosen to catch:
#
#   * **the floor** (no features) -- the build every optional family is optional
#     against, and the one nothing ever runs by habit;
#   * **one family at a time** -- a module that quietly reaches into another
#     family compiles fine when both are on and only fails alone;
#   * **the wasm gate** under the same, since the browser bundle is where
#     dropping a family is worth real kilobytes;
#   * **rustdoc**, because a doc link whose target is compiled out resolves in
#     one configuration and not the next (name it in backticks across a feature
#     seam, never as a link);
#   * **the suite**, and that one is the difference from the server's matrix:
#     clippy type-checks test code but never runs it, and a family gated out of
#     the *code* while its tests stay in is a test that compiles and fails.
#
# It only ever reads: nothing here writes to your working tree, for the reason
# the server's matrix states -- a gate that edits the thing it is judging cannot
# be trusted to report on it.
#
# Every configuration runs even if an earlier one fails (`scripts/lib/matrix.sh`,
# whose helpers this shares with the server's matrix).
#
# `standalone` links the server crate (and `standalone-faust` needs libfaust at
# build time, like the server matrix's faust rows). `--fast` leaves both out along
# with everything CI already covers, which is the form to run while iterating;
# `--no-ci` leaves out only what CI covers, which is how the server's matrix
# runs this one after running CI's lint gate itself.
#
# Usage:
#   check-features.sh          # everything
#   check-features.sh --no-ci  # skip what CI covers
#   check-features.sh --fast   # skip what CI covers, and the heavy standalone builds
set -uo pipefail

self="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"
cd "$(dirname "$0")"
root="$(cd ../.. && pwd)"
# shellcheck source=../../scripts/lib/matrix.sh
source "$root/scripts/lib/matrix.sh"

ci=1
heavy=1
while [ $# -gt 0 ]; do
    case "$1" in
        --fast)
            ci=0
            heavy=0
            ;;
        --no-ci) ci=0 ;;
        -h | --help)
            sed -n '2,/^set -uo pipefail/{/^set/d;p}' "$self"
            exit 0
            ;;
        *)
            echo "check-features.sh: unknown option '$1' (--fast, --no-ci)" >&2
            exit 2
            ;;
    esac
    shift
done

# --- Covered by CI, run unless --fast or --no-ci ------------------------------

if [ "$ci" = 1 ]; then
    run "fmt" cargo fmt --check
    clippy "clippy: default features" --all-targets
fi

# --- The gap: one configuration per axis the features open -------------------
#
# The floor first: every optional family out, which is what a program linking
# this crate for its controls alone compiles.

clippy "clippy: no features (the floor)" --all-targets --no-default-features
clippy "clippy: midi alone" --all-targets --no-default-features --features midi
clippy "clippy: notation alone" --all-targets --no-default-features --features notation
clippy "clippy: patcher alone" --all-targets --no-default-features --features patcher
# `font-atlas` doubles the text path (a second pipeline, a real face's advances),
# so it is checked both on the floor and over the default set.
clippy "clippy: font-atlas on the floor" \
    --all-targets --no-default-features --features font-atlas
clippy "clippy: default + font-atlas" --all-targets --features font-atlas

if [ "$heavy" = 1 ]; then
    # Links the server crate: the heaviest row here, and the only one whose
    # failure is about a *dependency's* features rather than this crate's.
    clippy "clippy: standalone" --all-targets --features standalone
    clippy "clippy: standalone-faust (needs libfaust)" \
        --all-targets --features standalone-faust
fi

# The drawing base (`clausters-gui-draw`) is built above under each of the
# host's configurations, with the features the host forwards; its own floor and
# its suite there are its own rows, since the host never builds it alone.
clippy "draw: clippy, the floor" -p clausters-gui-draw --all-targets --no-default-features
clippy "draw: clippy, default + probe" -p clausters-gui-draw --all-targets --features probe

# --- The wasm gate, under the same axes --------------------------------------
#
# `scripts/check-wasm.sh gui` proves the agnostic core never re-couples to
# native I/O. Here it runs three times: the default set, the floor (a family
# compiled out must not take the browser build with it) and the profile
# `clients/web/build.sh` actually ships.

run "wasm: default features" "$root/scripts/check-wasm.sh" gui
run "wasm: the floor" "$root/scripts/check-wasm.sh" gui --no-default-features
run "wasm: the browser bundle's profile" "$root/scripts/check-wasm.sh" gui --features font-atlas

# --- rustdoc -----------------------------------------------------------------
#
# `--document-private-items` because that is how this crate's docs are read: it
# is the internal host, most of it private, and its module docs name the private
# function that does the work. Run on the floor too, since a link into a
# compiled-out family is exactly the drift this catches.

run "rustdoc: default features" \
    env RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --document-private-items
run "rustdoc: the floor" \
    env RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --document-private-items \
    --no-default-features
run "rustdoc: the drawing base" \
    env RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --document-private-items \
    -p clausters-gui-draw

# --- The suite ---------------------------------------------------------------
#
# The row clippy cannot stand in for: a test that exercises a family gated out
# of the code compiles and then fails. Two runs answer it -- everything on, and
# everything off -- since a test is gated by the family it exercises and there is
# no third answer in between.

run "test: default features" cargo test --quiet
run "test: the floor" cargo test --quiet --no-default-features
run "test: the drawing base" cargo test --quiet -p clausters-gui-draw
run "test: the drawing base's floor" cargo test --quiet -p clausters-gui-draw --no-default-features

# --- Report ------------------------------------------------------------------

report
