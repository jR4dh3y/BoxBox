# Quick Start

Use this page to get BoxBox running quickly with Docker Compose and the published GitHub Container Registry image. This is the preferred deployment path and does not require cloning the repository. For the full deployment reference, see [Docker deployment](docker.md).

## Quick Install with Compose

```bash
mkdir -p boxbox
cd boxbox

curl -fsSLO https://raw.githubusercontent.com/jR4dh3y/BoxBox/master/docker-compose.yml
curl -fsSLO https://raw.githubusercontent.com/jR4dh3y/BoxBox/master/.env.example
mkdir -p backend
curl -fsSL https://raw.githubusercontent.com/jR4dh3y/BoxBox/master/backend/config.yaml -o backend/config.yaml

cp .env.example .env
$EDITOR .env

docker compose pull
docker compose up -d
```

Open `http://localhost:8080` and sign in as `admin` with the plaintext password used to generate `BOXBOX_USERS_admin`.

For a single-container `docker run` command or local source build, use the separate alternatives in [Docker deployment](docker.md).

## Required Edits

Before starting a reachable deployment, change at least:

```bash
BOXBOX_JWT_SECRET="$(openssl rand -base64 32)"
BOXBOX_USERS_admin='paste-a-bcrypt-hash-here'
HOST_PORT=8080
```

Generate the hash with `htpasswd -bnBC 12 admin 'your-password' | cut -d: -f2`. Keep hashes single-quoted in `.env` so Docker Compose treats `$` literally. On images newer than `v0.4.0`, such as nightly or a source build, `BOXBOX_USERS_admin` is optional: leave it unset and choose the password in the browser. Whoever opens an unset setup page first sets the password, so keep the server unreachable by others or set `BOXBOX_SETUP_TOKEN` until setup is done.

Also edit `backend/config.yaml` if you want to expose different paths. The default sidebar folders map to `$HOME/Desktop`, `$HOME/Downloads`, and the other standard home folders unless you set `HOME_PATH`; override `DESKTOP_PATH`, `DOWNLOADS_PATH`, `DOCUMENTS_PATH`, `MUSIC_PATH`, `PICTURES_PATH`, or `VIDEOS_PATH` in `.env` to point one shortcut somewhere custom.

## Open BoxBox

For the quick install above, open:

```text
http://localhost:8080
```
