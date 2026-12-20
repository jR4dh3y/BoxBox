# BoxBox vs Other File Managers

This page compares BoxBox with FileBrowser, Filestash, and Nextcloud. Each one fits different needs.

## Quick Comparison

| Feature | BoxBox | FileBrowser | Filestash | Nextcloud |
|---------|--------|-------------|-----------|-----------|
| Single container | Yes | Yes | Yes | Yes (with SQLite) |
| External database | No | No | No | Optional (MySQL or PostgreSQL) |
| Default Docker server user | UID 10001 | UID 1000 (bare Alpine image) | Image-dependent | Configurable |
| Desktop client | File manager (Windows and Linux) | No | Sync client | Sync client |
| Share link expiry | Yes | Yes | Yes | Yes |
| Resumable uploads | Chunked in the web UI | Yes | Yes | Yes |
| In-browser code editor | Yes (Monaco) | Yes (Ace) | Yes | No (external editors) |
| WebDAV | No | No | Storage backend | Server |
| Calendar and contacts | No | No | No | Yes |
| Office document editing | Preview only | No | Via plugins | Yes (Collabora/OnlyOffice) |
| Background jobs (copy/move) | Yes (live WebSocket) | No (blocking) | No | Yes |
| Primary focus | Homelab file browsing | Standalone file manager | Cloud storage adapter | Full collaboration suite |

## When to Choose BoxBox

Pick BoxBox when you want a lightweight file manager for homelab or NAS use, and you value:

- One container with no external database or Redis.
- A native desktop app that pairs with your server and transfers files directly between local and remote drives.
- Quick Look previews (`Space`) for images, video, audio, text, and PDFs in both the web UI and desktop app.
- Live progress for long file operations (copy, move, delete).
- Running as non-root by default without extra setup, or per-user NAS UID/GID mapping ([NAS users](nas.md)). See [Running Docker without root](docker-without-root.md).

BoxBox works well for browsing server files, uploading large media collections, and [sharing folders with expiring links](share-nas-folder.md) that need no account. It does not replace a full productivity suite.

## When to Choose FileBrowser

FileBrowser is a good fit if you prefer a minimal single-binary deployment. It has a smaller feature set than BoxBox, with blocking file operations (copy and move freeze the UI until done) and no native desktop app. FileBrowser runs as UID 1000 in its official Docker image.

The original File Browser project stopped issuing releases and security fixes after v2.63.22. [Final File Browser release](https://github.com/filebrowser/filebrowser/releases/tag/v2.63.22)

## When to Choose Filestash

Filestash connects to many storage backends (S3, SFTP, FTP, Google Drive, Dropbox) and shows them through one interface. It is a good choice when you have files spread across multiple cloud services and want a unified view.

Filestash connects to WebDAV storage through a backend plugin. Its other plugins and the features they enable depend on the build. [Filestash plugin catalog](https://www.filestash.app/docs/plugin/)

## When to Choose Nextcloud

Nextcloud is a full collaboration platform with calendars, contacts, office document editing, video calls, and a large app ecosystem. Its official container uses SQLite by default. Use MySQL or PostgreSQL for larger deployments. [Nextcloud Docker documentation](https://github.com/nextcloud/docker#using-an-external-database)

Choose Nextcloud when you need a complete productivity and collaboration suite. It is heavier than a file manager, but it can replace Google Workspace or Microsoft 365 for a team. Nextcloud's scope is much wider than BoxBox.

If you only need file browsing and sharing from your homelab, Nextcloud is overkill, and you will spend more time maintaining it.

## Notes

This comparison covers BoxBox (`v0.4.2` and current `master`, including the desktop app), File Browser v2.63.22, Nextcloud 35, and the Filestash `latest` Docker setup documented in December 2026.

- [BoxBox releases](https://github.com/jR4dh3y/BoxBox/releases)
- [File Browser Docker installation](https://github.com/filebrowser/filebrowser/blob/v2.63.22/docs/installation.md#docker)
- [Filestash installation and desktop client](https://www.filestash.app/docs/install-and-upgrade/)
- [Nextcloud 35 server tuning](https://docs.nextcloud.com/server/stable/admin_manual/installation/server_tuning.html)

BoxBox is not trying to be Nextcloud or FileBrowser. It focuses on homelab file management and pairs a web UI with a native desktop app. The other tools solve different problems.
