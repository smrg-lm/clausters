#!/usr/bin/env bash
# The browser-readiness build gate: everything `clients/web/build.sh` compiles
# for `wasm32-unknown-unknown` must keep compiling, so no later change can
# silently re-couple a crate's agnostic core to native-only machinery
# (sockets, threads, cpal, libfaust, the filesystem, the winit driver). The
# native shells live behind `#[cfg(not(target_arch = "wasm32"))]` or
# native-only features and are not compiled here.
#
# Two parts, both by default:
#
#   * **engine** -- the server crate's `--lib` (the binary is native by
#     definition) in four feature sets: the bare engine core, the SynthDef
#     family, `synth,embed` and the browser build proper
#     (`synth,faust,embed`, what `crates/clausters-web` links: the FaustDef
#     family without libfaust); the three wasm shell crates the web package
#     stages (the engine's, the shared core's and the NRT worker's); and the
#     code editor's application, which its page builds for the browser
#     (`crates/clausters-editor/page`).
#   * **gui** -- the GUI host's `--lib` (the widget tree, layout, protocol
#     dispatch and the platform traits, its native I/O excluded), alone and
#     with the editing applications compiled in, as the page's applications'
#     build has them (`apps`; that build itself, with shared memory, is
#     `clients/web/build.sh`'s, on the pinned nightly).
#
# Usage:
#   check-wasm.sh [engine|gui] [cargo arguments...]
# The cargo arguments are added to every command of the part, which is how
# the host's feature matrix runs the gate on its floor
# (`check-wasm.sh gui --no-default-features`).
#
# One-time setup: `rustup target add wasm32-unknown-unknown`.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"

if ! rustup target list --installed | grep -q '^wasm32-unknown-unknown$'; then
    echo "the wasm32 target is missing; run: rustup target add wasm32-unknown-unknown" >&2
    exit 1
fi

TARGET=wasm32-unknown-unknown
part=all
case "${1:-}" in
    engine | gui)
        part="$1"
        shift
        ;;
esac

if [ "$part" != gui ]; then
    cd "$root"
    cargo check --lib --target "$TARGET" --no-default-features "$@"
    cargo check --lib --target "$TARGET" --no-default-features --features synth "$@"
    cargo check --lib --target "$TARGET" --no-default-features --features synth,embed "$@"
    cargo check --lib --target "$TARGET" --no-default-features --features synth,faust,embed "$@"
    cargo check -p clausters-web --target "$TARGET" "$@"
    cargo check -p clausters-core-web --target "$TARGET" "$@"
    cargo check -p clausters-nrt-web --target "$TARGET" "$@"
    cargo check -p clausters-editor --lib --target "$TARGET" "$@"
fi

if [ "$part" != engine ]; then
    # From the host's own directory, so `--lib` resolves to the host rather
    # than to the workspace's default member, the server.
    cd "$root/crates/clausters-gui"
    cargo build --lib --target "$TARGET" "$@"
    cargo build --lib --target "$TARGET" --features apps "$@"
fi
