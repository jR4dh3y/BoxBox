#!/bin/sh
set -eu

if [ "$#" -eq 0 ]; then
	echo "boxbox: entrypoint requires a command" >&2
	exit 1
fi

# BoxBox runs its server as an unprivileged user, but a fresh Docker named
# volume inherits the image's 10001:10001 ownership. When the deployment asks
# for another PUID/PGID, the server cannot chmod or write /data and
# /tmp/boxbox until those directories belong to that identity.
#
# Start as root, repair the two directories, then drop. NAS mode is the
# exception: its supervisor must stay root with SETUID/SETGID so it can start
# one worker per account.

if [ "$(id -u)" -ne 0 ]; then
	# Docker started the container as an unprivileged user (for example with
	# `--user`). /data must be owned by that user because the server chmods it.
	if [ ! -w /data ] || [ "$(stat -c '%u' /data)" != "$(id -u)" ]; then
		echo "boxbox: /data must be owned and writable by $(id -u):$(id -g); remove --user and set PUID/PGID instead" >&2
		exit 1
	fi
	if [ ! -w /tmp/boxbox ]; then
		echo "boxbox: /tmp/boxbox is not writable by $(id -u):$(id -g); remove --user and set PUID/PGID instead" >&2
		exit 1
	fi
	exec "$@"
fi

# Ask the same command the container will run, so --config and local modes
# resolve the same configuration as the server.
mode="$(
	program=$1
	shift
	"$program" --print-init "$@"
)" || {
	echo "boxbox: could not read the configuration" >&2
	exit 1
}

if [ "$mode" = "root" ]; then
	exec "$@"
fi

if [ "$mode" != "drop" ]; then
	echo "boxbox: unexpected init mode '$mode'" >&2
	exit 1
fi

uid="${PUID:-10001}"
gid="${PGID:-10001}"

case "$uid" in
	''|*[!0-9]*)
		echo "boxbox: PUID must be a non-negative integer, got '$uid'" >&2
		exit 1
		;;
esac
case "$gid" in
	''|*[!0-9]*)
		echo "boxbox: PGID must be a non-negative integer, got '$gid'" >&2
		exit 1
		;;
esac

if [ "$uid" -eq 0 ] || [ "$gid" -eq 0 ]; then
	echo "boxbox: PUID and PGID must not be 0 in normal mode" >&2
	exit 1
fi

# Skip the recursive walk when the directory already has the right owner, so a
# restart with unchanged PUID/PGID does not rewrite every file.
#
# -h changes a symlink itself instead of the root-owned file it points at, so
# a stale link in a writable directory cannot redirect the root chown.
for dir in /data /tmp/boxbox; do
	mkdir -p "$dir"
	if [ "$(stat -c '%u:%g' "$dir")" != "$uid:$gid" ]; then
		chown -R -h "$uid:$gid" "$dir"
	fi
done

# Keep supplementary groups added with Docker's group_add, but never keep
# root's group. setpriv --clear-groups alone would drop those grants.
groups=""
for group in $(id -G); do
	if [ "$group" -eq 0 ] || [ "$group" -eq "$gid" ]; then
		continue
	fi
	if [ -z "$groups" ]; then
		groups="$group"
	else
		groups="$groups,$group"
	fi
done
if [ -n "$groups" ]; then
	group_flag="--groups=$groups"
else
	group_flag="--clear-groups"
fi

# Drop every capability the entrypoint needed. The server never runs as root
# and cannot regain privileges through a setuid binary.
exec setpriv \
	--reuid="$uid" \
	--regid="$gid" \
	"$group_flag" \
	--inh-caps=-all \
	--ambient-caps=-all \
	--no-new-privs \
	"$@"
