#!/usr/bin/env bash
# Build the clausters web package: compile the three wasm crates (the engine,
# the GUI host, twice, and the shared core's OSC codec), stage their wasm-bindgen bundles
# into dist/, and emit the TypeScript sources next to them -- dist/ is the
# complete, servable package (src/ -> dist/ 1:1; the staged bundles are the
# browser's _bin/_libs).
#
# The glue's .js/.d.ts are also staged into src/ mirror spots (src/core/,
# src/gui-host/, the engine .d.ts) so type-checking and node-from-source
# resolve the same specifiers the emitted modules use.
#
# One-time setup: rustup target add wasm32-unknown-unknown, the nightly the
# applications' host is built with (crates/clausters-gui/wasm-apps-toolchain, with
# rust-src), cargo install wasm-bindgen-cli at Cargo.lock's wasm-bindgen
# version, and clang, which compiles the GUI host's grammars for wasm32
# (third_party/tree-sitter-wasm/cc, named by the repository's
# .cargo/config.toml).
#
# From clients/web/:  ./build.sh   (release; pass `debug` for faster builds).
# Serve and open the demo:  python3 -m http.server  -> /examples/components/demo.html
#
# `./build.sh optimized` is the build that is shipped: the workspace's
# `optimized` profile (link-time optimization over one codegen unit), the
# bundles without their name and producers sections, and every wasm run
# through binaryen's `wasm-opt -O3` (WASM_OPT names it when it is not on the
# PATH). Nothing in it trades speed for size, and what is given up is the
# function names a panic's backtrace and a browser's profiler show. It stages
# into dist-optimized/, a package of its own, so the ordinary dist/ stays.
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

# The CLI must be the same version as the `wasm-bindgen` crate the wasm was
# compiled against: the glue they exchange is a private format, and a mismatch
# surfaces as an opaque "different bindgen format" error at the staging step
# below, long after the build. The workspace's lockfile pins it, for the
# engine, the core codec and the host alike. See BUILD.md.
pinned_wasm_bindgen() {   # $1 = a Cargo.lock
    sed -n '/^name = "wasm-bindgen"$/{n;s/^version = "\(.*\)"$/\1/p;}' "$1"
}
pin=$(pinned_wasm_bindgen ../../Cargo.lock)
if [ -z "$pin" ]; then
    echo "Cargo.lock names no wasm-bindgen; nothing to stage the bundles with." >&2
    exit 1
fi

if ! command -v wasm-bindgen >/dev/null; then
    echo "wasm-bindgen is missing; install it with:" >&2
    echo "  cargo install wasm-bindgen-cli --version $pin" >&2
    exit 1
fi

have=$(wasm-bindgen --version | awk '{print $2}')
if [ "$have" != "$pin" ]; then
    echo "wasm-bindgen $have does not match the lockfiles' $pin;" >&2
    echo "the bundles would not stage. Install the pinned CLI with:" >&2
    echo "  cargo install wasm-bindgen-cli --version $pin" >&2
    exit 1
fi

# The engine, the shared core's JS door and the NRT worker's (workspace
# crates). The last is the decoder alone, for the Worker that reads soundfiles:
# it carries no engine, and a page that never loads one never fetches it.
# shellcheck disable=SC2086
(cd ../.. && cargo build -p clausters-web -p clausters-core-web -p clausters-nrt-web \
    --lib $flag --target wasm32-unknown-unknown)
# The GUI host (crates/clausters-gui). `font-atlas` -- a default
# feature, named here so the bundle does not depend on that -- compiles in the
# glyph rasterizer and the face the host draws with; a page may hand over
# another (`host.font(bytes)`).
# shellcheck disable=SC2086
(cd ../../crates/clausters-gui && cargo build --lib $flag --target wasm32-unknown-unknown \
    --features font-atlas)

