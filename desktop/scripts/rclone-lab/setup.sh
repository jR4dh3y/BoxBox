#!/usr/bin/env bash
# Starts the fake Google Drive behind an HTTPS proxy, for BoxBox's rclone
# tests against a real rclone (`rclone::live_test`, which is ignored unless
# asked for). Needs openssl, python3 and rclone 1.67 or later.
#
#   desktop/scripts/rclone-lab/setup.sh <work dir>
#   eval "$(desktop/scripts/rclone-lab/setup.sh <work dir> env)"
#   cargo test --release --manifest-path desktop/Cargo.toml --bin boxbox-gpui -- --ignored rclone::live_test
#
# The work dir gets a CA, a certificate for Google's API hosts, rclone
# configs (lab.conf, and enc.conf encrypted with the password "hunter2") and
# requests.log. The env lines point rclone, through BoxBox, at the fake.
set -euo pipefail
lab=$(cd "$(dirname "$0")" && pwd)
work=$(mkdir -p "${1:?work dir}" && cd "$1" && pwd)
port=47200
if [ "${2:-}" = env ]; then
  # Quoted for eval, so a work dir with spaces or shell characters stays one value.
  printf 'export BOXBOX_RCLONE_LAB=%q RCLONE_CONFIG=%q HTTPS_PROXY=%q SSL_CERT_FILE=%q\n' "$work" "$work/lab.conf" "http://127.0.0.1:$port" "$work/ca.pem"
  exit 0
fi
cd "$work"
if [ ! -f ca.pem ]; then
  openssl req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -days 30 -subj "/CN=rclone lab CA" 2>/dev/null
  openssl req -newkey rsa:2048 -nodes -keyout leaf.key -out leaf.csr -subj "/CN=www.googleapis.com" 2>/dev/null
  printf "subjectAltName=DNS:www.googleapis.com,DNS:oauth2.googleapis.com,DNS:docs.google.com,DNS:content.googleapis.com\nextendedKeyUsage=serverAuth\n" > leaf.ext
  openssl x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out leaf.pem -days 30 -extfile leaf.ext 2>/dev/null
fi
[ -f big.md5 ] || python3 "$lab/fakedrive.py" "$work" 0 digest > big.md5
token='{"access_token":"lab-access","token_type":"Bearer","refresh_token":"lab-refresh","expiry":"2099-01-01T00:00:00Z"}'
cat > lab.conf <<EOF
[Personal Drive]
type = drive
scope = drive.readonly
token = $token

[scoped]
type = drive
root_folder_id = fDocs
token = $token

[photos]
type = s3
provider = AWS
EOF
cp lab.conf enc.conf
RCLONE_CONFIG=$work/enc.conf rclone config encryption set --password-command "echo hunter2" < /dev/null > /dev/null 2>&1
rm -f big-delay
: > requests.log
pkill -f "fakedrive.py $work" || true
nohup python3 "$lab/fakedrive.py" "$work" "$port" > fake.out 2>&1 &
for _ in $(seq 50); do (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null && break; sleep 0.1; done
echo "fake Google Drive on 127.0.0.1:$port"
