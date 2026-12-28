#!/usr/bin/env bash
# What the desktop's trash does on this machine, checked: the by-hand test of
# the GUI host (crates/clausters-gui/tests/trash_by_hand.rs) and a look at
# whether the trash then holds what it was given. It is what a platform passes
# before anything there deletes (AGENTS.md, "Deleting what a reader has"), and
# what .github/workflows/platforms.yml runs on a machine of each.
#
#   check-trash.sh          a disk with a trash, and the disks without one
#                           this can make on the platform
#
# macOS: a disk image made and removed here, first with nothing writable at
# its top, which the system may still have a trash for, so what goes has to be
# in it; and then with a file where its trash would be, so it can have none.
# Windows: scripts/check-trash.ps1, which this calls. Linux: the trash of a
# home of its own, so the reader's is not touched. The files it gives the
# trash of a macOS or a Windows machine stay there, as a reader's would.
#
# A disk this cannot make (a network drive on macOS, a removable one) is run by
# hand: CLAUSTERS_NO_TRASH=<a folder on it> and the test's own line.
set -euo pipefail
cd "$(dirname "$0")/.."

check() {
    cargo test -p clausters-gui --no-default-features --test trash_by_hand -- \
        --ignored --exact --nocapture "$1"
}

# on the disk the build is on: a trash is asked for by a rename
mkdir -p target/tmp
work="$(mktemp -d "$PWD/target/tmp/check-trash.XXXXXX")"
run="$$"
export CLAUSTERS_TRASH_RUN="$run"
trap 'rmdir "target/tmp/clausters-trash-$run" || true; rm -rf "${work:?}"' EXIT

case "$(uname -s)" in
    Linux)
        # where the freedesktop.org trash of this user is
        export XDG_DATA_HOME="$work/data"
        mkdir "$XDG_DATA_HOME"
        check the_platform_keeps_what_is_deleted
        ls "$XDG_DATA_HOME/Trash/files"
        test -f "$XDG_DATA_HOME/Trash/files/a file $run.txt"
        test -f "$XDG_DATA_HOME/Trash/files/a folder $run/inside/one.txt"
        ;;
    Darwin)
        check the_platform_keeps_what_is_deleted
        test -f "$HOME/.Trash/a file $run.txt"
        test -f "$HOME/.Trash/a folder $run/inside/one.txt"
        echo "the trash holds both"

        disk="$work/disk"
        mkdir "$disk"
        hdiutil create -quiet -size 60m -fs HFS+ -volname clausters-no-trash "$work/disk.dmg"
        hdiutil attach -quiet -nobrowse -mountpoint "$disk" "$work/disk.dmg"
        trap 'chmod u+w "$disk"; hdiutil detach -quiet "$disk" && rm -rf "${work:?}"' EXIT
        rmdir "target/tmp/clausters-trash-$run"
        mkdir "$disk/written"
        chmod a-w "$disk"
        echo "a disk with nothing writable at its top:"
        ls -la "$disk"
        # names of their own, or the reader's trash renames the second ones
        CLAUSTERS_TRASH_RUN="$run-top" CLAUSTERS_NO_TRASH="$disk/written" \
            CLAUSTERS_TRASHES="$HOME/.Trash:$disk/.Trashes/$(id -u)" \
            check a_disk_with_no_trash_keeps_its_files

        chmod u+w "$disk"
        if [ -d "$disk/.Trashes" ]; then
            mv "$disk/.Trashes" "$disk/trashes-put-aside"
        fi
        touch "$disk/.Trashes"
        echo "a disk with a file where its trash would be:"
        ls -la "$disk"
        CLAUSTERS_TRASH_RUN="$run-none" CLAUSTERS_NO_TRASH="$disk/written" \
            check a_disk_with_no_trash_keeps_its_files
        ;;
    MINGW* | MSYS* | CYGWIN*)
        check the_platform_keeps_what_is_deleted
        powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-trash.ps1 \
            -Run "$run" -Work "$(cygpath -w "$work")"
        ;;
    *)
        echo "this platform's trash is not known" >&2
        exit 1
        ;;
esac
