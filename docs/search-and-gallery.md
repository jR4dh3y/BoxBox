# Search and Gallery

BoxBox can index folders you choose. Indexed folders answer searches by name, by the words inside files, and by meaning, and they fill the gallery, smart folders and collections. Folders you do not index still answer searches by name, as before.

Nothing leaves your server unless an owner chooses a processor and allows a folder to send data to it. The API is in [Search, gallery and processing API](api-library.md).

## Index a folder

1. Open **Settings → Search**. Only owners see it.
2. Select **Add folder** and pick a folder.
3. Wait until the folder says **Ready**. Search works while it indexes; results from the part not read yet come from names only.

BoxBox reads a folder as the owner who added it. In [NAS mode](nas.md) that is the owner's NAS account, so BoxBox indexes only what that account can open. A folder inside or around an indexed folder cannot be added again.

For each file, BoxBox keeps its name, size and dates, and reads:

| Files | What BoxBox reads |
| --- | --- |
| Photos (JPEG, HEIC, AVIF, PNG, WebP, TIFF, camera raw) | Capture time, size in pixels, camera |
| Video (MP4, MOV, MKV, WebM) | Recording time, length, size in pixels |
| Audio (MP3, FLAC, M4A) | Length, title, artist and album |
| PDF | The text of each page |
| Word, Excel, PowerPoint, OpenDocument, EPUB | Their text, by slide for presentations |
| Text, Markdown, code, subtitles, HTML, CSV | Their text, up to 1 MB |

Turn off **Read contents** for a folder to keep only names, sizes and dates. A folder on a network mount, such as an NFS or SMB share or a cloud drive mounted with rclone, starts with it off, because reading contents there downloads every file. Turn it on when the connection can take it. Hidden files are indexed by name only.

### How changes are noticed

| Folder | How BoxBox notices changes |
| --- | --- |
| On a local disk | At once. The kernel reports every change, including ones made by Samba, an NFS server, Syncthing or a shell. |
| On a network or FUSE mount (NFS, SMB, rclone) | Every 10 minutes, from folder modified times, and in full once a day. Settings says **Checked every 10 min**. |
| After BoxBox was stopped | At start, with one pass over every indexed folder. |

Changes BoxBox makes itself, such as uploads, renames and jobs, update the catalog at once on every kind of folder. Opening a folder checked on a timer reads it again. If the system's limit on watched folders is reached, the remaining folders are checked on the timer too; raise `fs.inotify.max_user_watches` on the host to watch them live. Set `catalog.poll_minutes` or `BOXBOX_CATALOG_POLL_MINUTES` to change the interval.

### Exclusions, pause and rebuild

- **Exclusions** leave out names, such as `node_modules` or `*.tmp`, or whole folders. New servers start with exclusions for caches and build output.
- **Pause** stops indexing and processing. Resuming reads every folder again.
- **Rebuild** deletes the catalog and indexes every folder again. Indexed folders, exclusions, consent, smart folders, collections and usage stay.

The catalog lives in the data directory, in `catalog/boxbox.db` (settings, small) and `catalog/catalog.db` (what was read, rebuildable). Back up `boxbox.db`; `catalog.db` can always be rebuilt.

## Who sees what

Every search result, gallery photo, smart folder item and collection item is opened as the person asking, just before BoxBox shows it. BoxBox grants apply, and in NAS mode so do that person's filesystem permissions. A person whose access was removed, in BoxBox or outside it, stops seeing the file, its words and its thumbnail at their next search. Smart folders and collections belong to the person who made them.

## Gallery, smart folders and collections

- The **gallery** shows photos and videos from indexed folders by the date they were taken. Files that record no capture time use their modified time.
- A **smart folder** saves a filter, such as "photos taken in December 2026 in Pictures". It updates as files change.
- A **collection** keeps the files you pick, from any folder. It follows them when BoxBox renames them, or when an indexed folder sees them move.

Smart folders and collections are on the **Library** page, each shown as a card with its first few items. Every item opens in its real folder with **Show in folder**.

## Search results

Results are sorted into tabs by kind: photos, videos, documents and audio. **All** shows photos and videos first, as a strip, then the rest with the passage that matched: the page of a PDF, or the moment in a recording.

## Choose who processes data

With a processor, BoxBox can also find photos and documents by what they show or mean, read the words in scans, screenshots and photos of text, and transcribe recordings and videos. Without one, everything above still works, and BoxBox makes no requests to any model.

