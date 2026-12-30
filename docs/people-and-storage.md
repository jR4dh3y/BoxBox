# People, Folder Grants, Server Storage & Bounded Recovery

BoxBox v0.7 adds per-person folder access, single-use invitations, profile switching, server storage inspection with missing-drive diagnostics, direct sharing (`Shared with me`), a cross-folder File shelf, and bounded per-mount Trash.

## Roles and Owner Migration

Accounts have one of two roles:

- **Owner**: Full access to all authorized storage roots (subject to mount `read_only` and OS/NAS permissions), People management, invitations, Server storage, Rescan, and per-mount Trash budgets.
- **Member**: Sees and accesses only their explicitly granted folders and items shared via **Shared with me**. Sibling folders and ungranted mounts are hidden and refused across browse, search, downloads, uploads, jobs, recent files, share links, and paired desktop clients.

### Upgrading from Pre-v0.7 Deployments

- **First-run setup** creates the owner and opens `/welcome`. Review mounted drives and partitions, use **Rescan** or **Missing a drive?** for live diagnostics, invite people and optionally download the desktop app. **Continue in browser** opens Drives without a download. Each browser remembers completion for ordinary sign-ins. A new setup or redeemed invitation always opens the wizard, even if the username was used before.
- **Single legacy account**: When one legacy account exists with no `owners` configured, BoxBox asks that verified account in **Settings → Account** to confirm owner migration explicitly (`POST /api/v1/people/migrate-owner`).
- **Multiple legacy accounts (ambiguous)**: BoxBox never silently promotes an account to owner. Set `owners` in `config.yaml` or `BOXBOX_OWNERS` in the environment and restart:

```yaml
owners:
  - mira
```

```bash
BOXBOX_OWNERS="mira,alex"
```

BoxBox protects the last owner from deletion or demotion (`409 LAST_OWNER`).

## GUI vs. Declarative Configuration

BoxBox reconciles YAML (`config.yaml`), environment variables (`BOXBOX_*`), and GUI-managed records persisted under `data_dir` (`people/store.json` and `storage/mounts.json`):

- Precedence: **Environment > YAML > GUI**.
- BoxBox marks locked accounts and storage locations with their configuration source. The account editor shows where to edit a locked account. The GUI refuses to overwrite or delete locked declarative entries (`409 CONFIG_LOCKED`).
- When the same account or mount appears in multiple sources, BoxBox reports a non-secret conflict notice without exposing password hashes or credentials.
- NAS UID/GID mappings (`nas.identities`) remain strictly operator-controlled in YAML/environment.

## Adding People and Single-Use Invitations

During setup, **Invite people** lists existing accounts and marks configured Linux/NAS mappings. Choose **Invite** beside an unprovisioned mapping to create a link locked to that username. For someone new, enter a user ID and select a role. Copy the links before finishing. If you reload before copying a mapped user’s link, **Replace** invalidates it and creates a new one. A member invited here starts without folder grants. Add grants in **Settings → Account → People**.

Owners open **Settings → Account → People → + Add person**:

1. Choose **Name**, **Role**, and expand authorized storage roots to pick folders. Expanding a folder never grants access. Checking a folder covers its descendants; expand and check narrower subfolders to isolate siblings.
2. Pick **View only** (view, download) or **Can edit** (view, download, upload, edit, delete, manage). Edit access is disabled on read-only or unavailable folders with an explanation.
3. On **Review**, BoxBox rechecks every folder against live server state before creating either:
   - **An account with credentials** (available immediately without restart), or
   - **A single-use invitation** with an explicit expiry (`24h`, `3d`, `7d`, `30d`). The link (`/invite/<token>`) is displayed once with **Copy link** and **Revoke**. Creating a new pending invite for the same person invalidates the previous link.
4. Recipients open `/invite/<token>`, inspect the server name and granted folders, choose their display name, avatar and password, then select **Create profile**. A reserved user ID stays fixed. Concurrent redemptions of the same token allow at most one winner (`409 INVITE_USED`).

## Profile photos and covers

Open **Settings → Account → Edit profile** to upload a photo or cover. Choose **Emoji pattern** to combine up to six emoji. **Pattern** previews four layouts and adjusts their size. **Color** follows the accent from **Appearance** by default, including colors sampled from the wallpaper. You can also pick a palette or keep full-color emoji. Preview the result and choose **Save changes**. **Remove photo** and **Reset cover** restore the illustrated defaults.

