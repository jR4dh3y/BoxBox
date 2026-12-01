#!/bin/sh
# Verifies the container entrypoint at its real boundary: it must repair a
# custom data directory and /tmp/boxbox, run the server as PUID/PGID with the
# requested supplementary groups and no capabilities, and keep NAS mode root
# with only SETUID/SETGID.
set -eu

image=${1:?usage: $0 IMAGE}
root=$(mktemp -d)
name=boxbox-entrypoint-test
nas_name=boxbox-nas-entrypoint-test

cleanup() {
	docker rm -f "$name" "$nas_name" >/dev/null 2>&1 || true
	# Container-owned markers and directories may not be removable by the host
	# user, so empty the bind mount as root before removing it.
	docker run --rm -v "$root:/cleanup" alpine sh -c 'rm -rf /cleanup/*' >/dev/null 2>&1 || true
	rm -rf "$root"
}
trap cleanup EXIT

check() {
	description=$1
	shift
	if "$@"; then
		echo "PASS $description"
	else
		echo "FAIL $description" >&2
		exit 1
	fi
}

wait_healthy() {
	container=$1
	port=$2
	tries=0
	until docker exec "$container" wget -qO- "http://127.0.0.1:$port/health" 2>/dev/null | grep -q ok; do
		tries=$((tries + 1))
		if [ "$tries" -ge 30 ]; then
			docker logs "$container" >&2
			echo "FAIL $container did not become healthy" >&2
			exit 1
		fi
		sleep 1
	done
}

process_field() {
	container=$1
	field=$2
	column=$3
	docker exec "$container" awk -v field="$field" -v column="$column" \
		'$1 == field { print $column }' /proc/1/status
}

mkdir -p "$root/state" "$root/tmp" "$root/nas-data" "$root/nas-tmp"

cat >"$root/config.yaml" <<'YAML'
port: 18080
host: 127.0.0.1
jwt_secret: "entrypoint-test-secret-entrypoint-test"
users:
  admin: "$2a$10$N9qo8uLOickgx2ZMRZoMyeIjZAgcfl7p92ldGxad68LJZdL17lhWy"
mount_points:
  - name: "test"
    path: "/tmp/boxbox"
YAML

cat >"$root/nas.yaml" <<'YAML'
port: 18081
host: 127.0.0.1
jwt_secret: "entrypoint-test-secret-entrypoint-test"
users:
  admin: "$2a$10$N9qo8uLOickgx2ZMRZoMyeIjZAgcfl7p92ldGxad68LJZdL17lhWy"
mount_points:
  - name: "test"
    path: "/tmp/boxbox"
nas:
  identities:
    admin: { uid: 3000, gid: 3000 }
YAML

docker run -d --name "$name" \
	--cap-drop ALL \
	--cap-add CHOWN \
	--cap-add DAC_OVERRIDE \
	--cap-add SETUID \
	--cap-add SETGID \
	--cap-add SETPCAP \
	--security-opt no-new-privileges:true \
	--group-add 2345 \
	-e CONFIG_PATH=/app/config.yaml \
	-e BOXBOX_DATA_DIR=/state \
	-e PUID=1234 \
	-e PGID=1234 \
	-e TMPDIR=/tmp/boxbox \
	-v "$root/config.yaml:/app/config.yaml:ro" \
	-v "$root/state:/state" \
	-v "$root/tmp:/tmp/boxbox" \
	"$image" --config /app/config.yaml >/dev/null

wait_healthy "$name" 18080
check "custom data directory belongs to PUID/PGID" \
	[ "$(stat -c '%u:%g' "$root/state")" = "1234:1234" ]
check "temporary directory belongs to PUID/PGID" \
	[ "$(stat -c '%u:%g' "$root/tmp")" = "1234:1234" ]
check "data directory records the completed repair" \
	[ "$(docker exec "$name" cat /state/.boxbox-owner)" = "1234:1234" ]
check "server runs with PUID" [ "$(process_field "$name" Uid: 2)" = "1234" ]
check "server runs with PGID" [ "$(process_field "$name" Gid: 2)" = "1234" ]
check "server keeps the requested supplementary group" \
	docker exec "$name" awk '$1 == "Groups:" { for (i = 2; i <= NF; i++) if ($i == 2345) found = 1 } END { exit(found ? 0 : 1) }' /proc/1/status
