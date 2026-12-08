#!/bin/sh
# Installs BoxBox for the current user, under ~/.local. No root needed. Its
# entry, dev.radhey.BoxBox.desktop, takes the place of io.boxbox.desktop and the
# Electrobun app's.
#   ./install.sh                 install or update
#   ./install.sh --set-default   also make it the default file manager
#   ./install.sh --set-picker    also use it for other apps' Open and Save dialogs
#   ./install.sh --uninstall     remove it, and give the dialogs back
set -eu
base=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
desktop="$data/applications/dev.radhey.BoxBox.desktop"
icons="$data/icons/hicolor"
sizes="16 24 32 48 64 128 256 512"
# What earlier installs left: SVG icons that Qt shells draw black.
# Before v0.4.1 the entry and icons were named io.boxbox.desktop.
remove_stale_entries() {
	rm -f "$icons/scalable/apps/io.boxbox.desktop.svg" "$data/applications/io.boxbox.desktop"
	for size in $sizes; do rm -f "$icons/${size}x$size/apps/io.boxbox.desktop.png"; done
}

# A release archive holds every file beside this script; a checkout builds them.
first() { for file; do [ -f "$file" ] && { echo "$file"; return; }; done; echo "missing: $1" >&2; exit 1; }

case "${1:-}" in
--uninstall)
	[ -x "$bin/boxbox" ] && "$bin/boxbox" --disable-picker || true
	rm -f "$bin/boxbox" "$desktop"
	remove_stale_entries
	for size in $sizes; do rm -f "$icons/${size}x$size/apps/dev.radhey.BoxBox.png"; done
	echo "Removed BoxBox. Settings stay in ${XDG_CONFIG_HOME:-$HOME/.config}/boxbox-gpui."
	exit 0
	;;
"" | --set-default | --set-picker) ;;
*)
	echo "usage: $0 [--set-default | --set-picker | --uninstall]" >&2
	exit 2
	;;
esac

install -Dm755 "$(first "$base/boxbox" "$base/../target/release/boxbox-gpui")" "$bin/boxbox"
mkdir -p "$(dirname "$desktop")"
# Desktop Entry quoting: inside double quotes, \ " ` $ take a backslash; then the
# value's own string escaping doubles every backslash; % is written %%.
exec_path=$(printf '%s' "$bin/boxbox" | sed -e 's/[\\"`$]/\\&/g' -e 's/\\/\\\\/g' -e 's/%/%%/g')
while IFS= read -r line; do
	case $line in
	Exec=@EXEC@*) printf 'Exec="%s"%s\n' "$exec_path" "${line#Exec=@EXEC@}" ;;
	*) printf '%s\n' "$line" ;;
	esac
done <"$base/dev.radhey.BoxBox.desktop" >"$desktop"
remove_stale_entries
for size in $sizes; do
	install -Dm644 "$base/icons/$size.png" "$icons/${size}x$size/apps/dev.radhey.BoxBox.png"
done
# A theme cache hides icons it does not list; refresh one only where it exists.
[ -f "$icons/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -qtf "$icons" || true
command -v update-desktop-database >/dev/null && update-desktop-database "$data/applications" || true
# A default set by an older install names the old entry; move it to the new one.
if [ "${1:-}" = --set-default ] || { command -v xdg-mime >/dev/null && [ "$(xdg-mime query default inode/directory 2>/dev/null)" = io.boxbox.desktop ]; }; then
	xdg-mime default dev.radhey.BoxBox.desktop inode/directory
fi
if [ "${1:-}" = --set-picker ]; then
	"$bin/boxbox" --enable-picker
fi
echo "Installed BoxBox to $bin/boxbox."
