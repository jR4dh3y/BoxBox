# BoxBox vs Other File Managers

This page compares BoxBox with FileBrowser, Filestash, and Nextcloud. Each one fits different needs.

## Quick Comparison

| Feature | BoxBox | FileBrowser | Filestash | Nextcloud |
|---------|--------|-------------|-----------|-----------|
| Single container | Yes | Yes | Yes | Yes (with SQLite) |
| External database | No | No | No | Optional (MySQL or PostgreSQL) |
| Docker non-root by default | Yes (UID 10001) | Yes (UID 1000) | No (runs as root) | Configurable |
| Native desktop app | Yes (Windows/Linux) | No | No | Yes (cross-platform) |
| Share link expiry | Yes | Yes | Yes | Yes |
| Resumable uploads | Yes (chunked) | Yes | Yes | Yes |
| In-browser code editor | Yes (Monaco) | Yes (Ace) | Yes | No (external editors) |
| WebDAV server | No | No | Yes | Yes |
| Calendar and contacts | No | No | No | Yes |
| Office document editing | Preview only | No | Via plugins | Yes (Collabora/OnlyOffice) |
| Background jobs (copy/move) | Yes (live WebSocket) | No (blocking) | No | Yes |
| Primary focus | Homelab file browsing | Standalone file manager | Cloud storage adapter | Full collaboration suite |

## When to Choose BoxBox

Pick BoxBox when you want a lightweight file manager for homelab or NAS use, and you value:

- One container with no external database or Redis.
- A native desktop app that pairs with your server.
- Live progress for long file operations (copy, move, delete).
- Running as non-root by default without extra setup.

BoxBox works well for browsing server files, uploading large media collections, and sharing folders with expiring links. It does not replace a full productivity suite.

## When to Choose FileBrowser

FileBrowser is a good fit if you prefer a minimal single-binary deployment. It has a smaller feature set than BoxBox, with blocking file operations (copy and move freeze the UI until done) and no native desktop app. FileBrowser runs as UID 1000 in its official Docker image.

FileBrowser is lighter than BoxBox and simpler to configure if you only need basic file access and do not need background jobs or desktop pairing.

## When to Choose Filestash

Filestash connects to many storage backends (S3, SFTP, FTP, Google Drive, Dropbox) and shows them through one interface. It is a good choice when you have files spread across multiple cloud services and want a unified view.

Filestash's official Docker image runs as root by default. It offers WebDAV access and a plugin system. If you need a universal frontend for heterogeneous storage, Filestash fits better than BoxBox, which only handles local server paths.

## When to Choose Nextcloud

Nextcloud is a full collaboration platform with calendars, contacts, office document editing, video calls, and a large app ecosystem. Its official container uses SQLite by default. Use MySQL or PostgreSQL for larger deployments. [Nextcloud Docker documentation](https://github.com/nextcloud/docker#using-an-external-database)

Choose Nextcloud when you need a complete productivity and collaboration suite. It is heavier than a file manager, but it can replace Google Workspace or Microsoft 365 for a team. Nextcloud's scope is much wider than BoxBox.

If you only need file browsing and sharing from your homelab, Nextcloud is overkill, and you will spend more time maintaining it.

## Notes

This comparison is based on the current release versions of each project and their public documentation. Features change over time. Check each project's own docs for the latest details.

BoxBox is not trying to be Nextcloud or FileBrowser. It focuses on homelab file management and pairs a web UI with a native desktop app. The other tools solve different problems.
