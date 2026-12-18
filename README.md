<p align="center">
  <img src="frontend/static/logo-boxbox-3d.svg" alt="BoxBox logo" width="140">
</p>

<h1 align="center">BoxBox</h1>

<p align="center">
  <strong>A modern, self-hosted file manager for your homelab</strong>
</p>

<p align="center">
  <a href="https://github.com/jR4dh3y/BoxBox/releases/latest"><img src="https://img.shields.io/github/v/release/jR4dh3y/BoxBox?style=flat-square&color=4a9eff" alt="Latest release"></a>
  <a href="https://github.com/jR4dh3y/BoxBox/releases"><img src="https://img.shields.io/github/commits-since/jR4dh3y/BoxBox/latest?style=flat-square&color=ffa500" alt="Commits since latest release"></a>
  <a href="https://repology.org/project/boxbox/versions"><img src="https://repology.org/badge/version-for-repo/aur/boxbox.svg" alt="BoxBox version on AUR"></a>
  <a href="https://github.com/jR4dh3y/BoxBox/pkgs/container/boxbox"><img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fipitio.github.io%2Fbackage%2FjR4dh3y%2FBoxBox%2Fboxbox.json&query=%24.downloads&label=docker%20pulls&style=flat-square&color=2496ED&logo=docker&logoColor=white" alt="Docker pulls"></a>
  <img src="https://img.shields.io/badge/Go-00ADD8?style=flat-square&logo=go&logoColor=white" alt="Go">
  <img src="https://img.shields.io/badge/SvelteKit-FF3E00?style=flat-square&logo=svelte&logoColor=white" alt="SvelteKit">
  <img src="https://img.shields.io/badge/TypeScript-3178C6?style=flat-square&logo=typescript&logoColor=white" alt="TypeScript">
  <img src="https://img.shields.io/badge/Docker-2496ED?style=flat-square&logo=docker&logoColor=white" alt="Docker">
  <img src="https://img.shields.io/badge/License-MIT-green?style=flat-square" alt="License">
  <a href="https://www.greptile.com/?utm_source=oss_badge&amp;utm_medium=readme&amp;utm_campaign=greptile_for_open_source"><img src="https://www.greptile.com/badge.svg" alt="Greptile: The War on Bugs"></a>
</p>

<p align="center">
  <a href="https://trendshift.io/repositories/47720?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-47720" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/47720/daily?language=Go" alt="jR4dh3y%2FBoxBox | Trendshift" width="250" height="55"/></a>
</p>

<p align="center">
  <a href="https://boxbox.radhey.dev">Website</a> ·
  <a href="https://boxbox.radhey.dev/download/">Downloads</a> ·
  <a href="https://boxbox.radhey.dev/docs/desktop/">Desktop app</a> ·
  <a href="https://boxbox.radhey.dev/docs/quickstart/">Quick start</a> ·
  <a href="https://boxbox.radhey.dev/docs/">Docs</a> ·
  <a href="https://github.com/jR4dh3y/BoxBox/releases">Releases</a>
</p>

BoxBox is a self-hosted file manager for homelab and NAS-style servers. It provides a browser UI for mounted Linux paths, large file and folder uploads, previews, code editing, search, share links, and background file operations.

## At a Glance

