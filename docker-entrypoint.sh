#!/bin/sh
set -eu

if [ "$#" -eq 0 ]; then
	echo "boxbox: entrypoint requires a command" >&2
	exit 1
fi

# The first argument must be the server binary: the entrypoint asks it for the
# same configuration the server will load.
program=$1
shift
case "$program" in
	*/*) ;;
	*)
		resolved=$(command -v "$program") || {
			echo "boxbox: first argument '$program' is not a command" >&2
			exit 1
		}
		program=$resolved
		;;
esac
if [ ! -x "$program" ]; then
	echo "boxbox: first argument '$program' must be the server binary" >&2
	exit 1
fi

# BoxBox runs its server as an unprivileged user, but a fresh Docker named
# volume inherits the image's 10001:10001 ownership. When the deployment asks
# for another PUID/PGID, the server cannot write the configured data directory
# or /tmp/boxbox until they belong to that identity.
#
# Start as root, repair those directories, then drop. NAS mode is the
# exception: its supervisor must stay root with SETUID/SETGID so it can start
# one worker per account.

# Ask the same command the container will run, so --config and local modes
# resolve the same configuration as the server. The report is two lines:
# init mode, then data directory.
init="$(
	"$program" --print-init "$@"
)" || {
	echo "boxbox: $program --print-init could not read the configuration; check the command and configuration errors above" >&2
	exit 1
}
newline='
'
mode=${init%%"$newline"*}
data_dir=${init#*"$newline"}
if [ "$mode" = "$init" ] || [ -z "$data_dir" ]; then
	echo "boxbox: $program --print-init did not report an init mode and data directory" >&2
	exit 1
fi
case "$data_dir" in
	/*) ;;
	*)
		echo "boxbox: data_dir must be an absolute path, got '$data_dir'" >&2
		exit 1
		;;
esac

tmp_dir=/tmp/boxbox

if [ "$(id -u)" -ne 0 ]; then
	if [ "$mode" = "root" ]; then
		echo "boxbox: NAS mode must start as root; remove --user and run the image as root" >&2
		exit 1
	fi
	# Docker started the container as an unprivileged user (for example with
	# `--user`). The data directory must be owned by that user so the server
	# can write and chmod it.
	if [ ! -w "$data_dir" ] || [ "$(stat -c '%u' "$data_dir")" != "$(id -u)" ]; then
		echo "boxbox: $data_dir must be owned and writable by $(id -u):$(id -g); remove --user and set PUID/PGID instead" >&2
		exit 1
	fi
	if [ ! -w "$tmp_dir" ]; then
		echo "boxbox: $tmp_dir is not writable by $(id -u):$(id -g); remove --user and set PUID/PGID instead" >&2
		exit 1
	fi
	exec "$program" "$@"
fi

if [ "$mode" = "root" ]; then
	# NAS mode needs root to switch identities, but the supervisor needs only
	# SETUID and SETGID. Drop the CHOWN, DAC_OVERRIDE and SETPCAP the default
	# service grants for volume repair. SETPCAP is required because a
	# capability bounding set can only shrink with it; the server verifies the
	# result before running.
	exec setpriv \
		--bounding-set=-all,+setuid,+setgid \
		--inh-caps=-all \
		--ambient-caps=-all \
		--no-new-privs \
		"$program" "$@"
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

# The owner marker records a completed recursive chown. It is written only
# after chown succeeds, so a partial failure (for example on a read-only bind
# mount) retries the whole tree on the next start instead of trusting the top
# directory's owner alone. Rewriting every file on each restart is expensive
# for large data volumes.
#
# -h changes a symlink itself instead of the root-owned file it points at, so
# a stale link in a writable directory cannot redirect the root chown.
owner="$uid:$gid"
for dir in "$data_dir" "$tmp_dir"; do
	mkdir -p "$dir"
	marker="$dir/.boxbox-owner"
	if [ -f "$marker" ] && [ ! -L "$marker" ] &&
		[ "$(cat "$marker")" = "$owner" ] &&
		[ "$(stat -c '%u:%g' "$dir")" = "$owner" ]; then
		continue
	fi
	chown -R -h "$owner" "$dir"
	rm -f -- "$marker"
	printf '%s\n' "$owner" >"$marker"
	chown -h "$owner" "$marker"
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
	"$program" "$@"