BoxBox crops and resizes photos in the browser and stores them with your account. Custom images are private. Other accounts see the avatar preset, and public share links keep their own wallpaper.

## Multi-Account Switching & Sessions

- **Switch account** lists non-secret remembered identities per server, lets you sign in as another account, or **Forget** a remembered entry.
- If uploads or jobs are running, BoxBox warns before switching. Switching tears down WebSockets, clears browse caches, selection, previews, clipboard, and File shelf, and ignores late responses from the previous identity.
- **Devices** lets you pair a desktop and lists active browser sessions (highlighting **This device** with last activity) and paired desktop clients. Revoking another session or paired device takes effect immediately and disconnects its live socket.

## Server Storage, Atomic Rescan & Missing a Drive?

Setup shows each mounted Linux block device once. A folder bind, a network share or a virtual filesystem does not appear as a separate disk. Containers can see only their own mounts. A folder can still be available in Drives even when the underlying device is hidden from the container.

On the desktop, **Add location** in the sidebar connects a server, Google Drive or S3 storage on demand. The web **+** menu contains folder actions only.

Owners open **Settings → Account → Server storage**:

- Each authorized root and lazy subfolder reports **Available**, **Read only**, **Permission denied**, or **Unavailable** in text. A failed permissions check in **Missing a drive?** identifies the server account.
- **Rescan** atomically refreshes authorized roots and updates browse, search, jobs, and sharing together. Expanded folders refresh in place and the button briefly shows a check mark.
- **Missing a drive?** is always available, even when no roots are listed. Enter the expected path (and optional host path and name) to receive separate checks for:
  1. **Permissions** for the active runtime identity,
  2. **Missing container bind mounts** (reminding operators to run `docker compose up -d boxbox`; a restart alone does not apply a new bind),
  3. **Nested mounts added after start** (`:rslave` propagation), and
  4. **Explicit uncertainty** for host state outside the container namespace.
- The check reports the server account’s access. A mapped NAS user may still have write access. Select **Mount as read-only** to block writes for everyone in both the Docker bind and the BoxBox configuration.
- Copy the generated entry into `mount_points` in `config.yaml` and restart BoxBox to load the change. **Rescan** refreshes roots already loaded by the server.
- BoxBox never applies host changes or requests root credentials or a Docker socket.

## Shared with Me & Direct People Sharing

- In the **Share** modal, **People** and **Link** are separated. Use **People** to share a file or folder directly with another BoxBox user, choose **View only** or **Can edit**, and later **Change access** or **Remove access**.
- Recipients see directly shared items under **Shared with me** in the sidebar with sender and access level. Revoking access immediately blocks subsequent reads/writes and removes stale entries.

## File Shelf

- Add items from the selection toolbar, context menu, or mobile overflow menu (**Add to shelf**).
- **Shelf (N)** appears in the toolbar only when occupied. Open the tray to inspect source folders, **Remove**, **Clear**, **Copy to**, **Move to**, or **Share**.
- Items are deduplicated by identity and source path, rechecked at execution time, and failed items stay in the shelf with their error reason for retry. Switching accounts or signing out clears the shelf.

## Bounded Server Trash & Recovery Limits

- Each storage mount has its own Trash policy configured in **Server storage → [Mount] → Trash**:
  - **Enabled** (default `true`)
  - **Byte budget** (default `1 GiB` per mount)
  - **Retention period** (default `30 days`)
- Changing a policy shows a live **Preview of affected items** before saving.
- Retained files live in reserved storage (`.boxbox-trash` or `data_dir/trash/blobs`) and are rejected/excluded from ordinary directory listings, previews, search, indexing, recent files, jobs, and share links.
- Deleting a file moves it to bounded Trash when enabled and within budget. When Trash is disabled or an item exceeds the mount's byte budget, BoxBox reports the exact reason and requires explicit confirmation to **Delete permanently**.
- Restoring from **Trash** never silently overwrites an existing file at the original path (`409 TRASH_CONFLICT`); choose **Keep both** or **Replace existing**.

## API Endpoints (v0.7)

