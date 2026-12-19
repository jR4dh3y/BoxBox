#!/usr/bin/env sh
# Prints the version stamped into the server, the same way desktop/build.rs does:
# `git describe --tags --dirty`, or `v` plus VERSION when the checkout has no tags.
set -eu
repo_dir="$(cd "$(dirname "$0")/.." && pwd)"
git -C "$repo_dir" describe --tags --dirty 2>/dev/null || printf 'v%s\n' "$(tr -d '[:space:]' < "$repo_dir/VERSION")"
