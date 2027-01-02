<p align="center">
  <img src=".github/assets/banner.png" alt="BoxBox — The file manager your homelab deserves." width="100%">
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
  <a href="https://zop.dev/zopday/app/deploy?image=ghcr.io%2Fjr4dh3y%2Fboxbox%3Av0.4.2&amp;port=8080&amp;name=boxbox&amp;env=BOXBOX_JWT_SECRET%3D&amp;cpu=250m&amp;memory=512Mi&amp;utm_source=github&amp;utm_medium=one_click&amp;utm_content=boxbox" target="_blank" rel="noopener noreferrer"><img src="https://zop.dev/deploytozopday-inkhard.svg" alt="Deploy to ZopDay" height="20"></a>
</p>

<p align="center">
  <a href="https://boxbox.radhey.dev">Website</a> ·
  <a href="https://boxbox.radhey.dev/download/">Downloads</a> ·
  <a href="https://boxbox.radhey.dev/docs/desktop/">Desktop app</a> ·
  <a href="https://boxbox.radhey.dev/docs/quickstart/">Quick start</a> ·
  <a href="https://boxbox.radhey.dev/docs/">Docs</a> ·
  <a href="https://github.com/jR4dh3y/BoxBox/releases">Releases</a>
</p>

<p align="center">
  <a href="https://trendshift.io/repositories/47720?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-47720" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/47720/daily?language=Go" alt="jR4dh3y%2FBoxBox | Trendshift" width="230" height="50"/></a>
</p>

# BoxBox

BoxBox is a self-hosted file manager for homelabs and NAS servers — a single Docker container with no separate database or Redis needed, paired with a native Windows and Linux desktop app written in Rust (GPUI).

<p align="center">
  <img src=".github/assets/showcase.png" alt="BoxBox web UI on desktop and phone" width="100%">
</p>

<table>
  <tr>
    <td align="center" width="50%">
      <a href="https://youtu.be/ypNznEyg4rw">
        <img src="website/public/media/boxbox-pass-it-on.webp" alt="Watch the 34-second BoxBox v0.5.0 promo on YouTube" width="420">
      </a>
      <br>
      <sub><b>BoxBox v0.5.0 (34s)</b> · <a href="https://youtu.be/ypNznEyg4rw">YouTube</a> · <a href="https://www.youtube.com/watch?v=0JQ9k6kcKVs">“BABY ANGEL” by NAYEON</a></sub>
    </td>
    <td align="center" width="50%">
      <a href="https://youtu.be/cv2_oNkhYI0">
        <img src="https://img.youtube.com/vi/cv2_oNkhYI0/maxresdefault.jpg" alt="Watch the 40-second BoxBox v0.3.0 promo on YouTube" width="420">
      </a>
      <br>
      <sub><b>BoxBox v0.3.0 (40s)</b> · <a href="https://youtu.be/cv2_oNkhYI0">Previous film on YouTube</a></sub>
    </td>
  </tr>
</table>

## Features

- **Browse & search:** Navigate multiple mounted drives and folder shortcuts from desktop or mobile.
- **Command palette** — Press `Ctrl+K` (`⌘K` on Mac) to find files, switch drives, open saved views or act on a selection. Use `Alt+Enter` to show a result in its folder.
- **Search inside files & gallery:** Index the folders you choose to search the words inside documents and PDFs, browse photos and videos by month, keep smart folders and collections, and rename many files at once. Search by meaning is optional and uses a model server you choose ([guide](docs/search-and-gallery.md)).
- **Resumable uploads:** Upload large files and whole folders in chunks without losing nested paths.
- **Preview & edit:** Quick Look (`Space`) for media, PDFs, and documents, plus a built-in Monaco code editor.
- **Share links:** Expiring, revocable links (view, upload, or full access) that work without a recipient account ([guide](docs/share-nas-folder.md)).
- **NAS users & auth:** Map accounts to real [NAS users and groups](docs/nas.md), configure read-only mounts, and sign in with OpenID Connect.
- **Background jobs & desktop transfers:** Copy, move, delete, ZIP downloads, and direct transfers with the native desktop app.

## Quick Start

Deploy with Docker Compose using the published GitHub Container Registry image (no source checkout required):

```bash
mkdir -p boxbox/backend && cd boxbox

curl -fsSLO https://raw.githubusercontent.com/jR4dh3y/BoxBox/master/docker-compose.yml
curl -fsSLO https://raw.githubusercontent.com/jR4dh3y/BoxBox/master/.env.example
curl -fsSL https://raw.githubusercontent.com/jR4dh3y/BoxBox/master/backend/config.yaml -o backend/config.yaml

cp .env.example .env
$EDITOR .env

docker compose pull && docker compose up -d
```

Generate the bcrypt value requested by `.env`, then open `http://localhost:8080` and sign in as `admin` with the plaintext password you hashed. On `v0.4.1` and later (including `latest`), you can leave the hash unset and choose the username and password on the first visit, with the setup token from the server log. BoxBox runs non-root (`10001:10001`) by default — see [changing the runtime user](docs/docker-without-root.md#changing-the-runtime-user) if your mounted folders use another UID, or [docs/docker.md](docs/docker.md) for reverse proxies and [ZopDay deploys](docs/docker.md#deploy-to-zopday).

## Desktop App

Download the [desktop app](https://boxbox.radhey.dev/download/) for Windows or Linux (glibc 2.39+).

| Platform | Install |
| --- | --- |
| Ubuntu 24.04+ and Debian 13+ | [Add the signed BoxBox APT repository](docs/desktop.md#download-and-install-on-linux), then run `sudo apt install boxbox`. |
| Fedora 44 and 45 | Enable [BoxBox on COPR](https://copr.fedorainfracloud.org/coprs/jr4dh3y/boxbox/) with `sudo dnf copr enable jr4dh3y/boxbox`, then run `sudo dnf install boxbox`. |
| Arch Linux | Run `paru -S boxbox-bin` from the [AUR](https://aur.archlinux.org/packages/boxbox-bin). |
| Other Linux distributions | Use the [AppImage](docs/desktop.md#appimage) or the x86_64 archive with `install.sh`. |
| Windows 11 x64 | [Install with Scoop](docs/desktop.md#windows) or extract the portable ZIP and run `boxbox.exe`. |

DEB, RPM, and AppImage builds ship for x86_64 and ARM64. See the [desktop guide](docs/desktop.md) for checksums and requirements.

## Community Mentions

- [MadeWithSvelte](https://x.com/MadeWithSvelte/status/2079891741117669698) featured BoxBox as a self-hosted file manager built with Svelte.
- [Golang News](https://x.com/golangch/status/2063543496431280460) shared BoxBox with the Go community.

## Development

`backend/` is the Go API (embeds `frontend/`, SvelteKit), `desktop/` is the Rust/GPUI native app ([desktop README](desktop/README.md)), and `website/` is the Astro site.

```bash
bun install --cwd frontend && (cd backend && go mod download)
bun run dev
```

See [docs/development.md](docs/development.md), [CONTRIBUTING.md](CONTRIBUTING.md), the [full docs](https://boxbox.radhey.dev/docs/), and [release notes](docs/release-notes.md).

## License

MIT. See [LICENSE](LICENSE).

The promo films feature “BABY ANGEL” by NAYEON and “the kill 2” by Lex Amarni & 2muchmotion. Both tracks are credited to their artists and excluded from the MIT license.
