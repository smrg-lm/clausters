#!/usr/bin/env bash
# The gates CI applies, one command each, so a commit meets locally the gate
# a workflow applies to it: `.github/workflows/ci.yml`, `release.yml`,
# `audit.yml` and `platforms.yml` call these and write none of their commands out.
#
#   gate.sh lint                 fmt, clippy over the workspace and over the
#                                GUI host by itself, the applications' features
#   gate.sh lint-synth           the same with no libfaust: the server with the
#                                SynthDef family, the crates that need none
#   gate.sh test ROW             the workspace's tests in one configuration:
#                                no-features, synth-only, default or embed
#   gate.sh plugins HOST SERVER  the native plugin tests, HOST the plugin
#                                host's features and SERVER the server's
#                                (clap plugin-clap, vst3 plugin-vst3, ...)
#   gate.sh gui                  the GUI host's tests, with its engraver, and
#                                the code editor's
#   gate.sh workers [TIMES]      the DSP workers on this processor: a parallel
#                                group is the same samples as a sequential one,
#                                optimized and TIMES over (20), and then what
#                                waking them takes, printed and not judged
#
# The wasm gate is `scripts/check-wasm.sh`, the books `scripts/check-docs.sh`
# and the matrix CI does not run `.agents/skills/feature-matrix/check.sh`.
#
# Why the test rows exclude what they exclude: the two wasm crates depend on
# the server with the Faust *family*, which cargo's feature unification turns
# back into `-lfaust` on the host, so a libfaust-free row leaves them out (the
# wasm gate proves them where they run); the GUI host links the application
# engine with `realtime` and `synth`, which unified onto the server would
# test it with features a row exists to leave out, and the code editor links
# the host. Their own tests are `gui`'s.
set -euo pipefail
cd "$(dirname "$0")/.."

no_wasm=(--exclude clausters-web --exclude clausters-nrt-web)
no_host=(--exclude clausters-gui --exclude clausters-editor)

usage() {
    sed -n '5,21p' "$0" >&2
    exit 2
}

[ $# -ge 1 ] || usage
gate="$1"
shift

case "$gate" in
    lint)
        cargo fmt --check --all
        cargo clippy --workspace --all-targets -- -D warnings
        # The host once more by itself: in the run above cargo unifies
        # features across the workspace, and the host must also lint with
        # only the features its own manifest asks of the crates under it.
        cargo clippy -p clausters-gui --all-targets -- -D warnings
        crates/clausters-apps/check-features.sh
        ;;
    lint-synth)
        cargo fmt --check --all
        cargo clippy --workspace --all-targets --no-default-features --features synth \
            "${no_wasm[@]}" --exclude clausters-gui -- -D warnings
        cargo clippy -p clausters-gui --all-targets -- -D warnings
        ;;
    test)
        [ $# -eq 1 ] || usage
        bash third_party/prepare-clap.sh
        case "$1" in
            no-features) cargo test --workspace --no-default-features "${no_wasm[@]}" "${no_host[@]}" ;;
            synth-only) cargo test --workspace --no-default-features --features synth "${no_wasm[@]}" "${no_host[@]}" ;;
            default) cargo test --workspace "${no_host[@]}" ;;
            embed) cargo test --workspace "${no_host[@]}" --features embed ;;
            *) usage ;;
        esac
        ;;
    plugins)
        [ $# -eq 2 ] || usage
        host="$1"
        server="$2"
        bash third_party/prepare-clap.sh
        bash third_party/prepare-vst3-fixture.sh
        cargo fetch --locked --manifest-path crates/clausters-plugin-host/tests/fixtures/vst3/Cargo.toml
        cargo test -p clausters-core --test plugin_shm
        cargo test -p clausters-plugin-host --no-default-features --features "$host"
        cargo build -p clausters-plugin-host --no-default-features --features "$host"
        cargo test --no-default-features --features "$server" \
            --test plugin_events --test plugin_family --test plugin_offline --test plugin_scan \
            --test plugin_state --test plugin_vst3 --test plugin_editor
        cargo test --no-default-features --features "$server" --lib plugin::
        ;;
    gui)
        cargo test -p clausters-gui
        # The host's engraver, the one feature of its own that links a library.
        cargo test -p clausters-gui --features score
        # The code editor links the host, and its default features are the
        # score editor.
        cargo test -p clausters-editor
        ;;
    workers)
        # Optimized, since a processor that orders memory loosely shows a
        # missing order in the code the compiler moved about, and over and
        # over, since it shows it once in a while.
        for ((k = 0; k < ${1:-20}; k++)); do
            cargo test --quiet --release -p clausters --no-default-features \
                --features synth --test parallel
        done
        cargo test --release -p clausters-app-engine --test multitrack_playback \
            in_parallel_measured -- --ignored --nocapture
        cargo test --release -p clausters-app-engine --test multitrack_playback \
            changing_load_measured -- --ignored --nocapture
        ;;
    *) usage ;;
esac
