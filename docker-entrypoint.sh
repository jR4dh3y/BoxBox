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
# resolve the same configuration as the server. The report is the init mode
# and data directory, or just "help" if the server already printed usage.
init="$(
	"$program" --print-init "$@"
)" || {
	echo "boxbox: $program --print-init could not read the configuration; check the command and configuration errors above" >&2
	exit 1
}
if [ "$init" = "help" ]; then
	exit 0
fi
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

case "$mode" in
	root|drop) ;;
	*)
		echo "boxbox: unexpected init mode '$mode'" >&2
		exit 1
		;;
esac

if [ "$(id -u)" -ne 0 ]; then
	if [ "$mode" = "root" ]; then
		echo "boxbox: NAS mode must start as root; remove --user and run the image as root" >&2
		exit 1
	fi
	# The server creates and checks storage with the caller's permissions.
	exec "$program" "$@"
fi

if [ "$mode" = "root" ]; then
	# Existing NAS deployments can already limit the bounding set to SETUID
	# and SETGID (0xc0). SETPCAP is needed only to drop additional capabilities.
	set -- --inh-caps=-all --ambient-caps=-all --no-new-privs "$program" "$@"
	if [ "$(awk '$1 == "CapBnd:" { print $2 }' /proc/self/status)" != 00000000000000c0 ]; then
		set -- --bounding-set=-all,+setuid,+setgid "$@"
	fi
	exec setpriv "$@"
fi

uid="${PUID:-10001}"
gid="${PGID:-10001}"

/usr/local/bin/docker-storage "$uid" "$gid" "$data_dir" /tmp/boxbox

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
