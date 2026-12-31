# Files API

List mount points and directories, read file details, and create, rename, move or delete entries. All routes need an access token; see [API reference](api.md).

## List Mount Points

```http
GET /api/v1/files
```

```json
{
  "roots": [
    { "name": "home", "readOnly": false },
    { "name": "backups", "readOnly": true }
  ]
}
```

## Drive Stats

```http
GET /api/v1/files/stats
```

```json
{
  "drives": [
    {
      "name": "home",
      "path": "/home/user",
      "device": "/dev/sda2",
      "fsType": "ext4",
      "mountPoint": "/",
      "totalBytes": 250000000000,
      "freeBytes": 100000000000,
      "usedBytes": 150000000000,
      "usedPct": 60,
      "readOnly": false
    }
  ]
}
```

## List a Directory

```http
GET /api/v1/files/list/{path}
```

`{path}` starts with the mount name, for example `home/projects`.

The response holds every entry of the directory, hidden entries included, in no particular order. Clients reconstruct each entry path as `path + "/" + name`, then sort and filter it. Refresh replaces the listing rather than appending pages. A server rejects a directory with more than 10,000 entries with `413`; the desktop app has no limit.

A symbolic link is listed as the link itself: `isDir` is `false`, and `size`, `modTime` and `permissions` (which start with `L`) are the link's own. A link whose target resolves inside its mount also carries `"link": {"isDir": true}` or `{"isDir": false}`, saying whether it points to a folder; clients can open such a link as a folder. A link that is broken or points outside its mount has no `link` field. Clients that do not know the field keep treating every link as a non-folder entry.

An entry the directory's `.hidden` file names carries `"hidden": true`. That file holds one name per line, as Nautilus, Thunar, Nemo and Dolphin read it, and [Hide and Unhide](#hide-or-unhide-an-item) edit it. A dot name is hidden without the field, so clients test `hidden` or a leading dot. [Search](#search) results carry it too. A `.hidden` that is a link, not a regular file, or larger than 1 MiB is ignored.

BoxBox's file views default to folders first, then files, ordered by newest `modTime` within each group with natural filename ties. Saved preferences and explicit sorts override the default field and direction. The metadata exposes modification time, not creation time. Public shared-folder listings apply the default order on the server.

Response:

```json
{
  "path": "home/projects",
  "items": [
    {
      "name": "BoxBox",
      "size": 4096,
      "isDir": true,
      "modTime": "2026-05-13T09:00:00Z",
      "permissions": "drwxr-xr-x"
    }
  ]
}
```

## Peek Into a Directory

```http
GET /api/v1/files/{path}?peek&hidden=1
```

Up to three entries of a directory, for its grid tile: pictures the server can thumbnail first, then by name. Only the first 64 entries are read, so a huge folder costs no more than a small one. Hidden entries, by a dot name or the directory's `.hidden`, are left out unless `hidden=1`. Each entry carries its full `path`.

Response:

```json
{
  "items": [
    {
      "name": "cover.jpg",
      "path": "home/photos/cover.jpg",
      "size": 18213,
      "isDir": false,
      "modTime": "2026-05-13T09:00:00Z",
      "permissions": "-rw-r--r--"
    }
  ]
}
```

## Properties of a Selection

```http
POST /api/v1/files
```

```json
{ "paths": ["home/photos", "home/notes.txt"] }
```

Between 1 and 1000 paths. Each item's owner, group and access and change times come from the server's own file system, so they are left out where it does not keep them, as on Windows. Through a NAS worker the owner and group are present but the times are not. The totals walk every folder, hidden entries included and links not followed; a walk past 200,000 entries stops and sets `complete` to `false`, so the totals are a lower bound.

Response:

```json
{
  "items": [
    {
      "path": "home/photos",
      "owner": "alice",
      "group": "users",
      "accessed": "2026-05-13T09:00:00Z",
      "changed": "2026-05-13T09:00:00Z",
      "permissions": { "mode": 493, "runnable": true, "editable": true }
    }
  ],
  "files": 214,
  "folders": 9,
  "bytes": 801233920,
  "complete": true
}
```

