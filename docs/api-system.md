# Jobs, Settings and WebSocket

Background jobs, server settings and the live event stream. All routes need an access token; see [API reference](api.md).

## Jobs

Background jobs handle copy, move, delete, chmod and compress operations.

```http
GET /api/v1/jobs
GET /api/v1/jobs/{id}
DELETE /api/v1/jobs/{id}
```

Create a job:

```http
POST /api/v1/jobs
Content-Type: application/json

{
  "type": "copy",
  "sourcePath": "home/movie.mkv",
  "destPath": "backups/movie.mkv"
}
```

Valid job types are `copy`, `move`, `delete`, `chmod` and `compress`. Copy and move require `destPath`.

A `chmod` job gives everything inside a folder the folder's permission bits, as the Properties dialog's Apply to contents does. It takes `mode`, `0` to `0o777`, and no `destPath`; every other type refuses `mode`:

```json
{ "type": "chmod", "sourcePath": "home/projects", "mode": 488 }
```

Folders inside get `mode` exactly. A file keeps the execute bits only if its owner could already run it; otherwise it gets `mode` without them. The folder itself, links, special files and the set-id and sticky bits stay as they are, and links are never followed. Progress counts items. An item the kernel will not change for this account, an item with setgid whose group this account is not in (the change would clear setgid), or a folder that cannot be read, does not fail the job: the completed job reports how many such items it left in `skipped`, which is omitted when zero. An item reached through a link swapped in during the job, or on a read-only mount, counts as skipped and is not changed. A read-only mount inside the folder does not refuse the job: its folder counts as one skipped item, and the job does not go inside it. A file system the kernel holds read-only fails the job, and so does an item whose setgid bit the kernel cleared though the server did not foresee it; the job stops there, with that item's old permission bits put back. A server that does not run on Linux refuses a `chmod` job with `501`.

### Compress to ZIP

```http
POST /api/v1/jobs
Content-Type: application/json

{
  "type": "compress",
  "sourcePaths": ["home/projects/report.pdf", "home/projects/photos"],
  "destPath": "home/projects"
}
```

A compress job writes its sources into one new ZIP archive in the folder `destPath`. Without `destPath`, the archive goes in the first source's folder. It takes `sourcePaths`, between 1 and 1000 paths on any mounts, and no `sourcePath`; other job types refuse `sourcePaths`. The folder must exist on a writable mount; a read-only mount nested inside it does not matter, because the job only adds one file.

Each source sits at the top of the archive under its own name. A folder brings everything below it, hidden entries included, up to 100,000 entries in total. Symbolic links below a folder are left out, never followed. A selected link is archived as what it points to, within its mount.

The server names the archive. One item takes its name without the extension and adds `.zip` (`report.zip`); a folder or dotfile keeps its whole name (`photos.zip`, `.bashrc.zip`). Several items make `Archive.zip`. If the name is taken, the first free `Archive 2.zip`, `Archive 3.zip`, and so on is used. The archive is written under a hidden `.boxbox-archive-<id>` name in the folder and appears under its real name only when complete, without replacing anything. Other compress jobs, folder downloads and share folder downloads leave that unfinished file out, and downloading, streaming or opening it through a share returns `409` until the job ends; a user's own file with such a name is archived like any other. A failed or cancelled job removes the unfinished file. A job cancelled while it publishes the archive takes the archive back if it is still the file the job wrote, and ends cancelled. If the folder is renamed or replaced while the archive is written, the job fails and removes the file where it went. One left behind by a server crash stays until someone deletes it.

The job reports `sourcePath` as the first source and `sourcePaths` as all of them. `destPath` is the archive. It is the name that was free when the job was created, and once the job completes it is the name the archive was published at, which differs only if another writer took that name first. Progress counts the bytes read from the sources. WebSocket updates carry `destPath`, including the published name when the job completes.

Create response uses `202 Accepted`:

```json
{
  "id": "job_abc123",
  "type": "copy",
  "state": "pending",
  "progress": 0,
  "sourcePath": "home/movie.mkv",
  "destPath": "backups/movie.mkv",
  "createdAt": "2026-05-13T09:00:00Z"
}
```

A job's `state` is `pending`, `running`, `waiting`, `completed`, `failed` or `cancelled`. `DELETE` cancels a pending, running or waiting job. `revision` grows with every change to a job, so of two views of one job the higher revision is the newer one.