# **The applications' build of the same host**: the editing applications
# compiled in, over one shared memory, which a page uses when it is
# cross-origin isolated (src/gui/page.ts). Shared memory in wasm needs the
# standard library rebuilt with atomics (`-Z build-std`), which only a nightly
# does, so this one build is made with the dated nightly pinned in
# crates/clausters-gui/wasm-apps-toolchain, into a target directory of its own; every
# other build stays on stable. The link arguments make the memory shared and
# imported, and export what wasm-bindgen sets each thread's stack and storage
# up with; the last two are the engine's, as `crates/clausters-web/build.rs` asks
# for them: the function table a Faust def's `compute` is appended to.
apps_toolchain=$(tr -d '[:space:]' < ../../crates/clausters-gui/wasm-apps-toolchain)
if ! rustup run "$apps_toolchain" rustc --version >/dev/null 2>&1 \
    || ! rustup component list --toolchain "$apps_toolchain" --installed 2>/dev/null \
        | grep -q '^rust-src'; then
    echo "the applications' host needs $apps_toolchain with rust-src; install it with:" >&2
    echo "  rustup toolchain install $apps_toolchain --profile minimal -c rust-src -t wasm32-unknown-unknown" >&2
    exit 1
fi
apps_flags="-C target-feature=+atomics,+bulk-memory,+mutable-globals"
for arg in --shared-memory --max-memory=4294967296 --import-memory \
    --export=__wasm_init_tls --export=__tls_size --export=__tls_align \
    --export=__tls_base --export=__heap_base --export-table --growable-table; do
    apps_flags="$apps_flags -C link-arg=$arg"
done
# shellcheck disable=SC2086
(cd ../../crates/clausters-gui && RUSTFLAGS="$apps_flags" cargo +"$apps_toolchain" build --lib $flag \
    --target wasm32-unknown-unknown -Z build-std=std,panic_abort \
    --target-dir ../../target/wasm-apps --features font-atlas,apps)

# `--keep-lld-exports` on the two builds with an engine: wasm-bindgen drops the exports the
# linker synthesized, and one of them is `__indirect_function_table` -- the
# table a Faust module's `compute` is appended to, without which a def compiles
# in the page and then has nowhere to be called from. The other bundles have no
# such second module, so they keep the smaller surface.
wasm-bindgen --target web --keep-lld-exports $bindgen_flags --out-dir "$out"/engine \
    "../../target/wasm32-unknown-unknown/$profile/clausters_web.wasm"
wasm-bindgen --target web $bindgen_flags --out-dir "$out"/gui-host \
    "../../target/wasm32-unknown-unknown/$profile/clausters_gui.wasm"
wasm-bindgen --target web --keep-lld-exports $bindgen_flags --out-dir "$out"/gui-host-apps \
    "../../target/wasm-apps/wasm32-unknown-unknown/$profile/clausters_gui.wasm"
wasm-bindgen --target web $bindgen_flags --out-dir "$out"/core \
    "../../target/wasm32-unknown-unknown/$profile/clausters_core_web.wasm"
wasm-bindgen --target web $bindgen_flags --out-dir "$out"/nrt \
    "../../target/wasm32-unknown-unknown/$profile/clausters_nrt_web.wasm"

