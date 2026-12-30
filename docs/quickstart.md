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

Open `http://localhost:8080`. If you configured `BOXBOX_USERS_admin`, sign in as `admin` with the password used to generate the hash. Otherwise choose **Get started** and create the owner account.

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

After you create an owner account, BoxBox opens **Server storage**. Check your drives, choose **Rescan** to refresh them, or expand **Missing a drive?** for permissions and Docker bind checks.

In **Invite people**, choose **Invite** beside a mapped NAS username or enter a new user ID and role. The recipient chooses a display name, avatar and password. Copy each link before leaving setup. Members see their granted folders when they sign in.

**Download BoxBox** offers the Windows and Linux apps. Choose **Finish** to open Drives. The browser remembers completion for each account. To change storage or access later, open **Settings → Account**.

BoxBox Desktop opens directly into files. Use **Add location** in its sidebar to pair a server, connect Google Drive or add an S3-compatible bucket.
