#!/usr/bin/env bash
# Create or update the repository's .venv with everything Python: the client
# (`clausters`, with its native binaries and its offline book staged inside
# it), the editor (`clausters-editor`, a plain wheel) and the client's `dev`
# group (pytest).
#
# The client is a full install by default -- a copy in site-packages, as a
# user gets it from the wheel, which is what to look into to see what the
# package carries. `--editable` installs it editable instead, for working on
# it: its Python is read from clients/python.
#
# Usage:
#   scripts/install-venv.sh              # create .venv if missing, install everything
#   scripts/install-venv.sh --editable   # the same, the client editable
#   scripts/install-venv.sh --refresh    # an existing .venv after a code change:
#                                        # the client and the editor again, in the
#                                        # mode the client is installed in, without
#                                        # resolving any dependency
#   scripts/install-venv.sh --reset      # delete the local state clausters keeps
#                                        # (asks first), then install as above
#
# Options:
#   --editable    install the client editable rather than as a copy
#   --no-editor   leave the editor out (and the client's `editor` extra)
#   --no-dev      leave the `dev` group out
#   --python EXE  the interpreter that creates the venv (default python3)
#   -y, --yes     --reset does not ask for confirmation
#
# The full install is clients/python/README.md, "From the repository, step by
# step", step 3: one pip command that builds, in release, the cdylibs, the
# server, the GUI host and the editor, and stages each into its package. The
# system dependencies, libfaust and libverovio (steps 1 and 2) are not done
# here; a build that misses one stops and names it, and the CLAUSTERS_SKIP_*
# variables (clients/python/build_native.py) build without that piece.
#
# --refresh is the README's step 5, in the mode the client is installed in.
# A full install is a copy of everything, so the client is built and installed
# again. An editable client's Python needs nothing, but what is staged inside
# it is a copy: scripts/refresh-bin.sh stages the binaries again and
# build_docs.py the book. The editor is not editable, so its wheel is built and
# installed again either way.
#
# --reset starts from a clean user: it deletes the user config of the server
# and the client (config.toml), the server's data -- its data directory (sent
# defs, MIDI bindings, boot.json, the GUI's saved state), the ephemeral defs'
# cache in the temp directory and the shared-memory segments of servers no
# longer running -- and the editor's configuration, its environments and its
# cache. Each is taken where it resolves now, CLAUSTERS_CONFIG,
# CLAUSTERS_DATA_DIR and the XDG variables included. In a folder the user named
# -- CLAUSTERS_DATA_DIR, or a data_dir of that config.toml's [server] or [gui]
# -- only the files clausters writes are deleted, never the folder: it may hold
# anything else. A standalone bundle ([standalone].data_dir) is the user's own
# work and stays, as do the .venv, the build outputs, the libraries built into
# ~/.local (libfaust, libverovio) and a project's clausters.toml.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
venv="$root/.venv"

info() { printf '\033[1m==>\033[0m %s\n' "$*"; }
die() { printf 'install-venv.sh: %s\n' "$*" >&2; exit 1; }

