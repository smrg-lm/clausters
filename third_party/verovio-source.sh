# Sourced by build-verovio.sh (the native library) and build-verovio-wasm.sh
# (the page's module), never run: what the two builds must agree on, written
# once, so a window's engraver and a page's read the same formats from the
# same commit.
#
# Sets `src` and `origin`, the importers' options
# `vrv_options`, and `verovio_fetch`, which checks out the pinned commit into
# `src` unless VEROVIO_SKIP_FETCH=1. Expects `here`, the directory of this file.

# verovio.pin carries VEROVIO_ORIGIN too, and sourcing it would clobber an
# override from the environment -- so remember that one first and let it win.
env_origin="${VEROVIO_ORIGIN:-}"
# shellcheck source=/dev/null
. "$here/verovio.pin"

src="${VEROVIO_SRC:-$here/verovio}"
origin="${env_origin:-${VEROVIO_ORIGIN:-https://github.com/rism-digital/verovio}}"

# --- What we build out of verovio, and what we leave out ---------------------
# The importers are independent cmake options, so the build carries only the
# input formats the client actually offers. Kept: MEI (the canonical format --
# the edit cycle round-trips through it), MusicXML and its compressed form (what
# a user brings from a notation editor), and Plaine & Easie plus ABC (the two
# compact ones a score is typed in by hand). Dropped: Humdrum, GABC and DARMS.
#
# Only Humdrum is worth a size argument -- it vendors humlib, 148k lines of it,
# and dropping it takes the built wheel from 8.2 MB to 5.2 MB. The other three
# are noise either way (PAE and ABC measure ~10 KB apart), so they are out
# because nothing here reads them, not to save anything.
#
# NO_EDIT_SUPPORT stays off, obviously: the editor is why this build exists. It
# is worth knowing that in 6.2.1 the two were entangled -- the editor was guarded
# by Humdrum being *off*, so this trim alone would have revived it. Past the pin
# they are independent, so we get small and editable without the coupling.
vrv_options=(
  -DNO_HUMDRUM_SUPPORT=ON
  -DNO_GABC_SUPPORT=ON
  -DNO_DARMS_SUPPORT=ON
)

# --- Fetch the pinned commit (unless told to build the tree as-is) -----------
# No submodules to update: verovio vendors its dependencies in-tree.
verovio_fetch() {
  if [ "${VEROVIO_SKIP_FETCH:-0}" != 1 ]; then
    if [ ! -e "$src/.git" ]; then
      git init -q "$src"
      git -C "$src" remote add origin "$origin"
    fi
    git -C "$src" remote set-url origin "$origin" 2>/dev/null \
      || git -C "$src" remote add origin "$origin"
    if ! git -C "$src" cat-file -e "${VEROVIO_SHA}^{commit}" 2>/dev/null; then
      git -C "$src" fetch --depth 1 origin "$VEROVIO_SHA"
    fi
    # --verify -q: empty (not the literal "HEAD") on a fresh/unborn checkout.
    head="$(git -C "$src" rev-parse --verify -q HEAD || true)"
    if [ "$head" != "$VEROVIO_SHA" ]; then
      if [ -n "$head" ] && [ "${VEROVIO_ALLOW_CHECKOUT:-0}" != 1 ]; then
        echo "error: $src is at $head, not the pinned $VEROVIO_SHA." >&2
        echo "       It looks like a working clone; refusing to move it." >&2
        echo "       Re-run with VEROVIO_ALLOW_CHECKOUT=1 to check out the pin," >&2
        echo "       or VEROVIO_SKIP_FETCH=1 to build the current checkout as-is." >&2
        exit 1
      fi
      git -C "$src" checkout -q --detach "$VEROVIO_SHA"
    fi
  fi
}
