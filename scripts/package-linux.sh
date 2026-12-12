#!/usr/bin/env bash
# Builds the BoxBox desktop .deb and .rpm from an already built binary, with a
# .sha256 file beside each. The binary's ELF header picks the architecture.
#   scripts/package-linux.sh <binary> <output-dir> [source-root]
# The source root (default: this checkout) supplies VERSION, the desktop entry,
# icons, metainfo and LICENSE. NFPM names the nfpm executable (default: nfpm).
set -euo pipefail
[ $# -ge 2 ] || { echo "usage: $0 <binary> <output-dir> [source-root]" >&2; exit 2; }
tools=$(cd -- "$(dirname -- "$0")/.." && pwd)
binary=$(realpath "$1")
out=$(realpath -m "$2")
root=$(realpath "${3:-$tools}")
version=$(tr -d '[:space:]' <"$root/VERSION")
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9.-]+)?$ ]] || { echo "invalid VERSION: $version" >&2; exit 1; }
[ "$(head -c4 "$binary" | od -An -c | tr -d ' ')" = '177ELF' ] || { echo "not an ELF binary: $binary" >&2; exit 1; }
case $(od -An -tu2 -j18 -N2 "$binary" | tr -d ' ') in
62) deb_arch=amd64 rpm_arch=x86_64 ;;
183) deb_arch=arm64 rpm_arch=aarch64 ;;
*) echo "unsupported architecture: $binary" >&2; exit 1 ;;
esac
# Debian versions may not hold "-"; 0.5.0-rc.1 becomes 0.5.0~rc.1, which sorts before 0.5.0.
pkg_version=${version/-/\~}

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
src="$root/desktop/packaging"
install -Dm755 "$binary" "$stage/usr/bin/boxbox"
mkdir -p "$stage/usr/share/applications"
sed 's|^Exec=@EXEC@|Exec=/usr/bin/boxbox|' "$src/dev.radhey.BoxBox.desktop" >"$stage/usr/share/applications/dev.radhey.BoxBox.desktop"
grep -q '^Exec=/usr/bin/boxbox' "$stage/usr/share/applications/dev.radhey.BoxBox.desktop"
install -Dm644 "$src/dev.radhey.BoxBox.metainfo.xml" "$stage/usr/share/metainfo/dev.radhey.BoxBox.metainfo.xml"
for size in 16 24 32 48 64 128 256 512; do
	install -Dm644 "$src/icons/$size.png" "$stage/usr/share/icons/hicolor/${size}x$size/apps/dev.radhey.BoxBox.png"
done
install -Dm644 "$root/LICENSE" "$stage/LICENSE"

mkdir -p "$out"
deb="boxbox-desktop-v$version-$deb_arch.deb"
rpm="boxbox-desktop-v$version-$rpm_arch.rpm"
cd "$stage"
export VERSION=$pkg_version NFPM_ARCH=$deb_arch
"${NFPM:-nfpm}" package --config "$tools/packaging/linux/nfpm.yaml" --packager deb --target "$out/$deb"
"${NFPM:-nfpm}" package --config "$tools/packaging/linux/nfpm.yaml" --packager rpm --target "$out/$rpm"
cd "$out"
for file in "$deb" "$rpm"; do sha256sum "$file" >"$file.sha256"; done
echo "Built $out/$deb and $out/$rpm"