| Method & Path | Access | Purpose |
| --- | --- | --- |
| `GET /api/v1/auth/me` | Session or paired client | Active username, display name, role, server name, owner migration status |
| `GET /api/v1/auth/me/profile` | Session | Read the current account’s photo and cover |
| `PUT /api/v1/auth/me/profile` | Session | Replace the photo and cover together, including any emoji pattern |
| `GET /api/v1/auth/sessions` | Session | Active browser sessions and paired devices |
| `DELETE /api/v1/auth/sessions/{id}` | Session | Immediately revoke a browser session and disconnect its WebSocket |
| `GET /api/v1/people` | Owner | List people, invites, migration status, and config conflicts |
| `POST /api/v1/people` | Owner | Create a GUI person with credentials and validated folder grants |
| `PATCH /api/v1/people/{username}` | Owner | Update display name, role (protecting last owner), and grants (returns diff) |
| `DELETE /api/v1/people/{username}` | Owner | Delete GUI person and revoke all sessions and paired devices |
| `POST /api/v1/people/validate-grants` | Owner | Recheck selected folder grants against live server rights |
| `POST /api/v1/people/migrate-owner` | Verified legacy owner | Explicitly complete single-owner legacy migration |
| `POST /api/v1/people/invites` | Owner | Create a single-use invite (returns raw token once; replaces prior pending invite) |
| `DELETE /api/v1/people/invites/{id}` | Owner | Revoke a pending invitation |
| `GET /api/v1/invites/{token}` | Public (rate-limited) | Preview server, grants, expiry, and usability for a recipient |
| `POST /api/v1/invites/{token}/redeem` | Public (rate-limited) | Atomically redeem a single-use invite and sign in |
| `GET /api/v1/people/my-access` | Session or paired client | List effective folder/file rights and their source |
| `GET /api/v1/people/recipients` | Authenticated | List shareable people for Share → People |
| `GET /api/v1/shares/with-me` | Session or paired client | List items directly shared with the signed-in user |
| `GET /api/v1/shares/people?path=...` | Authenticated | List direct recipients for a path |
| `POST /api/v1/shares/people` | Authenticated | Share a file/folder directly with a person |
| `PATCH /api/v1/shares/people/{id}` | Sender or owner | Change direct recipient access |
| `DELETE /api/v1/shares/people/{id}` | Sender, recipient, or owner | Remove direct recipient access immediately |
| `GET /api/v1/storage` | Owner | List authorized roots, live statuses, checked identity, conflicts, Trash policies |
| `GET /api/v1/storage/drives` | Owner | Mounted Linux drives and partitions visible to the server, with capacity and read-only status |
| `POST /api/v1/storage/rescan` | Owner (or paired owner) | Atomically rescan authorized roots across browse, search, jobs, sharing |
| `GET /api/v1/storage/subfolders?path=...` | Owner | Lazy subfolder listing with per-row availability status |
| `POST /api/v1/storage/diagnose` | Owner | Missing a drive? diagnostics and YAML-escaped Compose/config previews |
| `POST /api/v1/storage/mounts` | Owner | Add a persisted GUI storage root |
| `PATCH /api/v1/storage/mounts/{name}` | Owner | Update a GUI storage root (`409 CONFIG_LOCKED` for YAML/env roots) |
| `DELETE /api/v1/storage/mounts/{name}` | Owner | Remove a GUI storage root |
| `POST /api/v1/storage/mounts/{name}/trash-policy/preview` | Owner | Preview retained items affected by a proposed Trash policy |
| `PUT /api/v1/storage/mounts/{name}/trash-policy` | Owner | Save and immediately enforce a mount's Trash byte limit and retention |
| `GET /api/v1/trash` | Session or paired client | List non-expired server Trash items visible to this user |
| `POST /api/v1/trash` | Session or paired client | Move path(s) to bounded Trash or return `recoveryUnavailable` reasons |
| `POST /api/v1/trash/restore` | Session or paired client | Restore a Trash item with `conflict`: `fail` (default), `keep_both`, or `replace` |
| `DELETE /api/v1/trash/{id}` | Session or paired client | Permanently delete one Trash item |
| `POST /api/v1/trash/empty` | Session or paired client | Permanently delete all visible Trash items |