refresh=0
reset=0
yes=0
editor=1
dev=1
editable=0
python=python3
while [[ $# -gt 0 ]]; do
  case $1 in
    --refresh) refresh=1; shift ;;
    --reset) reset=1; shift ;;
    -y | --yes) yes=1; shift ;;
    --editable) editable=1; shift ;;
    --no-editor) editor=0; shift ;;
    --no-dev) dev=0; shift ;;
    --python) [[ $# -ge 2 ]] || die "--python needs an interpreter"; python=$2; shift 2 ;;
    -h | --help) sed -n '2,54s/^# \{0,1\}//p' "${BASH_SOURCE[0]}"; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
done

# The local state, where the server, the client and the editor resolve it
# (crates/clausters-core/src/formats/config.rs, crates/clausters-server/src/server/defstore.rs, the shared
# memory segments of src/shm, and the editor's folders under its name,
# crates/clausters-editor/src/native/paths.rs -- with the webview
# application's under its old identifier, if any are left).
reset_state() {
  local config_home=${XDG_CONFIG_HOME:-$HOME/.config}
  local data_home=${XDG_DATA_HOME:-$HOME/.local/share}
  local cache_home=${XDG_CACHE_HOME:-$HOME/.cache}
  local config=${CLAUSTERS_CONFIG:-$config_home/clausters/config.toml}
  # Folders named by this script or by the program, deleted whole.
  local targets=(
    "${TMPDIR:-/tmp}/clausters-tmpdefs"
    "$config_home/clausters-editor"
    "$data_home/clausters-editor"
    "$cache_home/clausters-editor"
    "$config_home/io.github.smrg-lm.clausters.editor"
    "$data_home/io.github.smrg-lm.clausters.editor"
    "$cache_home/io.github.smrg-lm.clausters.editor"
  )
  if [[ -z ${CLAUSTERS_CONFIG:-} ]]; then
    targets+=("$config_home/clausters")
  elif [[ -f $CLAUSTERS_CONFIG ]]; then
    targets+=("$CLAUSTERS_CONFIG")
  fi
  # Folders the user named, by the environment or by the user config (read
  # before the config itself goes): only what clausters writes in one.
  local named=() dir entry
  if [[ -n ${CLAUSTERS_DATA_DIR:-} ]]; then
    named+=("$CLAUSTERS_DATA_DIR")
  else
    targets+=("$data_home/clausters")
  fi
  if [[ -f $config ]]; then
    while IFS= read -r dir; do
      [[ $dir == /* ]] && named+=("$dir")
    done < <(python3 -c '
import sys, tomllib
config = tomllib.load(open(sys.argv[1], "rb"))
for section in ("server", "gui"):
    dir = config.get(section, {}).get("data_dir")
    if isinstance(dir, str): print(dir)' "$config")
  fi
  # The names are defstore.rs's, guistore.rs's, recent.rs's and the plugin
  # host's (runtime.rs).
  for dir in "${named[@]}"; do
    for entry in defs/synthdefs defs/faustdefs defs/graphdefs defs/plugindefs \
      defs/guidefs midi.json boot.json plugins.json recent.json; do
      targets+=("$dir/$entry")
    done
  done
  # A shared-memory segment (clients/python/clausters/launch.py names them
  # clausters_<client pid>_<n>) that no process maps any more is stale; one a
  # running server still maps stays.
  local seg
  for seg in /dev/shm/clausters_*; do
    [[ -e $seg ]] || continue
    grep -qsF -- "$seg" /proc/[0-9]*/maps || targets+=("$seg")
  done
  local present=() t
  for t in "${targets[@]}"; do
    [[ -e $t ]] && present+=("$t")
  done
  if [[ ${#present[@]} == 0 ]]; then
    info "No local state to delete"
    return
  fi
  echo "These will be deleted:"
  printf '  %s\n' "${present[@]}"
  if [[ $yes == 0 ]]; then
    local answer
    read -r -p "Continue? [y/N] " answer
    [[ $answer =~ ^[yY]$ ]] || die "nothing deleted"
  fi
  rm -rf -- "${present[@]}"
  info "Local state deleted"
}

[[ $reset == 0 ]] || reset_state

# Every command runs from the root, where the build hooks find the cargo
# workspace and the editor; and with the venv's bin on PATH, as an activated
# shell would have it (the staging shells out to tools such as patchelf).
cd "$root"
if [[ ! -x $venv/bin/python ]]; then
  [[ $refresh == 0 ]] || die "no .venv to refresh; run without --refresh first"
  info "Creating $venv"
  "$python" -m venv "$venv"
fi
PATH="$venv/bin:$PATH"
export PATH
pip=("$venv/bin/python" -m pip)

if [[ $refresh == 1 ]]; then
  # Where the client is imported from says how it is installed: from the
  # source tree when editable, from site-packages when it is a copy.
  installed=$("$venv/bin/python" -c "import clausters; print(clausters.__file__)" 2>/dev/null) \
    || die "clausters is not installed in .venv; run without --refresh first"
  if [[ $installed == "$root/clients/python/"* ]]; then
    info "Staging the native binaries (scripts/refresh-bin.sh)"
    "$root/scripts/refresh-bin.sh"
    info "Staging the offline books (clients/python/build_docs.py)"
    "$venv/bin/python" "$root/clients/python/build_docs.py"
  else
    [[ $editable == 0 ]] \
      || die "the client is a full install; run without --refresh to make it editable"
    info "Building and installing the client again (a full install)"
    # A local directory is always reinstalled, even at the same version.
    "${pip[@]}" install --no-deps ./clients/python
  fi
  if [[ $editor == 1 ]]; then
    info "Building and installing the editor"
    # A local directory is always reinstalled, even at the same version.
    "${pip[@]}" install --no-deps ./crates/clausters-editor/wheel
  fi
  info "Done"
  exit 0
fi

# `--group` takes pip 25.1 or later.
info "Updating pip"
"${pip[@]}" install --quiet --upgrade pip

client=./clients/python
[[ $editor == 0 ]] || client="./clients/python[editor]"
args=()
if [[ $editable == 1 ]]; then
  args+=(-e "$client")
else
  args+=("$client")
fi
[[ $editor == 0 ]] || args+=(./crates/clausters-editor/wheel)
[[ $dev == 0 ]] || args+=(--group ./clients/python/pyproject.toml:dev)

info "Installing (builds every native piece in release: minutes the first time)"
"${pip[@]}" install "${args[@]}"
info "Done: $venv"
