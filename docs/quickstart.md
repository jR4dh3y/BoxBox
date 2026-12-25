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

Generate the hash with `htpasswd -bnBC 12 admin 'your-password' | cut -d: -f2`. Keep hashes single-quoted in `.env` so Docker Compose treats `$` literally. On `v0.4.1` and later (including `latest`), `BOXBOX_USERS_admin` is optional: leave it unset and choose the password in the browser with the setup token printed in the server log (`docker compose logs boxbox | grep setup_token`).

Also edit `backend/config.yaml` if you want to expose different paths. The default sidebar folders map to `$HOME/Desktop`, `$HOME/Downloads`, and the other standard home folders unless you set `HOME_PATH`; override `DESKTOP_PATH`, `DOWNLOADS_PATH`, `DOCUMENTS_PATH`, `MUSIC_PATH`, `PICTURES_PATH`, or `VIDEOS_PATH` in `.env` to point one shortcut somewhere custom.

## Open BoxBox

For the quick install above, open:

```text
http://localhost:8080
```

After someone signs in, the drives page shows **Choose a starting point** once for that account: **Browse server files**, **Connect Google Drive on your computer** or **Skip for now**. The Google Drive choice explains that the BoxBox desktop app connects Google Drive on that computer, and its buttons download the desktop app for Windows (the ZIP) or Linux (the x86_64 AppImage) from the server's own release, or from the [latest release](https://github.com/jR4dh3y/BoxBox/releases/latest) on a development build. The web app does not connect Google Drive itself, and nothing Drive-related passes through the server. Each browser remembers the choice per account; **Add location** in the toolbar's **+** menu shows the card again.
