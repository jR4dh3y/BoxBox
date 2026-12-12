#!/usr/bin/env bash
# Builds the BoxBox source RPM from the committed checkout: the source tarball
# (git archive of HEAD), a tarball of every crate the desktop app needs, and
# the spec with Version set from VERSION. Needs git, cargo and rpmbuild.
#   packaging/rpm/make-srpm.sh <output-dir>
set -euo pipefail
[ $# -eq 1 ] || { echo "usage: $0 <output-dir>" >&2; exit 2; }
root=$(git -C "$(dirname -- "$0")" rev-parse --show-toplevel)
out=$(realpath -m "$1")
version=$(tr -d '[:space:]' <"$root/VERSION")
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "the RPM needs a stable VERSION, not $version" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
name="boxbox-$version"
git -C "$root" archive --format=tar.gz --prefix="$name/" -o "$work/$name.tar.gz" HEAD
tar -xzf "$work/$name.tar.gz" -C "$work"
(
	cd "$work/$name/desktop"
	mkdir -p .cargo
	cargo vendor --locked --versioned-dirs cargo-vendor >.cargo/config.toml
)
tar -C "$work/$name" --sort=name --owner=0 --group=0 --numeric-owner -cJf "$work/$name-vendor.tar.xz" desktop/cargo-vendor desktop/.cargo
sed "s/^Version:.*/Version:        $version/" "$root/packaging/rpm/boxbox.spec" >"$work/boxbox.spec"
mkdir -p "$out"
rpmbuild -bs --define "_sourcedir $work" --define "_srcrpmdir $out" "$work/boxbox.spec"