# The optimized build's last pass, on each bundle wasm-bindgen wrote: binaryen
# reads the features each one was compiled with from its own target_features
# section, the shared memory of the applications' host among them.
if [ "$profile" = optimized ]; then
    for wasm in "$out"/{engine,gui-host,gui-host-apps,core,nrt}/*_bg.wasm; do
        "$wasm_opt" -O3 "$wasm" -o "$wasm"
    done
fi

# The NRT bundle carries the one Faust JSON interpreter, and its calls into the
# Faust C API land in a wasm import module literally named `env`. A bare
# specifier needs an import map and a Worker gets none, so the specifier is
# rewritten and the module it now names is generated from the bundle's own
# declared imports (see tools/gen-faust-env.mjs), bound by faust-shim.js to the
# compiler the page carries.
sed -i 's|from "env"|from "./faust-env.js"|' "$out"/nrt/clausters_nrt_web.js
cp src/engine/faust-shim.js "$out"/nrt/faust-shim.js
node tools/gen-faust-env.mjs "$out"

# The src/ stubs: .d.ts for type-checking everywhere; the core and the engine
# also get the glue .js, because node runs those sources directly (the codec in
# src/base/osc.ts, the offline renderer in src/engine/render.ts) and the tests
# need no build step to reach them. The GUI host needs no .js here: its glue is
# imported dynamically, inside a boot that only ever runs in a browser, and
# there it resolves against dist/.
#
# Every declaration file staged here is versioned, and each goes through
# tools/stage-dts.mjs, which drops the linker's list of raw exports: its order
# changes from one build to the next, and copied as it is, it would leave the
# tree modified after every build with no change to the API.
mkdir -p src/core src/gui-host src/gui-host-apps
cp "$out"/core/clausters_core_web.js src/core/
node tools/stage-dts.mjs "$out"/core/clausters_core_web.d.ts src/core/clausters_core_web.d.ts
node tools/stage-dts.mjs "$out"/gui-host/clausters_gui.d.ts src/gui-host/clausters_gui.d.ts
node tools/stage-dts.mjs "$out"/gui-host-apps/clausters_gui.d.ts src/gui-host-apps/clausters_gui.d.ts
cp "$out"/engine/clausters_web.js src/engine/
node tools/stage-dts.mjs "$out"/engine/clausters_web.d.ts src/engine/clausters_web.d.ts
# The NRT worker's decoder: only the .d.ts, since the glue is imported
# dynamically inside a Worker that only exists in a browser, where it
# resolves against dist/ -- the same rule the GUI host's glue follows.
mkdir -p src/nrt
node tools/stage-dts.mjs "$out"/nrt/clausters_nrt_web.d.ts src/nrt/clausters_nrt_web.d.ts

# The engraver: vendored, not built here. `third_party/build-verovio-wasm.sh`
# compiles the pinned verovio with the Emscripten SDK -- the same sources and
# the same importer options as the native library, so a page and a window
# engrave with one build (docs/decisions.md). It is staged rather than rebuilt
# because the SDK is not part of this toolchain, and it is **off the slim
# runtime**: only `notation` imports it, and only when a page engraves.
if [ -d vendor/verovio ]; then
    mkdir -p "$out"/vendor/verovio
    cp vendor/verovio/verovio.js vendor/verovio/verovio.wasm "$out"/vendor/verovio/
else
    echo "note: vendor/verovio missing -- run third_party/build-verovio-wasm.sh" \
         "if you need the engraver (notation)" >&2
fi

# The Faust compiler: vendored on the same terms and for a sharper reason. A
# def compiled in a tab and the same def compiled in a window must be the same
# DSP, and what decides that is the compiler's version -- so this is the same
# pin the native libfaust is built from, compiled twice
# (`third_party/build-faust-wasm.sh`). It is **off the slim runtime**: only the
# NRT worker imports it, and only when a page compiles a FaustDef, so a page
# that mounts a bundle of SynthDefs downloads none of its 5 MB.
if [ -d vendor/faust ]; then
    mkdir -p "$out"/vendor/faust
    cp vendor/faust/libfaust-wasm.js vendor/faust/libfaust-wasm.wasm \
       vendor/faust/libfaust-wasm.data "$out"/vendor/faust/
    # Which Faust they are, for the page's cache of compiled defs; a vendor
    # directory built before it was written caches nothing.
    if [ -f vendor/faust/version ]; then cp vendor/faust/version "$out"/vendor/faust/; fi
else
    echo "note: vendor/faust missing -- run third_party/build-faust-wasm.sh" \
         "if you need a Faust compiler in the page" >&2
fi

# Type-check + emit the package into dist/ (js + d.ts + maps).
if [ -d node_modules ]; then
    npm run --silent build -- --outDir "$out"
else
    echo "note: node_modules missing -- run 'npm install' then 'npm run build'" >&2
fi

# The books, as Markdown, for clausters-editor's documentation viewer: the
# client's (its API reference generated by TypeDoc) and the server's, staged by
# the Python package's staging (tools/stage_books.py). Like the vendored wasm,
# only noted when the tool is missing; check-package refuses a package without
# them.
if command -v "${TYPEDOC:-typedoc}" >/dev/null && command -v python3 >/dev/null; then
    python3 tools/stage_books.py "$out"
else
    echo "note: typedoc missing -- the package carries no offline books" \
         "(docs/build.sh says how to install it)" >&2
fi

echo "package staged: $out/ (modules + engine/ gui-host/ gui-host-apps/ core/ wasm bundles + vendor/ + books/)"
echo "demo:  python3 tools/serve.py  then open http://localhost:8000/examples/components/demo.html"