- Single Docker container: Go backend embeds a SvelteKit frontend
- Listens on port 8080
- Runs without root: the file server runs as UID and GID 10001 by default. See [Running Docker without root](docs/docker-without-root.md) and [how to choose a different runtime user](docs/docker-without-root.md#changing-the-runtime-user).
- No separate database or Redis
- Native desktop app available for Windows and Linux

`frontend/` contains the Svelte UI, `desktop/` a native Windows and Linux file manager written in Rust with GPUI, and `website/` the marketing site. The Go API stays in `backend/`. Run `bun run dev:desktop` to open the desktop app on your own files; it can also browse a BoxBox server. See [the desktop README](desktop/README.md).

<p align="center">
  <a href="https://boxbox.radhey.dev/media/boxbox-promo.mp4">
    <img src=".github/assets/promo-thumbnail.jpg" alt="Watch the 40-second BoxBox promo" width="860">
  </a>
  <br>
  <sub>Watch BoxBox in 40 seconds. Music: <a href="https://www.youtube.com/watch?v=LL9VJAljSQs">“the kill 2” by Lex Amarni &amp; 2muchmotion</a>.</sub>
</p>

## Windows desktop install

Once accepted into WinGet, install with `winget install Radhey.BoxBox`. To install from this repository's Scoop bucket:

```powershell
scoop bucket add boxbox https://github.com/jR4dh3y/BoxBox
scoop install boxbox/boxbox
```

See the [desktop guide](docs/desktop.md) for manual installation and system requirements.

## Community mentions

- [MadeWithSvelte](https://x.com/MadeWithSvelte/status/2079891741117669698) featured BoxBox as a self-hosted file manager built with Svelte.
- [Golang News](https://x.com/golangch/status/2063543496431280460) shared BoxBox with the Go community.

## Features

- Browse multiple configured mount points from one responsive web UI (desktop and phones), with drives and folder shortcuts (places) listed separately, configurable date formats (including ISO), optional timestamps in List view, and dates in Grid tiles.
- Upload large files and whole folders with chunked, resumable uploads (with preparation/hashing progress) that keep nested paths intact.
- Preview images, audio, video, PDF, and documents with Quick Look (`Space`) in both the web app and desktop app, and edit text and code in the built-in Monaco editor.
- Share files and folders with expiring, revocable links that recipients open without an account. Access levels are View only, Upload only, Upload + delete, and Full access. Recipients see your wallpaper. See [Share a NAS folder with an expiring link](docs/share-nas-folder.md).
- Map each account to its own NAS user and groups, so files get the right owner. NAS mode shipped in [v0.4.0](https://github.com/jR4dh3y/BoxBox/releases/tag/v0.4.0) and is in the latest release. See [NAS users](docs/nas.md).
- Download folders as ZIP archives from the browser or a public share page.
- Copy, move, and delete files through background jobs with live WebSocket progress, and transfer files directly between the desktop app and paired servers.
- Search directories by file or folder name.
- Configure read-only mounts, users, rate limits, and allowed origins.
- Sign in through any OpenID Connect provider, alongside or instead of passwords.

## Quick Start

The preferred deployment path is Docker Compose using the published GitHub Container Registry image. No source checkout is required.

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

Generate the bcrypt value requested by `.env`, then open `http://localhost:8080` and sign in as `admin` with the plaintext password you hashed. On `v0.4.1` and later (including `latest`), you can leave the hash unset and choose the username and password on the first visit, with the setup token from the server log. For reverse proxy examples, local source builds, and update workflows, see [docs/docker.md](docs/docker.md).

## Desktop App

Get the native desktop app from the [downloads page](https://boxbox.radhey.dev/download/) or the [latest release](https://github.com/jR4dh3y/BoxBox/releases/latest):

- **Ubuntu 24.04+ and Debian 13+:** `sudo apt install ./boxbox-desktop-v<version>-amd64.deb`
- **Fedora:** `sudo dnf install ./boxbox-desktop-v<version>-x86_64.rpm`
- **Arch Linux:** `paru -S boxbox-bin`
- **Any other distro:** the AppImage, or the `linux-amd64.tar.gz` archive with its `install.sh`
- **Windows:** the portable `windows-amd64.zip`, [Scoop or WinGet](#windows-desktop-install)
- **Package repositories:** [APT for Debian and Ubuntu](packaging/apt/README.md#what-users-run) and [COPR for Fedora](packaging/rpm/README.md#one-time-copr-setup) where configured

The .deb, .rpm and AppImage also come in ARM64 builds. Linux builds need glibc 2.39 or newer. See the [desktop guide](docs/desktop.md) for details.

## Screenshots

<details>
<summary>View screenshots</summary>

<table>
  <tr>
    <td width="50%"><img src=".github/assets/screenshot-browse.jpg" alt="Browsing a photos folder in grid view"><br><sub>Browse drives and places</sub></td>
    <td width="50%"><img src=".github/assets/screenshot-preview.jpg" alt="Image preview dialog"><br><sub>Preview without downloading</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src=".github/assets/screenshot-editor.jpg" alt="Editing docker-compose.yml in the code editor"><br><sub>Edit configs in the browser</sub></td>
    <td width="50%"><img src=".github/assets/screenshot-share-modal.jpg" alt="Share dialog for a folder"><br><sub>Create share links per file or folder</sub></td>
  </tr>
  <tr>
    <td colspan="2"><img src=".github/assets/screenshot-share-page.jpg" alt="Public share page showing a shared folder"><br><sub>Recipients browse, preview, and download without an account</sub></td>
  </tr>
</table>

</details>

## Repository Layout

```text
backend/      Go API server and embedded frontend host
frontend/     SvelteKit application
desktop/      Native Windows and Linux file manager (Rust, GPUI)
website/      Astro marketing site
docs/         Public project documentation
scripts/      Local development helpers
Dockerfile    Unified frontend/backend production image
```

## Development

Install dependencies (`bun install --cwd frontend` and `cd backend && go mod download`), then start the web app and Go API locally with:

```bash
bun run dev
```

See [docs/development.md](docs/development.md) and [CONTRIBUTING.md](CONTRIBUTING.md) for individual service commands (`bun run dev:backend`, `bun run dev:frontend`, `bun run dev:desktop`), tests, and contribution guidelines.

## Documentation

Full documentation lives at [boxbox.radhey.dev/docs](https://boxbox.radhey.dev/docs/). Release and upgrade notes are in [docs/release-notes.md](docs/release-notes.md).

## License

MIT. See [LICENSE](LICENSE).

The promo video uses “the kill 2” by Lex Amarni & 2muchmotion. The song is credited to its artists and is not covered by the MIT license.
