#!/usr/bin/env bash
# Run from the source checkout. Releases may use tooling from a newer commit.
set -euo pipefail
tools=$(cd "$(dirname "$0")" && pwd)
arch=$(uname -m)
case "$arch" in
  x86_64)
    tool_sha=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
    runtime_sha=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
    ;;
  aarch64)
    tool_sha=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
    runtime_sha=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
    ;;
  *) echo "Unsupported architecture: $arch" >&2; exit 1 ;;
esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export APPIMAGETOOL="$work/appimagetool" APPIMAGE_RUNTIME="$work/runtime"
curl -fsSL --retry 3 "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$arch.AppImage" -o "$APPIMAGETOOL"
echo "$tool_sha  $APPIMAGETOOL" | sha256sum --check
chmod +x "$APPIMAGETOOL"
curl -fsSL --retry 3 "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$arch" -o "$APPIMAGE_RUNTIME"
echo "$runtime_sha  $APPIMAGE_RUNTIME" | sha256sum --check
source_root=$PWD
BOXBOX_SOURCE_ROOT="$source_root" bun "$tools/package-appimage.ts"

version=$(<VERSION)
image="boxbox-desktop-v$version-$arch.AppImage"
cd dist/appimages
sha256sum --check "$image.sha256"
image="$PWD/$image"
cd "$work"
timeout 60 "$image" --appimage-extract

# Check what AppImageHub reads at the root and what AppStream sees under usr/.
cd squashfs-root
id=dev.radhey.BoxBox
entries=(*.desktop)
[[ ${#entries[@]} == 1 && ${entries[0]} == "$id.desktop" ]] || {
  echo "Expected exactly one root desktop entry, $id.desktop" >&2
  exit 1
}
desktop-file-validate "$id.desktop"
cmp "$id.desktop" "usr/share/applications/$id.desktop"
if grep -Fx 'Version=1.5' "$id.desktop"; then
  echo "Desktop Entry 1.5 is incompatible with AppImageHub" >&2
  exit 1
fi
grep -Fx 'Name=BoxBox' "$id.desktop"
grep -E '^Categories=.+' "$id.desktop"
grep -Fx "X-AppImage-Version=$version" "$id.desktop"
grep -Fx 'Exec=boxbox %U' "$id.desktop"
[[ -x AppRun && AppRun -ef usr/bin/boxbox ]] || {
  echo "AppRun must launch the executable usr/bin/boxbox" >&2
  exit 1
}
grep -Fx "Icon=$id" "$id.desktop"
[[ -s .DirIcon && .DirIcon -ef "$id.png" ]] || {
  echo ".DirIcon must point to $id.png" >&2
  exit 1
}
cmp "$id.png" "usr/share/icons/hicolor/256x256/apps/$id.png"
for size in 16 24 32 48 64 128 256 512; do
  cmp "$source_root/desktop/packaging/icons/$size.png" "usr/share/icons/hicolor/${size}x$size/apps/$id.png"
done
appstreamcli validate --no-net "usr/share/metainfo/$id.appdata.xml"
appstreamcli validate-tree --no-net "$PWD"