`permissions` is present only when the request names one path, and only from a Linux server; other servers leave it out and refuse permission changes. `mode` holds the read, write and execute bits, `0` to `0o777` (`493` is `0o755`); set-id and sticky bits are not shown. `runnable` is `true` for a folder and for a file that has an execute bit or starts with `#!` or the ELF magic number. `editable` is `false` when the mount is read-only, the item is a link, the server's file identity is neither root nor the item's owner, or the item has setgid and that identity is neither root nor in the item's group (Linux would clear setgid on any change, so new files in a folder would stop inheriting its group). In NAS mode that identity is the account's worker, with the uid, gid and groups from `nas.identities`. Then `locked` says why: `readOnly`, `symlink`, `notOwner` or `notInGroup`; a client should treat a reason it does not know as locked. Where the server cannot tell the owner, `editable` is `true` and the kernel decides when the change is made.

## Change Permissions

```http
PATCH /api/v1/files/{path}
Content-Type: application/json

{ "mode": 420 }
```

Gives one item the permission bits `mode`, `0` to `0o777` (`420` is `0o644`). The item keeps its setuid, setgid and sticky bits; a client cannot set or clear them. A link is refused, not followed. The response holds the bits the item has afterwards:

```json
{ "mode": 420 }
```

The same route saves file content when the body holds `content`, and hides or shows an item when it holds [`hidden`](#hide-or-unhide-an-item). The body must hold exactly one of `content`, `mode` and `hidden`, not null. Errors:

| Status | Code | When |
| --- | --- | --- |
| `400` | `VALIDATION_ERROR` | `mode` is above `511` (`0o777`), negative or not a number; the body holds more than one field, none, or a null one; the item is a link. |
| `403` | `PERMISSION_DENIED` | The mount is read-only in BoxBox, or the kernel refused: the item belongs to someone else, or is immutable or append-only (`Only the owner can change these permissions, and only if the item is not locked`). |
| `403` | `PERMISSION_DENIED` | The item has setgid and the server's file identity is neither root nor in its group, so the kernel would clear setgid along with the change. Nothing is changed (`You are not in this folder's group, so changing its permissions would stop new files from inheriting the group.`). |
| `403` | `PERMISSION_DENIED` | The server did not foresee that case and the kernel cleared setgid along with the change. The server puts the old permission bits back; setgid stays cleared until an administrator sets it again. |
| `403` | `READ_ONLY` | The kernel holds the file system read-only. |
| `404` | `NOT_FOUND` | The item does not exist. |
| `501` | `VALIDATION_ERROR` | The server does not run on Linux. |

To change everything inside a folder, start a [`chmod` job](api-system.md#jobs).

## Hide or Unhide an Item

```http
PATCH /api/v1/files/{path}
Content-Type: application/json

{ "hidden": true }
```

Hides an item without renaming it: `true` adds its name to the `.hidden` file of the folder that holds it, and `false` takes the name out. Other lines of that file stay as they are, in order; an emptied file is removed. A dot name is hidden already and is not added. A link is hidden itself, not its target. The file is replaced whole, so another reader sees the old list or the new one. The response is the item, with `"hidden": true` while the folder's `.hidden` names it:

```json
{
  "name": "notes.txt",
  "path": "home/notes.txt",
  "size": 14,
  "isDir": false,
  "hidden": true,
  "modTime": "2026-12-20T10:30:00Z",
  "permissions": "-rw-r--r--"
}
```

| Status | Code | When |
| --- | --- | --- |
| `400` | `VALIDATION_ERROR` | The path is a mount itself, which has no folder on the mount to be listed in, or the name has a line break or ends in a carriage return, which a `.hidden` line cannot hold. |
| `403` | `PERMISSION_DENIED` | The mount is read-only in BoxBox, or the kernel refused to write the folder. |
| `404` | `NOT_FOUND` | The item does not exist. |
| `409` | `CONFLICT` | The folder's `.hidden` is a link, not a regular file, or larger than 1 MiB, so it is left alone. |

## Get File Info

```http
GET /api/v1/files/{path}
```

If the path is a file, the response is one `FileInfo` object. If it is a directory, the response is a `FileList`.

## Create Directory

```http
POST /api/v1/files/{basePath}
Content-Type: application/json

{
  "name": "new-folder"
}
```

A file takes `"type": "file"` and an optional `content`. An item that already exists returns `409`.

## Create a Link

```http
POST /api/v1/files/{folder}
Content-Type: application/json

{
  "type": "symlink",
  "name": "Link to report.pdf",
  "target": "home/projects/report.pdf"
}
```

`target` is a path on the same mount as `{folder}`. It may be a file, a folder or another link. The server stores the target relative to the folder, so a link it makes never holds a host path. A target on another mount returns `400`, and a target that is missing or leads outside its mount returns `404` or `403`. Only `symlink` takes a `target`.

The server never replaces an entry. When `name` is taken it uses the first free `name 2`, `name 3`, and so on, with the number before the extension (`Link to report 2.pdf`). A folder or dotfile keeps its whole name (`Link to photos 2`). The `201` reply is the link as a directory listing shows it, with its `link` field, under the name it was given.

Because the target is relative, moving a link changes what it points to. A rename or move job whose item is a link that would then point outside its mount is refused with `403`, and one that would then point to itself is refused with `400`; the link stays where it was. When such a move replaces an entry, the old entry is kept until the link passes the check in its new place, and comes back if it does not. A move job that asks checks each link it moves into a merged folder the same way and asks about a refused link as a failed item. Links inside a moved folder, and links a copy job recreates, keep their stored target without that check.

## Rename or Move

```http
PUT /api/v1/files/{oldPath}
Content-Type: application/json

{
  "newPath": "home/projects/renamed.txt"
}
```

## Delete

```http
DELETE /api/v1/files/{path}
```

Directories require confirmation:

```http
DELETE /api/v1/files/{path}?confirm=true
```


## Search

```http
GET /api/v1/search?path=home&q=invoice
```

```json
{
  "path": "home",
  "query": "invoice",
  "results": [],
  "count": 0
}
```

Both `path` and `q` are required.

In folders an owner indexed, search also matches the words inside files and, with a processor, what they show or mean. Results then carry `kind`, `date` and `match`, and the response adds `coverage`, `indexing` and `meaning`; see [Search, gallery and processing API](api-library.md#search).

Results include hidden entries. Each carries `"hidden": true` when its folder's `.hidden` names it, and `"insideHidden": true` when a folder between `path` and the result is hidden, by a dot name or its folder's `.hidden`. A client that hides hidden files leaves out both, along with dot names.


## Recent Files

Each account has a list of the files it last opened, saved or uploaded, which the web app's **Recent** place shows. The server keeps it in the data directory (`recent/`), up to 200 files per account. When it starts, it removes the lists of names that are in neither `users` nor `oidc.users`. A list file that cannot be parsed counts as empty, and the next change replaces it. The routes sit under `/api/v1/recent`, not `/api/v1/files/recent`, because a mount may be called `recent`.

```http
GET /api/v1/recent
```

```json
{
  "files": [
    {
      "name": "report.odt",
      "path": "home/Documents/report.odt",
      "size": 18342,
      "isDir": false,
      "modTime": "2026-12-18T09:12:44Z",
      "permissions": "-rw-r--r--",
      "mimeType": "application/vnd.oasis.opendocument.text",
      "usedAt": "2026-12-18T16:40:02Z"
    }
  ]
}
```

Files come newest first, each path once. An entry shows only while its path resolves through the mounts to a regular file the account can open for reading. An entry whose file was deleted is dropped from the response and from storage: its file is missing, and the nearest folder above it that still exists is on the device its folder was on when it was last used. Any other entry that does not show is hidden but kept, so it shows again when the cause passes: a mount that is missing now, a drive unmounted from a mount point that stays behind (empty or not), or a file the account cannot read. Where the server cannot read device numbers, as on Windows, it cannot tell a deleted file from a cut-off one, so the entry is hidden but kept until the account uses 200 newer files or clears the list. In NAS mode each account's entries are checked with that account's identity.

```http
POST /api/v1/recent
```

```json
{ "paths": ["home/Documents/report.odt", "home/Pictures/a.jpg"] }
```

Records 1 to 200 files as used now; the last path is the newest. A file used before moves to the front. Folders, special files and files the account cannot read are skipped. Every path must resolve to an existing entry, or nothing is recorded: a path outside the mounts returns `403 ACCESS_DENIED`, a missing one `404 NOT_FOUND`, an empty or longer list `400 VALIDATION_ERROR`. Success returns `204`.

```http
DELETE /api/v1/recent
```

Clears the account's list and returns `204`.
