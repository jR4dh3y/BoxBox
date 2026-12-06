#!/bin/sh
# Verifies the container entrypoint at its real boundary: it must repair a
# custom data directory and /tmp/boxbox, run the server as PUID/PGID with the
# requested supplementary groups and no capabilities, and keep NAS mode root
# with only SETUID/SETGID.
set -eu

image=${1:?usage: $0 IMAGE}
root=$(mktemp -d)
name=boxbox-entrypoint-${root##*/}
nas_name=boxbox-nas-entrypoint-${root##*/}

cleanup() {
	docker rm -fv "$name" "$nas_name" >/dev/null 2>&1 || true
	# Container-owned markers and directories may not be removable by the host
	# user, so empty the bind mount as root before removing it.
	docker run --rm --network none -v "$root:/cleanup" --entrypoint /bin/sh "$image" \
		-ec 'find /cleanup -mindepth 1 -delete'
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

for help_flag in --help -h; do
	usage=$(docker run --rm --network none "$image" --config /missing.yaml "$help_flag" 2>&1) || {
		printf '%s\n' "$usage" >&2
		exit 1
	}
	printf '%s\n' "$usage" | check "$help_flag prints usage and exits successfully" \
		grep -q '^Usage of /app/server:'
done

mkdir -p "$root/state" "$root/tmp" "$root/links" "$root/reference" "$root/nas-data" "$root/nas-tmp"
ln -s /state "$root/links/state"
printf '%s\n' 'test fixture' >"$root/reference/sentinel"
ln -s /reference/sentinel "$root/state/reference"
ln -s /reference/sentinel "$root/state/.boxbox-owner"
touch "$root/state/existing"

docker run --rm --network none -v "$root/reference:/reference" -v "$root/state:/state" \
	--entrypoint /bin/sh "$image" -ec 'chown 0:0 /reference/sentinel && chmod 0700 /state'

cat >"$root/config.yaml" <<'YAML'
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

docker run -d --network none --name "$name" \
	--cap-drop ALL \
	--cap-add CHOWN \
	--cap-add DAC_OVERRIDE \
	--cap-add SETUID \
	--cap-add SETGID \
	--cap-add SETPCAP \
	--security-opt no-new-privileges:true \
	--group-add 2345 \
	-e CONFIG_PATH=/app/config.yaml \
	-e BOXBOX_DATA_DIR=./links/state \
	-e PUID=1234 \
	-e PGID=1234 \
	-e TMPDIR=/tmp/boxbox \
	-v "$root/config.yaml:/app/config.yaml:ro" \
	-v "$root/links:/app/links:ro" \
	-v "$root/reference:/reference:ro" \
	-v "$root/state:/state" \
	-v "$root/tmp:/tmp/boxbox" \
	"$image" --config /app/config.yaml >/dev/null

wait_healthy "$name" 8080
check "linked data directory target belongs to PUID/PGID" \
	[ "$(docker exec "$name" stat -c '%u:%g' /state)" = "1234:1234" ]
check "temporary directory belongs to PUID/PGID" \
	[ "$(docker exec "$name" stat -c '%u:%g' /tmp/boxbox)" = "1234:1234" ]
check "data directory records the completed repair" \
	[ "$(docker exec "$name" cat /state/.boxbox-owner)" = "1234:1234" ]
check "ownership repair leaves the inner links' target and contents alone" \
	[ "$(docker exec "$name" stat -c '%u:%g' /reference/sentinel)" = "0:0" ]
check "the original marker link target still has its content" \
	[ "$(docker exec "$name" cat /reference/sentinel)" = "test fixture" ]
check "server runs with PUID" [ "$(process_field "$name" Uid: 2)" = "1234" ]
check "server runs with PGID" [ "$(process_field "$name" Gid: 2)" = "1234" ]
check "server keeps the requested supplementary group" \
	[ "$(process_field "$name" Groups: 2)" = "2345" ]
check "server retains no capabilities" \
	[ "$(process_field "$name" CapEff: 2)" = "0000000000000000" ]

# A different identity must invalidate the marker and re-own both directories.
docker rm -f "$name" >/dev/null
docker run -d --network none --name "$name" \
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

wait_healthy "$name" 8080
check "changed PUID/PGID re-owns the data directory" \
	[ "$(docker exec "$name" stat -c '%u:%g' /state)" = "1235:1236" ]
check "changed PUID/PGID re-owns existing files" \
	[ "$(docker exec "$name" stat -c '%u:%g' /state/existing)" = "1235:1236" ]
check "changed PUID/PGID re-owns the temporary directory" \
	[ "$(docker exec "$name" stat -c '%u:%g' /tmp/boxbox)" = "1235:1236" ]
check "data directory records the new identity" \
	[ "$(docker exec "$name" cat /state/.boxbox-owner)" = "1235:1236" ]

docker rm -f "$name" >/dev/null

for data_dir in /app/links/state /app/links/state/new; do
	docker run -d --network none --name "$name" \
		--user 1235:1236 \
		-e BOXBOX_DATA_DIR="$data_dir" \
		-v "$root/config.yaml:/app/config.yaml:ro" \
		-v "$root/links:/app/links:ro" \
		-v "$root/state:/state" \
		-v "$root/tmp:/tmp/boxbox" \
		"$image" --config /app/config.yaml >/dev/null
	wait_healthy "$name" 8080
	check "--user can use $data_dir with the configured identity" \
		[ "$(process_field "$name" Uid: 2)" = "1235" ]
	check "--user owns the data directory" \
		[ "$(docker exec "$name" stat -Lc '%u:%g' "$data_dir")" = "1235:1236" ]
	check "--user keeps no capabilities" \
		[ "$(process_field "$name" CapEff: 2)" = "0000000000000000" ]
	docker rm -f "$name" >/dev/null
done

docker run -d --network none --name "$name" \
	-v "$root/config.yaml:/app/config.yaml:ro" -v /data -v /tmp/boxbox \
	"$image" --config /app/config.yaml >/dev/null
wait_healthy "$name" 8080
check "default server UID is 10001" [ "$(process_field "$name" Uid: 2)" = "10001" ]
check "default server GID is 10001" [ "$(process_field "$name" Gid: 2)" = "10001" ]
docker rm -fv "$name" >/dev/null

# NAS mode expects the service identity to own the writable directories; the
# entrypoint deliberately leaves them unchanged.
docker run --rm --network none -v "$root/nas-data:/data" -v "$root/nas-tmp:/tmp/boxbox" \
	--entrypoint /bin/sh "$image" -ec 'chown 10001:10001 /data /tmp/boxbox'

start_nas() {
	docker run -d --network none --name "$nas_name" \
		--cap-drop ALL --cap-add SETUID --cap-add SETGID "$@" \
		--security-opt no-new-privileges:true \
		-v "$root/nas.yaml:/app/config.yaml:ro" \
		-v "$root/nas-data:/data" \
		-v "$root/nas-tmp:/tmp/boxbox" \
		"$image" --config /app/config.yaml >/dev/null
	wait_healthy "$nas_name" 18081
	check "NAS leaves the data directory ownership unchanged" \
		[ "$(docker exec "$nas_name" stat -c '%u:%g' /data)" = "10001:10001" ]
	check "NAS leaves the temporary directory ownership unchanged" \
		[ "$(docker exec "$nas_name" stat -c '%u:%g' /tmp/boxbox)" = "10001:10001" ]
	check "NAS supervisor stays root" [ "$(process_field "$nas_name" Uid: 2)" = "0" ]
	check "NAS supervisor keeps only SETUID/SETGID" \
		[ "$(process_field "$nas_name" CapEff: 2)" = "00000000000000c0" ]
	check "NAS supervisor bounding set keeps only SETUID/SETGID" \
		[ "$(process_field "$nas_name" CapBnd: 2)" = "00000000000000c0" ]
	docker rm -f "$nas_name" >/dev/null
}

start_nas --cap-add CHOWN --cap-add DAC_OVERRIDE --cap-add SETPCAP
start_nas
