#!/usr/bin/env bash
# Print the version (without its v) of the next release, or nothing when
# there is nothing to release: no feat, fix or perf commit and no breaking
# change since the latest v* tag. Uses cliff.toml; see release.yml.
set -euo pipefail

last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null || true)
range=${last:+$last..}HEAD

subjects=$(git log --format=%s "$range")
bodies=$(git log --format=%b "$range")
if ! grep -qE '^(feat|fix|perf)(\([^)]*\))?!?: |^[a-z]+(\([^)]*\))?!: ' <<<"$subjects" &&
  ! grep -qE '^BREAKING[ -]CHANGE: ' <<<"$bodies"; then
  echo "No feat, fix, perf or breaking commit since ${last:-the first commit}: nothing to release." >&2
  exit 0
fi

next=$(git cliff --bumped-version 2>/dev/null)
if ! [[ $next =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "git-cliff gave an unexpected version: '$next'" >&2
  exit 1
fi
if git rev-parse -q --verify "refs/tags/$next" >/dev/null; then
  echo "$next already exists: nothing to release." >&2
  exit 0
fi
echo "${next#v}"