### Jobs that ask

By default a copy or move fails on the first problem, such as a name already taken at `destPath`. Add `"ask": true` to a copy or move and the job asks instead, as a desktop file manager does. Only copy and move jobs can ask; any other type with `ask` returns `400`.

An asking job stops in state `waiting` with a `question`, and continues when the question is answered:

| `kind` | Asked when | Fields | Answers |
| --- | --- | --- | --- |
| `conflict` | `name` is taken in the folder `parent`, at the top or inside a merged folder | `existing` and `incoming` (`isDir`, `size`, `modified`), `renameTo`, `canMerge`, `canReplace` | `skip`, `rename`, `replace` if `canReplace`, `merge` if `canMerge` |
| `failed` | One step on the item at `path` failed with `error`, or a folder there could not be read | `path`, `error` | `skip`, `retry` |
| `noSpace` | Before copying, the job needs `needed` bytes and the destination has `free` | `needed`, `free` | `continue`, or cancel the job |

```json
{
  "id": "job_abc123",
  "type": "copy",
  "state": "waiting",
  "progress": 0,
  "revision": 4,
  "sourcePath": "home/movie.mkv",
  "destPath": "backups/movie.mkv",
  "createdAt": "2026-05-13T09:00:00Z",
  "question": {
    "id": "6f1c...",
    "kind": "conflict",
    "name": "movie.mkv",
    "parent": "backups",
    "existing": { "isDir": false, "size": 1048576, "modified": "2026-05-01T10:00:00Z" },
    "incoming": { "isDir": false, "size": 2097152, "modified": "2026-05-12T18:30:00Z" },
    "renameTo": "movie (copy 1).mkv",
    "canMerge": false,
    "canReplace": true
  }
}
```

- `rename` writes the item as `renameTo`, the first free `name (copy N).ext`.
- `replace` keeps the existing entry until the item is in place. A file or link is written to a hidden sibling and renamed over the existing file or link; a move within one filesystem renames the item itself over it. A folder, or a file meeting a folder, first moves the existing entry to a hidden name, and removes it once the item has arrived. If the item does not arrive, because it was skipped, failed or the job was cancelled, the existing entry goes back. If another writer took the name meanwhile, the existing entry is kept as `name (old N).ext` and the job fails with an error that names it. A cross-filesystem folder move that stops part way keeps the items it already moved, and the replaced folder is removed. `replace` is not offered when the item is inside the existing entry, also when the existing folder reaches the item through another path such as a bind mount. A link at the destination is replaced as a link; what it points to is not touched.
- `merge` puts a folder's items into the existing folder and asks again where names meet. A merged move removes the source folder only once it is empty, so skipped items stay where they were.
- A copy onto itself, also when the destination reaches the same file by another path such as a bind mount, is renamed without asking; a move onto itself does nothing. The server compares the device and inode, not only the path.
- The free-space check runs once per job, before writing, and counts only that job's item. A move checks only when it crosses filesystems, since a rename takes no space. Where free space is unknown, it does not ask. The web app starts one job per pasted item, so it asks about space at most once per paste and applies the answer to the rest of the paste.
- A copied folder gets its source's mode after its items are in, so a read-only folder copies with its items.
- After each answer, the job checks again that every folder it writes into is still the real folder inside the mount, so a folder swapped for a link while the question waited asks `failed` instead of being followed.
- A waiting job does not take one of the server's job workers, so unanswered questions do not hold up other jobs. An unanswered question fails the job with `No answer` after one hour.
- At most 16 asking jobs of one user, and 64 in all, run or wait at once, since a waiting folder copy keeps its folder tree in memory. Later asking jobs stay `pending` until one of those ends; jobs that do not ask are not held back.

A completed job that left items out has `"skipped": N`.

Answer a question:

```http
POST /api/v1/jobs/{id}/answer
Content-Type: application/json

{ "questionId": "6f1c...", "answer": "replace", "applyToRest": true }
```

`applyToRest` makes the job answer its later questions of the same kind the same way. A conflict's kind is whether the existing and the incoming entries are folders, so a `replace` given for two files never replaces a folder. For failures only `skip` is remembered. The response is the job, now `running`. A job that is not waiting, or asks another question now, returns `409`; an answer the question does not take returns `400`.

### Job events

```http
GET /api/v1/jobs/events
```

