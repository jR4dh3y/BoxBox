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

Up to three entries of a directory, for its grid tile: pictures the server can thumbnail first, then by name. Only the first 64 entries are read, so a huge folder costs no more than a small one. Hidden entries are left out unless `hidden=1`. Each entry carries its full `path`.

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

The same route saves file content when the body holds `content`. The body must hold exactly one of `content` and `mode`, not null. Errors:

| Status | Code | When |
| --- | --- | --- |
| `400` | `VALIDATION_ERROR` | `mode` is above `511` (`0o777`), negative or not a number; the body holds both fields, neither, or a null one; the item is a link. |
| `403` | `PERMISSION_DENIED` | The mount is read-only in BoxBox, or the kernel refused: the item belongs to someone else, or is immutable or append-only (`Only the owner can change these permissions, and only if the item is not locked`). |
| `403` | `PERMISSION_DENIED` | The item has setgid and the server's file identity is neither root nor in its group, so the kernel would clear setgid along with the change. Nothing is changed (`You are not in this folder's group, so changing its permissions would stop new files from inheriting the group.`). |
| `403` | `PERMISSION_DENIED` | The server did not foresee that case and the kernel cleared setgid along with the change. The server puts the old permission bits back; setgid stays cleared until an administrator sets it again. |
| `403` | `READ_ONLY` | The kernel holds the file system read-only. |
| `404` | `NOT_FOUND` | The item does not exist. |
| `501` | `VALIDATION_ERROR` | The server does not run on Linux. |

To change everything inside a folder, start a [`chmod` job](api-system.md#jobs).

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

