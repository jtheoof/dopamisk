#!/usr/bin/env bash
# Dopamisk - pre-push checks
#
# Runs what CI checks on every pull request, except the integration
# tests (see run-tests.sh), and prints only what fails:
#
#   commits         commit messages since the base, with committed
#   fmt             cargo fmt --check
#   clippy linux    cargo clippy --all-targets -D warnings
#   tests           cargo test --locked
#
# and one check that CI can't do:
#
#   private names   the names in this computer's Dopamisk config, in what
#                   the commits add, with scripts/private-names.py
#
# Usage:
#   scripts/check.sh            # base is origin/master
#   scripts/check.sh <base>     # commits are checked from <base>..HEAD
#
# A check that can't run, for want of a tool for instance, is skipped, and
# a warning at the end repeats it: CI still runs that check, so it may
# fail there. Exits non-zero if any check fails.

set -u
cd "$(dirname "$0")/.." || exit 1

base=${1:-origin/master}
failed=0
skipped=
log=$(mktemp)
trap 'rm -f "$log"' EXIT

# Drop cargo's progress lines and passing tests so failures stand out.
quiet() {
    grep -vE '^\s*(Compiling|Checking|Finished|Running|Doc-tests|Blocking|Downloaded|Downloading|Updating|Locking|Adding) |\.\.\. (ok|ignored)$|^running [0-9]+ tests?$|^test result: ok\.|^\s*$' "$log" | head -n 200
}

step() {
    local name=$1
    shift
    if "$@" >"$log" 2>&1; then
        printf 'ok    %s\n' "$name"
    else
        printf 'FAIL  %s\n' "$name"
        quiet | sed 's/^/      /'
        failed=1
    fi
}

skip() {
    printf 'skip  %s: %s\n' "$1" "$2"
    skipped+="${skipped:+, }$1"
}

if ! command -v committed >/dev/null; then
    skip commits "install committed: pacman -S committed, or cargo install --locked committed"
elif ! git rev-parse --verify --quiet "$base" >/dev/null; then
    skip commits "no such base: $base"
else
    step commits committed "$base..HEAD"
fi

# Its first line sums it up, and the others show even when it passes: they
# may list pictures to look at. Without a Dopamisk config there's nothing
# to look for, which isn't worth the warning.
if ! python3 -c 'import tomllib' 2>/dev/null; then
    printf 'skip  private names: needs Python 3.11 or later\n'
else
    python3 scripts/private-names.py "$base" >"$log" 2>&1
    case $? in
    0) result=ok ;;
    3) result=skip ;;
    *) result=FAIL failed=1 ;;
    esac
    printf '%-5s private names: ' "$result"
    sed '2,$s/^/      /' "$log"
fi

step fmt cargo fmt --check
step "clippy linux" cargo clippy --all-targets --locked -- -D warnings

step tests cargo test --locked

if [ -n "$skipped" ]; then
    printf '\nWARNING: not checked: %s. CI checks it and may fail: run this again\nonce it can be checked, before pushing.\n' "$skipped"
fi

exit "$failed"
