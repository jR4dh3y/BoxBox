#!/usr/bin/env bash
# Installs the built .deb on Ubuntu 24.04 and the .rpm on Fedora, each in a
# throwaway container, then checks that every library resolves and that the
# desktop entry and metainfo validate. ENGINE picks docker (default) or podman.
#   scripts/check-linux-packages.sh <dir-with-one-deb-and-one-rpm>
set -euo pipefail
dir=$(realpath "$1")
engine=${ENGINE:-docker}
shopt -s nullglob
debs=("$dir"/*.deb) rpms=("$dir"/*.rpm)
[ ${#debs[@]} -eq 1 ] && [ ${#rpms[@]} -eq 1 ] || { echo "need exactly one .deb and one .rpm in $dir" >&2; exit 1; }
checks='
set -eu
missing=$(ldd /usr/bin/boxbox | grep "not found" || true)
[ -z "$missing" ] || { echo "unresolved libraries: $missing"; exit 1; }
# Opened at runtime, so ldd does not list them.
for lib in libvulkan.so.1 libwayland-client.so.0 libfontconfig.so.1; do
	ldconfig -p | grep -q "$lib" || { echo "missing $lib"; exit 1; }
done
for size in 16 24 32 48 64 128 256 512; do test -f /usr/share/icons/hicolor/${size}x$size/apps/dev.radhey.BoxBox.png; done
desktop-file-validate /usr/share/applications/dev.radhey.BoxBox.desktop
appstreamcli validate --no-net /usr/share/metainfo/dev.radhey.BoxBox.metainfo.xml
echo "ldd: all $(ldd /usr/bin/boxbox | wc -l) libraries resolve"
'
deb=$(basename "${debs[0]}") rpm=$(basename "${rpms[0]}")
echo "== $deb on Ubuntu 24.04"
"$engine" run --rm -v "$dir:/pkgs:ro" docker.io/library/ubuntu:24.04 bash -euc "
	export DEBIAN_FRONTEND=noninteractive
	apt-get update -qq
	apt-get install -y -qq --no-install-recommends desktop-file-utils appstream >/dev/null
	apt-get install -y --no-install-recommends /pkgs/$deb
	dpkg -s boxbox | grep -E '^(Version|Depends):'
	$checks
	apt-get remove -y -qq boxbox >/dev/null
	test ! -e /usr/bin/boxbox
"
echo "== $rpm on Fedora (latest)"
"$engine" run --rm -v "$dir:/pkgs:ro" docker.io/library/fedora:latest bash -euc "
	head -1 /etc/fedora-release
	dnf install -y -q --setopt=install_weak_deps=False desktop-file-utils appstream
	dnf install -y -q --setopt=install_weak_deps=False /pkgs/$rpm
	rpm -q --requires boxbox | grep -v '^rpmlib' | tr '\n' ' '; echo
	$checks
	dnf remove -y -q boxbox
	test ! -e /usr/bin/boxbox
"
echo "Both packages install and validate."
