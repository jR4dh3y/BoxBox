# BoxBox Documentation

BoxBox is a self-hosted file manager for homelab and NAS servers, paired with a native desktop app for Windows and Linux. The server serves a SvelteKit web app from a single Go binary, and the desktop app manages local files directly or connects to paired BoxBox servers.

## What to Read First

| Page | Use it for |
| --- | --- |
| [Quick start](quickstart.md) | Run BoxBox quickly with Docker Compose and the published GHCR image. |
| [Docker deployment](docker.md) | Deploy from GHCR with Compose, update, and check health. |
| [Docker options](docker-options.md) | Reverse proxy, single-container and source-build setups, volumes, and mount propagation. |
| [Desktop app](desktop.md) | Download, install, pair, and update the desktop app on Windows and Linux. |
| [Configuration](configuration.md) | Configure users, owners, upload limits, origins, and ports. |
| [People, storage & recovery](people-and-storage.md) | Manage people, folder grants, single-use invites, storage diagnostics, File shelf, and bounded Trash. |
| [Mount points](mounts.md) | Choose which folders BoxBox shows, and how they map into Docker. |
| [Search and gallery](search-and-gallery.md) | Index chosen folders to search inside files, browse photos by month, keep smart folders and collections, and choose who processes data. |
| [Share links](share-links.md) | Share files or folders with expiring, revocable links that need no account. |
| [Share a NAS folder](share-nas-folder.md) | Step by step: share a photo folder for 7 days, view only, then revoke the link. |
| [Running Docker without root](docker-without-root.md) | BoxBox runs as UID `10001` by default. Pick another user with `PUID` and `PGID`. |
| [NAS users](nas.md) | Read and write as each person's own NAS user, so files get the right owner. Available since `v0.4.0`. |
| [Security](security.md) | Harden credentials, mounted paths, reverse proxy, and network exposure. |
| [Troubleshooting](troubleshooting.md) | Diagnose startup and sign-in problems. |
| [Files and sharing problems](troubleshooting-files.md) | Diagnose mount, upload, preview, share link, and WebSocket problems. |
| [Release notes](release-notes.md) | See what changed in each release and how to upgrade. |
| [Comparison](comparison.md) | Compare BoxBox with FileBrowser, Filestash, and Nextcloud. |
| [API reference](api.md) | Use the REST, streaming, and WebSocket endpoints directly. |
| [Architecture](architecture.md) | Understand the Go backend, Svelte frontend, and embedded static deployment. |
| [Development](development.md) | Run the backend, frontend, desktop app, and website locally. |
| [Testing and CI](testing.md) | Test and validate changes, and see how CI picks checks. |
| [Release workflow](release.md) | Use test branches, test GHCR images, and stable tags. |

## Desktop

The [desktop app guide](desktop.md) covers Windows and Linux downloads, runtime libraries, native file operations, pairing, and updates. Local use does not require server credentials or Docker. The credentials below apply to the separately deployed server.

## Current Runtime Facts

- The production image is a single container. In standard mode the server runs as non-root UID and GID `10001` by default; see [Running Docker without root](docker-without-root.md).
- The preferred deployment is Docker Compose pulling `ghcr.io/jr4dh3y/boxbox`.
- The server listens on port `8080` by default (it was `80` before `v0.3.0`).
- The frontend static build is embedded into the Go binary.
- API routes live under `/api/v1`; `/health` is also available at the root.
- Mount points are configured in `config.yaml` and can be customized by binding another config file to `/app/config.yaml`.
- Share links and stored wallpapers live in the data directory (`/data` in the container), as do the search catalog (`catalog/`) and gallery thumbnails (`thumbnails/`).
- Environment overrides use the `BOXBOX_` prefix, for example `BOXBOX_JWT_SECRET` and `BOXBOX_USERS_admin`.

## Required Credentials

BoxBox refuses to start without a user, a bcrypt password hash, and a JWT secret of at least 32 bytes (on `v0.4.1` and later, `BOXBOX_USERS_admin` is optional—you can create the first account in the browser using the setup token logged at startup):

```bash
BOXBOX_JWT_SECRET="$(openssl rand -base64 32)"
BOXBOX_USERS_admin='paste-a-bcrypt-hash-here'
```

Generate the hash with `htpasswd -bnBC 12 admin 'your-password' | cut -d: -f2`.

## Scope

BoxBox is intentionally a focused file manager. Share links let you hand a file or folder to someone without an account (see [Share a NAS folder with an expiring link](share-nas-folder.md)), but BoxBox is not a multi-tenant cloud storage platform, media server, or identity provider. Keep deployments private, use a reverse proxy with TLS when exposed beyond localhost, and mount only the directories you actually need.
