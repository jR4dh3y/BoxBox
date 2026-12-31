# Search, Gallery and Processing API

Search indexed folders by name, words and meaning, list the gallery, keep smart folders and collections, rename many files at once, and choose who processes data. All routes need an access token; see [API reference](api.md). How indexing works for people is in [Search and gallery](search-and-gallery.md).

Every item these routes return was opened as the signed-in account just before the response was written. BoxBox grants apply, and in NAS mode the account's own filesystem permissions do too, so a file whose access was removed outside BoxBox disappears from search, the gallery, smart folders and collections at the next request. Thumbnails come from the usual [preview route](api-transfers.md), which opens the file as the account as well.

## Items

Search results, gallery items, smart folder items and collection items share one shape. It is a [file entry](api-files.md#list-a-directory) with what the catalog read from the file:

```json
{
  "name": "IMG_2041.jpg",
  "path": "home/Pictures/Lisbon/IMG_2041.jpg",
  "size": 3184211,
  "isDir": false,
  "modTime": "2026-12-27T09:12:44Z",
  "permissions": "-rw-r--r--",
  "mimeType": "image/jpeg",
  "kind": "image",
  "date": "2026-12-26T14:03:11",
  "takenAt": "2026-12-26T14:03:11",
  "width": 3000,
  "height": 4000,
  "camera": "Google Pixel 9"
}
```

| Field | Meaning |
| --- | --- |
| `kind` | `folder`, `image`, `video`, `audio`, `pdf`, `document`, `text`, `archive` or `other`. |
| `date` | What the gallery groups by: the capture time, or the modified time when the file records none. It is a local wall-clock time without a zone, as cameras write it. |
| `takenAt` | The capture time the file itself records, when it records one. |
| `width`, `height` | Pixels as shown, after the photo's rotation. |
| `durationMs` | Length of audio and video. |
| `camera` | The camera or phone that took a photo. |

## Search

```http
GET /api/v1/search?path=home&q=tram%20ticket
```

```json
{
  "path": "home",
  "query": "tram ticket",
  "results": [
    {
      "name": "Receipts December.pdf",
      "path": "home/Documents/Receipts December.pdf",
      "kind": "pdf",
      "date": "2026-12-20T09:30:00",
      "match": {
        "kind": "text",
        "source": "pdf",
        "page": 3,
        "snippet": [
          { "text": "Carris " },
          { "text": "tram", "match": true },
          { "text": " 28, single " },
          { "text": "ticket", "match": true },
          { "text": " 3.10 EUR" }
        ]
      }
    }
  ],
  "count": 1,
  "coverage": "catalog",
  "indexing": [],
  "meaning": "on"
}
```

Both `path` and `q` are required. Every word must appear in a name for a name match. Results list name matches first, then matches by words inside files and by meaning, best first.

| `match.kind` | The file matched by |
| --- | --- |
| `name` | its name. |
| `text` | words inside it. `source` says where: `text`, `pdf`, `tags` (a recording's title, artist and album), `ocr` (words a reading model found in a picture or a scan) or `speech` (words spoken in a recording). `page` is a PDF page or slide from 1; `atMs` is a moment in a recording. |
| `meaning` | similarity to the search, from the processor's search model. `source` is `media` when the photo, video frame or sound matched, else where the matching words came from. |

`coverage` is `catalog` when the whole folder is indexed and scanned, `partial` when only part of it is, and `names` when none of it is. Outside the catalog, results come from a folder-by-folder scan of names, as before. `indexing` lists indexed folders inside `path` that are still being scanned. `meaning` is `on`, `off` (no processor, or paused), `unavailable` (the processor did not answer) or `limit` (the monthly limit is reached).

Hidden entries follow the rules of [Search](api-files.md#search).

## Gallery

```http
GET /api/v1/library/folders
```

```json
{ "folders": [ { "path": "pictures", "name": "pictures", "state": { "kind": "ready" } } ] }
```

Lists the indexed folders the account can see, by the paths the account reaches them by. A member granted `pictures` sees that part of an indexed `home` folder as `pictures`. `state.kind` is `indexing` (with `seen`, the items found so far), `ready`, `paused` or `unavailable`. Use it for the gallery's folder choice and to tell an empty gallery from one still being indexed. Owners see more in [Indexed folders](#indexed-folders-owners).

```http
POST /api/v1/library/query
```

```json
{
  "query": { "kinds": ["image", "video"], "scope": ["home/Pictures"], "date": { "from": "2026-12-01", "to": "2026-12-31" } },
  "cursor": "",
  "limit": 200
}
```

```json
{ "items": [ { "name": "IMG_2041.jpg", "path": "home/Pictures/Lisbon/IMG_2041.jpg", "kind": "image", "date": "2026-12-26T14:03:11" } ], "next": "eyJrIjox..." }
```

A query lists cataloged files, not folders. Pass `next` back as `cursor` for the following page; it is absent on the last page. `limit` is 1 to 500, 200 by default.

| Query field | Meaning |
| --- | --- |
| `scope` | Virtual folders to list from. Empty means every indexed folder the account can see. |
| `text` | Words in the name or inside the file. |
| `kinds` | Any of the kinds above. |
| `date` | `{ "from": "YYYY-MM-DD", "to": "YYYY-MM-DD" }`, either end optional, or `{ "lastDays": 30 }`. Matches `date`. |
| `modified` | The same, for the modified time. |
| `size` | `{ "min": bytes, "max": bytes }`. |
| `camera` | The camera name, ignoring case. |
| `extensions` | Extensions without the dot. |
| `includeHidden` | Also list hidden files and files in hidden folders. |
| `sort` | `date` (default), `modified`, `name`, `size`, or `relevance` with `text`. |
| `order` | `desc` (default, `asc` for `name`). |

```http
POST /api/v1/library/timeline
```

```json
{ "query": { "kinds": ["image", "video"] } }
```

```json
{ "months": [ { "month": "2026-12", "count": 214 }, { "month": "2026-11", "count": 88 } ] }
```

Counts the query's files per month, newest first, for the gallery's date rail. Counts follow BoxBox grants; in NAS mode they can include files the account's filesystem permissions hide, which the query itself leaves out.

## Smart Folders

A smart folder is a saved query that updates as files change. Each account sees only its own.

```http
GET    /api/v1/smart-folders
POST   /api/v1/smart-folders              { "name": "December photos", "query": { ... } }
PATCH  /api/v1/smart-folders/{id}         { "name": "...", "query": { ... } }
DELETE /api/v1/smart-folders/{id}
GET    /api/v1/smart-folders/{id}/items?cursor=&limit=
```

```json
{
  "smartFolders": [
    {
      "id": "9f1c...",
      "name": "December photos",
      "query": { "kinds": ["image"], "date": { "from": "2026-12-01", "to": "2026-12-31" } },
      "count": 214,
      "cover": [ { "name": "IMG_2041.jpg", "path": "home/Pictures/Lisbon/IMG_2041.jpg", "kind": "image", "date": "2026-12-26T14:03:11" } ],
      "createdAt": "...",
      "updatedAt": "..."
    }
  ]
}
```

`count` is how many files match now. Like the gallery's month counts, it follows BoxBox grants, so in NAS mode it can include files the account's filesystem permissions hide. `cover` holds up to four [items](#items) for the folder's card: the first the account can open, in the folder's order. Create and update answer with the same shape. Items answer as `{ "smartFolder": {...}, "items": [...], "next": "..." }`.

## Collections

A collection keeps files someone picked, from any folder, indexed or not. Each account sees only its own. A collection follows its files when BoxBox renames them, and when an indexed folder sees them moved.

```http
GET    /api/v1/collections
POST   /api/v1/collections                    { "name": "Wedding picks", "paths": ["home/Pictures/IMG_1.jpg"] }
PATCH  /api/v1/collections/{id}               { "name": "..." }
DELETE /api/v1/collections/{id}
GET    /api/v1/collections/{id}/items
POST   /api/v1/collections/{id}/items         { "paths": [...] }
POST   /api/v1/collections/{id}/items/remove  { "paths": [...] }
```

```json
{
  "collection": { "id": "4be0...", "name": "Wedding picks", "count": 2, "cover": [ { "name": "IMG_1.jpg", "path": "home/Pictures/IMG_1.jpg", "kind": "image", "date": "..." } ], "createdAt": "...", "updatedAt": "..." },
  "items": [ { "name": "IMG_1.jpg", "path": "home/Pictures/IMG_1.jpg", "kind": "image", "date": "..." } ],
  "missing": ["home/Pictures/IMG_2.jpg"]
}
```

`missing` lists items that are gone or that the account can no longer open. `count` counts every item, including missing ones. `cover` holds up to four [items](#items) for the collection's card: the first the account can open, newest added first. The list and create answers carry both. Adding takes up to 1,000 paths at once; each must open as the account.

## Bulk Rename

```http
POST /api/v1/rename
```

```json
{
  "items": [
    { "path": "home/Pictures/IMG_2038.jpg", "name": "Lisbon 001.jpg" },
    { "path": "home/Pictures/IMG_2041.jpg", "name": "Lisbon 002.jpg" }
  ],
  "dryRun": false
}
```

```json
{
  "items": [
    { "path": "home/Pictures/IMG_2038.jpg", "name": "Lisbon 001.jpg", "newPath": "home/Pictures/Lisbon 001.jpg", "status": "renamed" }
  ],
  "renamed": 2
}
```

Each item keeps its folder and gets `name`. BoxBox renames every item or none, up to 5,000 at once. A name another item of the same request gives up is free, so swapping names and shifting numbers work. With `dryRun`, it only checks.

| `status` | Meaning |
| --- | --- |
| `ready` | Would be renamed (dry run). |
| `renamed` | Renamed. |
| `unchanged` | The new name is the old one. |
| `taken` | Another item already has the name. |
| `duplicate` | Two items of the request would get the same name, or one item is listed twice. |
| `invalid` | The name cannot be used; `message` says why. |
| `denied` | The account cannot rename the item, or its folder is read-only. |
| `missing` | The item is gone. |
| `failed` | Renaming stopped part way, and every item went back to its old name. |

When any item is `taken`, `duplicate`, `invalid`, `denied` or `missing`, nothing is renamed and the response is `409` with the same body.

```http
POST /api/v1/content-types
```

```json
{ "paths": ["home/Pictures/IMG_2044.png"] }
```

```json
{ "items": [ { "path": "home/Pictures/IMG_2044.png", "type": "a JPEG image", "mimeType": "image/jpeg", "extensions": ["jpg", "jpeg", "jpe", "jfif"], "mismatch": true } ] }
```

Reads up to 2,000 files' first bytes. `mismatch` is `true` when the extension names a different known type than the contents; `extensions` lists the usual ones for the contents, best first. Text files and unknown extensions never mismatch.

## Indexed Folders (owners)

```http
GET    /api/v1/catalog
POST   /api/v1/catalog/folders          { "path": "home/Pictures", "readContents": true }
PATCH  /api/v1/catalog/folders/{id}     { "readContents": false, "consent": ["text", "photos"] }
DELETE /api/v1/catalog/folders/{id}
POST   /api/v1/catalog/rescan           { "folderId": 3 }
POST   /api/v1/catalog/pause            { "paused": true }
POST   /api/v1/catalog/exclusions       { "kind": "name", "value": "node_modules" }
DELETE /api/v1/catalog/exclusions/{id}
POST   /api/v1/catalog/rebuild
POST   /api/v1/catalog/forget           { "folderId": 3 }
```

```json
{
  "paused": false,
  "pollMinutes": 10,
  "folders": [
    {
      "id": 3,
      "path": "home/Pictures",
      "name": "Pictures",
      "addedBy": "mira",
      "addedAt": "2026-12-28T10:00:00Z",
      "readContents": true,
      "state": { "kind": "indexing", "seen": 4200 },
      "watch": { "kind": "live" },
      "files": 18204,
      "pending": 310,
      "scannedAt": "2026-12-28T10:04:12Z",
      "consent": ["photos"]
    }
  ],
  "exclusions": [ { "id": 1, "kind": "name", "value": "node_modules" } ],
  "storage": { "settingsBytes": 98304, "catalogBytes": 41943040, "thumbnailBytes": 0 }
}
```

Only owners use these routes; others get `403 OWNER_REQUIRED`. In NAS mode BoxBox reads a folder as the owner who added it, so it indexes what that account can open. A folder inside or around an indexed folder is refused with `409`.

`state.kind` is `indexing`, `ready`, `paused` or `unavailable` (with `reason`). `watch.kind` is `live` when the kernel reports changes, or `polling` with `reason`: `network` for NFS, SMB, FUSE and other mounts that other machines write to, `limit` when the system's limit on watched folders is reached, or `unsupported`. A polling folder is checked every `pollMinutes` and read in full once a day.

`readContents: false` indexes names, sizes and dates only. Without `readContents`, a folder on a network mount starts with names only, since reading its contents would download every file: NFS, SMB, and FUSE mounts of other machines or cloud storage such as rclone, sshfs and s3fs. Every other folder, including local FUSE pools such as mergerfs, starts with contents read. Exclusions are a `name` pattern (`*` and `?`, matching any entry's name) or a `path` (a virtual folder and everything below it). New servers start with exclusions for caches and build output such as `node_modules` and `.git`.

`rebuild` deletes the catalog and indexes every folder again; folders, exclusions, consent, smart folders, collections and usage stay. `forget` deletes what the processor made from one folder (or, without `folderId`, from all): words read from scans and recordings, and every vector. It also withdraws that folder's consent, so nothing is sent again until an owner allows it.

## Processing (owners)

```http
GET  /api/v1/processing
PUT  /api/v1/processing        { "provider": "ollama", "endpoint": "http://192.168.1.20:11434", "embedModel": "embeddinggemma-2", "readModel": "gemma4:e2b", "limit": { "requests": 50000, "tokens": 0 } }
POST /api/v1/processing/test   (same body; checks the models without saving)
POST /api/v1/processing/pause  { "paused": true }
```

```json
{
  "provider": "ollama",
  "endpoint": "http://192.168.1.20:11434",
  "embedModel": "embeddinggemma-2",
  "readModel": "gemma4:e2b",
  "keySet": false,
  "destination": { "kind": "local-network", "host": "192.168.1.20:11434" },
  "paused": false,
  "limit": { "requests": 50000, "tokens": 0 },
  "usage": { "month": "2026-12", "requests": 12400, "tokens": 3100000, "bytesSent": 734003200 },
  "state": { "kind": "working", "waiting": 1200 },
  "sends": [ { "folderId": 3, "path": "home/Pictures", "kinds": ["photos", "scans"] } ],
  "inputs": { "image": true, "audio": true }
}
```

`provider` is `off` (the default: nothing leaves the server), `ollama`, `openai` (any OpenAI-compatible server, such as vLLM, SGLang, LM Studio or llama.cpp) or `gemini` (the Gemini API). Empty endpoints and models take each provider's defaults. API keys are read only from `processing.api_key` or `BOXBOX_PROCESSING_API_KEY`; `keySet` says whether one is there. When `processing.provider` is set in `config.yaml` or the environment, `managedBy` says which and `PUT` answers `409 CONFIG_LOCKED`.

`destination.kind` is `this-server`, `local-network` or `internet`. Changing the processor withdraws nothing, but consent is kept per processor: a folder that agreed to send photos to one server sends nothing to another until an owner allows it. The kinds a folder may send are `text` (text BoxBox read from documents), `photos` (images, scaled to 768 pixels), `scans` (pictures and scanned pages read for their words), `audio` and `video` (frames, and 30-second stretches of sound).

Vectors from EmbeddingGemma and the Gemini API keep their first 256 values, which both models are trained to allow; vectors from other models are kept whole. A change of model or length starts the vectors again.

`limit` is per calendar month; `0` means no limit. When a limit is reached, processing and search by meaning stop until the next month or a higher limit. `state.kind` is `off`, `idle`, `working`, `paused`, `limit`, `unreachable` or `key-missing`.

## Live Updates

The WebSocket sends `{"type": "catalog_changed", "payload": {"version": 12}}` when indexed files change, at most once a second. Open galleries, smart folders and collections fetch again. `catalog_status` says indexing or processing progress changed; only owners' settings act on it. Neither carries paths.
