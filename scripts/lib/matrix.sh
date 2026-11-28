# The helpers of a check matrix, sourced by `.agents/skills/feature-matrix/check.sh`
# and `crates/clausters-gui/check-features.sh`: run a labelled row, keep going
# whatever it answers, and report every row at the end.
#
# Every row runs even when an earlier one fails: a matrix that stops at the
# first error hides how many of the others were also broken. A row's verdict is
# kept in `labels`/`statuses`, and `failed` is 1 once any row failed.

labels=()
statuses=()
failed=0

# run LABEL COMMAND... -- runs COMMAND and records whether it passed.
run() {
    local label="$1"
    shift
    printf '\n\033[1m== %s\033[0m\n' "$label"
    printf '   $ %s\n\n' "$*"
    labels+=("$label")
    if "$@"; then
        statuses+=("ok")
    else
        statuses+=("FAIL")
        failed=1
    fi
}

# clippy LABEL ARGS... -- a clippy row at the project's bar, no warning allowed.
clippy() {
    local label="$1"
    shift
    run "$label" cargo clippy "$@" -- -D warnings
}

# doc LABEL COMMAND... -- a rustdoc row, its warnings failures.
doc() {
    local label="$1"
    shift
    run "$label" env RUSTDOCFLAGS="-D warnings" "$@"
}

# report -- prints every row's verdict and exits with the matrix's.
report() {
    printf '\n\033[1m== matrix\033[0m\n'
    local i
    for i in "${!labels[@]}"; do
        if [ "${statuses[$i]}" = "ok" ]; then
            printf '  \033[32mok  \033[0m %s\n' "${labels[$i]}"
        else
            printf '  \033[31mFAIL\033[0m %s\n' "${labels[$i]}"
        fi
    done
    if [ "$failed" = 0 ]; then
        printf '\n\033[32mAll %d configurations clean.\033[0m\n' "${#labels[@]}"
    else
        printf '\n\033[31mMatrix not clean.\033[0m Zero warnings is the bar, including\n'
        printf 'ones this change did not introduce; clear pre-existing warnings in\n'
        printf 'their own commit (AGENTS.md, "Commit workflow").\n'
    fi
    exit "$failed"
}
