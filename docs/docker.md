# Docker Deployment

BoxBox builds into one container: Bun compiles the SvelteKit frontend, Go embeds those static files, and the runtime image starts one HTTP server on port `8080`.

## Prerequisites

- Docker 24+ or a recent Docker Engine.
- Docker Compose v2 if using `docker-compose.yml`.
- A Linux host if you want accurate system drive discovery and mount propagation.

## Deploy to ZopDay

[Open BoxBox in ZopDay](https://zop.dev/zopday/app/deploy?image=ghcr.io%2Fjr4dh3y%2Fboxbox%3Av0.4.2&port=8080&name=boxbox&env=BOXBOX_JWT_SECRET%3D&cpu=250m&memory=512Mi&utm_source=github&utm_medium=one_click&utm_content=boxbox) to start with the tested `ghcr.io/jr4dh3y/boxbox:v0.4.2` image, 0.25 vCPU and 512 MiB of memory. Choose a deployment that supports persistent volumes and configure it before starting the container.

1. Use the container port `8080` and a single replica. For an HTTP health check, use `/health`.
2. Generate a private value locally with `openssl rand -hex 32`. Fill the blank `BOXBOX_JWT_SECRET` in ZopDay with this value and mark it as a secret. Keep it across restarts and out of the deploy URL.
3. Mount separate persistent volumes at `/data` for account and application state and `/home/user` for your files. Grant the container user (UID and GID `10001` by default) write access to both. Create the usual home subfolders you want to use, such as `Documents` and `Downloads`.
4. Deploy, then open the HTTPS address and enter the `setup_token` printed in the first startup logs to create your account.

The cloud container can only browse files you make available to it. To serve a folder on your own machine, use Docker Compose below.

## Preferred Deployment

Deploy BoxBox with Docker Compose using the published GitHub Container Registry image. This is the recommended path for servers because it does not require cloning the repository and keeps updates simple.

Download the deployment files, edit the environment, then start the published image:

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

Set these values in `.env` before starting:

```env
BOXBOX_JWT_SECRET=generate-a-long-random-secret
BOXBOX_USERS_admin='$2b$12$paste-generated-hash-here'
HOST_PORT=8080
# Optional: defaults to the HOME of the user running docker compose.
# HOME_PATH=/home/your-user
# Optional: point sidebar shortcuts somewhere other than HOME_PATH/<Folder>.
# DOWNLOADS_PATH=/mnt/downloads
# The server runs as this identity.
PUID=10001
PGID=10001
BOXBOX_IMAGE=ghcr.io/jr4dh3y/boxbox:v0.4.0
```

Generate the password hash with `htpasswd -bnBC 12 admin 'your-password' | cut -d: -f2`. Keep the hash single-quoted because bcrypt hashes contain `$`. On `v0.4.1` and later (including `latest`), you can leave users unset and the first visit to `http://localhost:8080` asks for a username, a password, and the setup token printed in the server log (`docker compose logs boxbox | grep setup_token`).

For images through `v0.4.0`, Compose uses `PUID` and `PGID` to set the container user directly. If you change these IDs, stop the service and initialize both managed volumes before starting it:

```bash
docker compose stop boxbox
docker compose run --rm --no-deps --user 0:0 --entrypoint /bin/sh boxbox \
  -ec 'chown -Rh "$PUID:$PGID" /data /tmp/boxbox'
```

Use this command with the standard volume paths. If you set a custom data directory, initialize that dedicated directory in place of `/data`. [Build the image from source](docker-options.md#local-source-builds) to enable automatic ownership repair before a supporting release is published.

Open `http://localhost:8080`, or use the host and port you configured with `HOST_PORT`.

## Published Images

Release images are published to GitHub Container Registry:

```bash
docker pull ghcr.io/jr4dh3y/boxbox:v0.4.0
```

Stable release tags update `latest`. Prerelease tags such as `v0.4.0-rc.1` publish versioned images without moving `latest`, nightly builds publish to the dedicated `boxbox-nightly` package, and test branch images publish under branch-scoped tags in the `boxbox-branch` package, such as `ghcr.io/jr4dh3y/boxbox-branch:branch-test-my-change`.

See [Release workflow](release.md) for the full test-branch and stable-release process.

If you are upgrading an older deployment that still uses `FM_*`, `filemanager`, or `filemanager-*` names, see the `v0.2.0` notes in [Release notes](release-notes.md#v0-2-0-upgrade-notes). The `scripts/check-0.2-migration.sh` helper is check-only and prints the manual changes without editing files or Docker volumes.

For a reverse proxy, a single `docker run` container, local source builds, volumes and mount propagation, see [Docker options](docker-options.md).

## Updating

Before pulling an update, compare your `docker-compose.yml` with the target release's Compose file and update the `BOXBOX_IMAGE` pin in your `.env` to that published tag. Keep your existing credentials, paths, ports, and volume names.

When switching to an image with automatic ownership repair, copy the updated environment and capability settings into your Compose service. If you set a custom `user:` override, copy its UID and GID into `PUID` and `PGID` before removing the override. Set `BOXBOX_USER=0:0` to enable repair with the new image, or retain your custom `user:` override and manage volume ownership yourself.

```bash
docker compose pull
docker compose up -d
```

For `v0.2.0`, old `FM_*` environment variables still work as deprecated aliases, but rename them to `BOXBOX_*`. `BOXBOX_*` values take precedence when both are set.

For local source builds:

```bash
git pull
docker build --no-cache --build-arg BOXBOX_VERSION="$(sh scripts/server-version.sh)" -t boxbox:local .
docker compose up -d
```

For a `docker run` deployment:

```bash
docker pull ghcr.io/jr4dh3y/boxbox:v0.4.0
docker stop boxbox
docker rm boxbox
# Re-run the docker run command with the same volumes and env values.
```

Read the [release notes](release-notes.md) for current changes; if upgrading from `v0.3.0` or earlier, also check the session-registry guidance in the [v0.3.1 security notes](release-notes.md#v0-3-1-security-release).

## Health and Logs

```bash
curl http://localhost:8080/health
docker compose ps
docker compose logs -f boxbox
```

The health response is:

```json
{"status":"ok"}
```

## Permission Notes

The BoxBox server runs without root by default. For the default user and how to pick another one, see [Running Docker without root](docker-without-root.md).

In standard mode, when an image with automatic ownership repair starts its entrypoint as root, it gives the configured data directory (`data_dir` or `BOXBOX_DATA_DIR`, `/data` by default) and `/tmp/boxbox` to `PUID` and `PGID`, then drops privileges. This supports a custom identity on fresh volumes and works with a custom data directory in place of `/data`. NAS mode skips ownership repair and uses its own [service identity and file permissions](nas.md#file-permissions-for-boxbox-itself).

Use the image's default entrypoint for BoxBox. Overriding it can leave the server running as root. If you explicitly set `--user` or Compose `user:`, Docker starts BoxBox as that user and you manage the volume permissions.

After a successful recursive ownership repair, the entrypoint writes `.boxbox-owner` in each directory with the identity it applied. It skips the recursive walk on later starts while that marker and the top directory both match, and repeats it if a previous walk failed partway.

The entrypoint follows the configured data path to its directory and skips symlink targets inside it. Use dedicated directories for storage and keep the configured data path under administrator control. Grant `PUID` and `PGID` read and write access to file mounts such as `/home/user` and `/media` separately.

If each person on your NAS owns their own folders, [NAS users](nas.md) lets BoxBox act as each person instead of one shared identity.