A `text/event-stream` of the caller's jobs. It starts with `event: snapshot` and `{"jobs": [...]}`, then sends `event: job` with the whole job, including `question`, on every change. The desktop app's web view uses this stream; the browser uses the WebSocket below.

## System and Settings

Server build:

```http
GET /api/v1/system/info
```

```json
{
  "version": "v0.4.2-5-g7d06b2df"
}
```

`version` is `git describe --tags --dirty` from the build: a tag such as `v0.4.2` for a release, `<tag>-<commits>-g<commit>` past a tag, with `-dirty` for uncommitted changes. A checkout without tags reports `v` plus the `VERSION` file, and an unstamped build (`go build`, `bun run dev`) reports `dev`. Settings → About shows it. Like every route here it needs an access token, so anonymous clients cannot read the build; paired clients can.

System drives:

```http
GET /api/v1/system/drives
```

Upload settings:

```http
GET /api/v1/system/upload
```

```json
{
  "chunkSizeBytes": 10485760
}
```

Custom drive names:

```http
GET /api/v1/settings/drive-names
PUT /api/v1/settings/drive-names
DELETE /api/v1/settings/drive-names/{mountPoint}
```

Set a drive name:

```json
{
  "mountPoint": "home",
  "customName": "Main Home"
}
```

### Share-page wallpaper

Wallpaper settings endpoints require a JWT and operate on the authenticated user's wallpaper:

```http
GET /api/v1/settings/wallpaper
PUT /api/v1/settings/wallpaper?mode=cover&frostedGlass=false&source=client-reference
PATCH /api/v1/settings/wallpaper
DELETE /api/v1/settings/wallpaper
```

`PUT` accepts a raw JPEG, PNG, GIF, WebP, AVIF, or SVG image up to 20 MiB. `source` is an optional client reference of at most 2,048 bytes. Display modes are `cover`, `contain`, `stretch`, `center`, and `tile`.

`GET`, `PUT`, and `PATCH` return `mode`, `frostedGlass`, `source`, `sha256`, `contentType`, and `updatedAt`. `GET` and `PATCH` return `404` when no wallpaper exists. `PATCH` accepts `{"mode": "contain", "frostedGlass": true}`. `DELETE` succeeds even when the wallpaper is already absent.

The browser syncs its wallpaper after login and explicit settings saves. An empty browser does not remove a stored wallpaper on login. Logout and session expiry cancel pending synchronization.

## WebSocket

Connect with a token in the query string or `Authorization` header:

```text
ws://localhost:8080/api/v1/ws?token=eyJhbGciOiJIUzI1NiIs...
```

Client messages:

```json
{ "type": "subscribe", "jobId": "job_abc123" }
```

```json
{ "type": "unsubscribe", "jobId": "job_abc123" }
```

```json
{ "type": "ping" }
```

Server messages:

```json
{
  "type": "job_update",
  "payload": {
    "jobId": "job_abc123",
    "state": "running",
    "progress": 45
  }
}
```

Terminal jobs use `job_complete`. Errors use `error`; ping replies use `pong`. A waiting job's update carries its `question`, and a completed copy, move or `chmod` job that left items as they were carries `skipped`, as in the job itself. A compress job's updates carry its `destPath`, and its completion carries the name the archive was published at. Updates carry the job's `revision`. The server drops updates for a client that cannot keep up, so the web app's file browser re-reads `GET /api/v1/jobs` every 15 seconds while one of its jobs is active.

WebSocket authentication is checked at handshake. Logout does not close a connection that was already established.


## Private desktop file chooser

The authenticated loopback-only desktop server exposes `GET /api/v1/desktop/chooser`
for active portal requests, `GET /api/v1/desktop/chooser/{id}` for picker options,
`GET /api/v1/desktop/chooser/{id}/directory?path=home` for mount-confined listings
with content-detected unknown MIME types when filters need them, and
`POST /api/v1/desktop/chooser/{id}` for selection or cancellation. These routes are absent
from normal deployments and are not forwarded through remote gateways. Native
launchers long-poll the active request set using a `known` list of request IDs.
Picker selections contain virtual mount paths; the server resolves every path
through the mount confinement boundary before returning local file URIs to the
session portal. Requests originate from the D-Bus portal frontend, never from
remote clients or arbitrary launcher commands. Full protocol details are the
installed `org.freedesktop.impl.portal.FileChooser` and Request interfaces.