check "server retains no capabilities" \
	[ "$(process_field "$name" CapEff: 2)" = "0000000000000000" ]

# A different identity must invalidate the marker and re-own both directories.
docker rm -f "$name" >/dev/null
docker run -d --name "$name" \
	--cap-drop ALL \
	--cap-add CHOWN \
	--cap-add DAC_OVERRIDE \
	--cap-add SETUID \
	--cap-add SETGID \
	--cap-add SETPCAP \
	--security-opt no-new-privileges:true \
	-e CONFIG_PATH=/app/config.yaml \
	-e BOXBOX_DATA_DIR=/state \
	-e PUID=1235 \
	-e PGID=1236 \
	-v "$root/config.yaml:/app/config.yaml:ro" \
	-v "$root/state:/state" \
	-v "$root/tmp:/tmp/boxbox" \
	"$image" --config /app/config.yaml >/dev/null

wait_healthy "$name" 18080
check "changed PUID/PGID re-owns the data directory" \
	[ "$(stat -c '%u:%g' "$root/state")" = "1235:1236" ]
check "changed PUID/PGID re-owns the temporary directory" \
	[ "$(stat -c '%u:%g' "$root/tmp")" = "1235:1236" ]
check "data directory records the new identity" \
	[ "$(docker exec "$name" cat /state/.boxbox-owner)" = "1235:1236" ]

docker rm -f "$name" >/dev/null

# `--user` must still work when the operator already owns a custom data
# directory, without requiring an unused /data volume.
mkdir -p "$root/user-state" "$root/user-tmp"
docker run --rm -v "$root/user-state:/state" -v "$root/user-tmp:/tmp/boxbox" \
	alpine chown 1234:1234 /state /tmp/boxbox

docker run -d --name "$name" \
	--user 1234:1234 \
	-e CONFIG_PATH=/app/config.yaml \
	-e BOXBOX_DATA_DIR=/state \
	-v "$root/config.yaml:/app/config.yaml:ro" \
	-v "$root/user-state:/state" \
	-v "$root/user-tmp:/tmp/boxbox" \
	"$image" --config /app/config.yaml >/dev/null

wait_healthy "$name" 18080
check "--user runs with the configured identity" [ "$(process_field "$name" Uid: 2)" = "1234" ]
check "--user keeps no capabilities" \
	[ "$(process_field "$name" CapEff: 2)" = "0000000000000000" ]

docker rm -f "$name" >/dev/null

# NAS mode expects the service identity to own the writable directories; the
# entrypoint deliberately leaves them unchanged.
docker run --rm -v "$root/nas-data:/data" -v "$root/nas-tmp:/tmp/boxbox" \
	alpine chown 10001:10001 /data /tmp/boxbox

docker run -d --name "$nas_name" \
	--cap-drop ALL \
	--cap-add CHOWN \
	--cap-add DAC_OVERRIDE \
	--cap-add SETUID \
	--cap-add SETGID \
	--cap-add SETPCAP \
	--security-opt no-new-privileges:true \
	-e CONFIG_PATH=/app/config.yaml \
	-v "$root/nas.yaml:/app/config.yaml:ro" \
	-v "$root/nas-data:/data" \
	-v "$root/nas-tmp:/tmp/boxbox" \
	"$image" --config /app/config.yaml >/dev/null

wait_healthy "$nas_name" 18081
check "NAS mode leaves the data directory ownership unchanged" \
	[ "$(stat -c '%u:%g' "$root/nas-data")" = "10001:10001" ]
check "NAS mode leaves the temporary directory ownership unchanged" \
	[ "$(stat -c '%u:%g' "$root/nas-tmp")" = "10001:10001" ]
check "NAS supervisor stays root" [ "$(process_field "$nas_name" Uid: 2)" = "0" ]
check "NAS supervisor keeps only SETUID/SETGID" \
	[ "$(process_field "$nas_name" CapEff: 2)" = "00000000000000c0" ]
check "NAS supervisor bounding set keeps only SETUID/SETGID" \
	[ "$(process_field "$nas_name" CapBnd: 2)" = "00000000000000c0" ]
