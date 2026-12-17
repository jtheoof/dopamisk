#!/usr/bin/env bash
# Dopamisk - pre-push checks
#
# Runs what CI checks on every pull request, except the integration
# tests (see run-tests.sh), and prints only what fails:
#
#   commits         commit messages since the base, with committed
#   fmt             cargo fmt --check
#   clippy linux    cargo clippy --all-targets -D warnings, without and
#                   with the region map (--features map), and with the
#                   gpui Sync tab spike (--features panel-gpui)
#   clippy windows  the same for x86_64-pc-windows-msvc, with cargo-xwin
#                   (a check only: gpui's Windows shaders need Windows to
#                   build for real, which CI does)
#   tests           cargo test --locked --features map
#
# Usage:
#   scripts/check.sh            # base is origin/master
#   scripts/check.sh <base>     # commits are checked from <base>..HEAD
#
# A tool that isn't installed is skipped with a hint on how to get it;
# CI still runs that check. Exits non-zero if any check fails.

set -u
cd "$(dirname "$0")/.." || exit 1

base=${1:-origin/master}
failed=0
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
}

if ! command -v committed >/dev/null; then
    skip commits "install with: cargo install --locked committed"
elif ! git rev-parse --verify --quiet "$base" >/dev/null; then
    skip commits "no such base: $base"
else
    step commits committed "$base..HEAD"
fi

step fmt cargo fmt --check
step "clippy linux" cargo clippy --all-targets --locked -- -D warnings
step "clippy linux map" cargo clippy --all-targets --locked --features map -- -D warnings
step "clippy linux panel-gpui" cargo clippy --all-targets --locked --features panel-gpui -- -D warnings

if ! command -v cargo-xwin >/dev/null; then
    skip "clippy windows" "install with: cargo install --locked cargo-xwin"
elif ! rustup target list --installed | grep -qx x86_64-pc-windows-msvc; then
    skip "clippy windows" "add the target with: rustup target add x86_64-pc-windows-msvc"
else
    step "clippy windows" cargo xwin clippy --all-targets --locked --target x86_64-pc-windows-msvc -- -D warnings
    step "clippy windows map" cargo xwin clippy --all-targets --locked --features map --target x86_64-pc-windows-msvc -- -D warnings
fi

step tests cargo test --locked --features map

exit "$failed"
