#!/usr/bin/env bash
# Builds the editor as a page into dist/: the clausters web package it loads
# (the repository's clients/web, whose GUI host draws the applications, the
# audio editor among them), the editor's application compiled for the page
# (the crate's library, for wasm32, with its wasm-bindgen glue in editor/),
# then the page around it (vite.config.ts). The web package is built here so
# the page never serves applications older than its editor; with
# CLAUSTERS_WEB naming a package of its own, that one is served as it is.
#
#   ./build.sh            (release; `debug` for a faster, larger build)
#   npm run serve         -> serves dist/ with the clausters web package
#
#   ./build.sh optimized  -> dist-optimized/, the page to publish
#   npm run serve -- --optimized
#
# The optimized build is the web package's (clients/web/build.sh says what it
# does and what it gives up), applied to the editor's application too, and
# it stages a folder that is the whole site: the page, the web package beside
# it at clausters/ (its package.json and its optimized build as dist/), and a
# `_headers` file that asks a static host for the two headers that make the
# page cross-origin isolated, without which it loads the GUI host that has no
# applications in it.
#
# Needs the wasm32 target and the wasm-bindgen CLI at the workspace's version,
# as the web client's build does (clients/web/build.sh says how).
set -euo pipefail

cd "$(dirname "$0")"
profile="${1:-release}"
bindgen_flags=""
case "$profile" in
    debug) flag=""; out=dist ;;
    release) flag="--release"; out=dist ;;
    optimized)
        flag="--profile optimized"; out=dist-optimized
        bindgen_flags="--remove-name-section --remove-producers-section"
        wasm_opt="${WASM_OPT:-wasm-opt}"
        if ! command -v "$wasm_opt" >/dev/null; then
            echo "the optimized build needs binaryen's wasm-opt (WASM_OPT, or on the PATH):" >&2
            echo "  https://github.com/WebAssembly/binaryen/releases" >&2
            exit 1
        fi
        ;;
    *) echo "usage: ./build.sh [debug|release|optimized]" >&2; exit 1 ;;
esac

web="${CLAUSTERS_WEB:-../../../clients/web}"
web_out=dist
if [ -z "${CLAUSTERS_WEB:-}" ]; then
    (cd "$web" && ./build.sh "$profile")
    [ "$profile" = optimized ] && web_out=dist-optimized
fi
# shellcheck disable=SC2086
(cd ../../.. && cargo build -p clausters-editor --lib --target wasm32-unknown-unknown $flag)
# shellcheck disable=SC2086
wasm-bindgen --target web $bindgen_flags --out-dir editor \
    "../../../target/wasm32-unknown-unknown/$profile/clausters_editor.wasm"
if [ "$profile" = optimized ]; then
    "$wasm_opt" -O3 editor/clausters_editor_bg.wasm -o editor/clausters_editor_bg.wasm
fi
npx vite build --outDir "$out"

if [ "$profile" = optimized ]; then
    mkdir -p "$out/clausters"
    cp "$web/package.json" "$out/clausters/package.json"
    cp -r "$web/$web_out" "$out/clausters/dist"
    printf '/*\n  Cross-Origin-Opener-Policy: same-origin\n  Cross-Origin-Embedder-Policy: require-corp\n' \
        > "$out/_headers"
    echo "site staged: $out/ (the page, clausters/ beside it, _headers)"
fi
