# BoxBox Documentation

BoxBox is a self-hosted file manager for homelab and NAS servers, paired with a native desktop app for Windows and Linux. The server serves a SvelteKit web app from a single Go binary, and the desktop app manages local files directly or connects to paired BoxBox servers.

## What to Read First

| Page | Use it for |
| --- | --- |
| [Quick start](quickstart.md) | Run BoxBox quickly with Docker Compose and the published GHCR image. |
| [Docker deployment](docker.md) | Deploy from GHCR with Compose, update, and check health. |
| [Docker options](docker-options.md) | Reverse proxy, single-container and source-build setups, volumes, and mount propagation. |
| [Desktop app](desktop.md) | Download, install, pair, and update the desktop app on Windows and Linux. |
| [Configuration](configuration.md) | Configure users, upload limits, origins, and ports. |
| [Mount points](mounts.md) | Choose which folders BoxBox shows, and how they map into Docker. |
| [NAS users](nas.md) | Read and write as each person's own NAS user, so files get the right owner. |
| [Security](security.md) | Harden credentials, mounted paths, reverse proxy, and network exposure. |
| [Troubleshooting](troubleshooting.md) | Diagnose startup and sign-in problems. |
| [Files and sharing problems](troubleshooting-files.md) | Diagnose mount, upload, preview, share link, and WebSocket problems. |
| [Release notes](release-notes.md) | See what changed in each release and how to upgrade. |
| [API reference](api.md) | Use the REST, streaming, and WebSocket endpoints directly. |
| [Architecture](architecture.md) | Understand the Go backend, Svelte frontend, and embedded static deployment. |
| [Development](development.md) | Run the backend, frontend, desktop app, and website locally. |
| [Testing and CI](testing.md) | Test and validate changes, and see how CI picks checks. |
| [Release workflow](release.md) | Use test branches, test GHCR images, and stable tags. |

## Desktop

The [desktop app guide](desktop.md) covers Windows and Linux downloads, runtime libraries, native file operations, pairing, and updates. Local use does not require server credentials or Docker. The credentials below apply to the separately deployed server.

## Current Runtime Facts

- The production image is a single container.
- The preferred deployment is Docker Compose pulling `ghcr.io/jr4dh3y/boxbox`.
- The server listens on port `8080` by default (it was `80` before `v0.3.0`).
- The frontend static build is embedded into the Go binary.
- API routes live under `/api/v1`; `/health` is also available at the root.
- Mount points are configured in `config.yaml` and can be customized by binding another config file to `/app/config.yaml`.
- Share links and stored wallpapers live in the data directory (`/data` in the container).
- Environment overrides use the `BOXBOX_` prefix, for example `BOXBOX_JWT_SECRET` and `BOXBOX_USERS_admin`.

## Required Credentials

BoxBox refuses to start without a JWT secret of at least 32 bytes. A password hash is optional: with none set, the first browser visit chooses the username and password.

```bash
BOXBOX_JWT_SECRET="$(openssl rand -base64 32)"
```

To set the account before startup instead, add `BOXBOX_USERS_admin` with a hash from `htpasswd -bnBC 12 admin 'your-password' | cut -d: -f2`.

## Scope

BoxBox is intentionally a focused file manager. Share links let you hand a file or folder to someone without an account, but BoxBox is not a multi-tenant cloud storage platform, media server, or identity provider. Keep deployments private, use a reverse proxy with TLS when exposed beyond localhost, and mount only the directories you actually need.
