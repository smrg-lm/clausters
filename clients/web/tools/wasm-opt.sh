#!/usr/bin/env bash
# Prints the path of the binaryen `wasm-opt` the optimized builds run
# (`./build.sh optimized` here and in the editor's page), so neither asks
# for an install: WASM_OPT when it is set, else the pinned release below,
# downloaded once into the workspace's target/ and checked against its
# checksum. Binaryen publishes the same release for other systems; on one
# this script does not know, WASM_OPT names a wasm-opt of its own.
set -euo pipefail

if [ -n "${WASM_OPT:-}" ]; then
    echo "$WASM_OPT"
    exit 0
fi

version=version_132
case "$(uname -s)-$(uname -m)" in
    Linux-x86_64)
        platform=x86_64-linux
        sha256=195ddc94f9bc89f45abdabb0b9eea86023d727ba90eac8b35b80f2544fc30572
        ;;
    *)
        echo "no pinned binaryen for $(uname -s)-$(uname -m); set WASM_OPT to a wasm-opt" >&2
        echo "  (https://github.com/WebAssembly/binaryen/releases)" >&2
        exit 1
        ;;
esac

root="$(cd "$(dirname "$0")/../../.." && pwd)/target/binaryen"
bin="$root/binaryen-$version/bin/wasm-opt"
if [ ! -x "$bin" ]; then
    archive="binaryen-$version-$platform.tar.gz"
    mkdir -p "$root"
    echo "fetching binaryen $version (once, into target/binaryen/)" >&2
    curl -sSfL -o "$root/$archive" \
        "https://github.com/WebAssembly/binaryen/releases/download/$version/$archive"
    if ! echo "$sha256  $root/$archive" | sha256sum -c --quiet -; then
        echo "binaryen $version: the download does not match its checksum" >&2
        exit 1
    fi
    tar -xzf "$root/$archive" -C "$root"
fi
echo "$bin"