BoxBox does not run models. Choose one of these in **Settings → Search → Processing**:

| Processor | Where data goes |
| --- | --- |
| **Off** (default) | Nowhere. |
| **Ollama** | A server you run, on this machine or your network. |
| **OpenAI-compatible server** | A server you run, such as vLLM, SGLang, LM Studio or llama.cpp, or a hosted API that speaks the same protocol. |
| **Gemini API** | Google's servers. Needs an API key in the server's configuration. |

The defaults are two Google models that work together. **EmbeddingGemma 2** turns text, photos, video frames and sound into vectors, which is what search by meaning compares. **Gemma 4 E2B** reads text in images and transcribes speech. With Ollama:

```sh
ollama pull embeddinggemma-2
ollama pull gemma4:e2b
```

Run Ollama where it has the memory and, ideally, a GPU: EmbeddingGemma 2 needs about 1.3 GB, Gemma 4 E2B several more. A model that reads a page or transcribes a minute of audio takes seconds on a GPU and much longer on a CPU.

### Consent per folder

Choosing a processor sends nothing yet. For each indexed folder, an owner chooses what it may send:

| Kind | What is sent |
| --- | --- |
| Text | Text BoxBox read from documents |
| Photos | Images, scaled to 768 pixels |
| Scans | Images that look like pages, scaled to 1,600 pixels, to read their words; with the Gemini API, also PDFs without text |
| Audio | 30-second stretches of sound |
| Video | Up to 24 frames, and the soundtrack in 30-second stretches |

Consent belongs to one processor. A folder that agreed to send photos to your Ollama server sends nothing to the Gemini API until an owner allows it. Settings lists what each folder sends and where it goes: this server, your network or the internet.

### Budget, pause and deleting

- A monthly limit on requests, tokens or both stops processing, and search by meaning, until the next month. Tokens are counted as the processor reports them.
- **Pause** stops sending at once.
- **Delete what was processed** removes the words read from scans and recordings and every vector for a folder, and withdraws its consent.

Changing the search model makes BoxBox process files again, because vectors of different models cannot be compared. Which model and vector format BoxBox uses may change in later versions; the catalog is rebuilt when it does.

### Configuration

Set the processor in `config.yaml` or the environment to fix it; Settings then shows it and cannot change it.

```yaml
processing:
  provider: ollama            # off, ollama, openai or gemini
  endpoint: http://ollama:11434
  embed_model: embeddinggemma-2
  read_model: gemma4:e2b
  api_key: ""                 # or BOXBOX_PROCESSING_API_KEY
  monthly_requests: 0         # 0 means no limit
  monthly_tokens: 0
```

Each key has an environment variable: `BOXBOX_PROCESSING_PROVIDER`, `BOXBOX_PROCESSING_ENDPOINT`, `BOXBOX_PROCESSING_EMBED_MODEL`, `BOXBOX_PROCESSING_READ_MODEL`, `BOXBOX_PROCESSING_API_KEY`, `BOXBOX_PROCESSING_MONTHLY_REQUESTS` and `BOXBOX_PROCESSING_MONTHLY_TOKENS`. API keys are read only from these, never from the browser.

To run Ollama next to BoxBox with Docker Compose, add a service and point BoxBox at it:

```yaml
services:
  ollama:
    image: ollama/ollama
    volumes:
      - ollama:/root/.ollama
  boxbox:
    environment:
      - BOXBOX_PROCESSING_PROVIDER=ollama
      - BOXBOX_PROCESSING_ENDPOINT=http://ollama:11434
volumes:
  ollama:
```

## Rename many files

Select two or more items and choose **Rename**. Type the new name and insert parts such as a number, a date or the old name. The preview shows every new name before anything changes, and marks:

- names another item already has, or that two items would share;
- extensions that do not match the contents, such as a JPEG saved as `.png`.

BoxBox renames every item or none. Swapping two names, or shifting numbers, works.

## Limits

- PDF pages are read from their text. Scanned pages without text are read only by the Gemini API, which takes the PDF whole; model servers read scanned images, not scanned PDFs.
- PDFs over 512 MB and pages past 2,000 are not read. Text past 2 MB per file is dropped.
- Words in scans and recordings come from a model and can be wrong.
- The gallery's month counts and a smart folder's count follow BoxBox grants. In NAS mode they can include files your filesystem permissions hide; the files themselves are still hidden.
