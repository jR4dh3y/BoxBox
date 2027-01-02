# BoxBox Desktop

A native Windows and Linux file manager with the BoxBox look, written in Rust with [GPUI](https://gpui.rs) 0.3. It replaced the Electrobun/CEF desktop app. Local files use Rust directly; a BoxBox server is browsed through its `/api/v1` endpoints, Google Drive through Google's own API, and an S3-compatible bucket through the S3 API. [`UI_MAP.md`](UI_MAP.md) lists what exists and what is left.

## Where the look comes from

| Svelte source | GPUI module |
| --- | --- |
| `routes/layout.css` tokens | `src/theme.rs` |
| `Sidebar.svelte` (Drives, Places, Trash, Favorites) | `src/ui/sidebar.rs` |
| `desktop/BrowseWorkspace.svelte` tab strip | `src/ui/tabs.rs` |
| `Toolbar.svelte`, `EditablePathBar.svelte`, compact `SearchBar.svelte` | `src/ui/toolbar.rs` |
| `FileList.svelte` | `src/ui/file_list.rs` |
| `FileGrid.svelte` | `src/ui/file_grid.rs` |
| `DriveCard.svelte`, `DriveList.svelte` | `src/ui/drives.rs` |
| `StatusBar.svelte` | `src/ui/status_bar.rs` |
| `utils/format.ts`, `utils/fileTypes.ts`, `browse/sortFiles.ts` | `src/format.rs`, `src/sort.rs` |

Icons are the frontend's own Lucide glyphs, extracted from `frontend/node_modules/lucide-svelte` into `assets/icons/` by `scripts/extract-icons.ts`. Fonts resolve through fontconfig, as the browser resolves the CSS `sans-serif` and `monospace` stacks.

Browse behavior includes drive/folder navigation, history, breadcrumbs, tabs, list/grid views, sorting, selection, refresh, search and settings. A rendered GPUI workflow verifies local and remote create/edit/rename/copy/delete, local Trash restore, folder favorites, remote share creation/revocation and wallpaper persistence. Both split panes render. Native chooser interaction, full preview/transfer behavior and exact visual parity remain open; see [`UI_MAP.md`](UI_MAP.md).

### Dragging files to other apps

Drag a row or tile out of the window to drop it into another app, such as a file manager, browser, or editor. Dragging a selected item carries the whole selection. GPUI 0.3 starts drags to other apps only on Wayland and macOS, and only with the files on disk when the drag starts, so `src/drag_out/` implements the X11 drag-and-drop protocol (XDND v5) itself, offering the files as `text/uri-list` with the copy action.

Local files are handed to other apps by their real filesystem paths. Remote files are staged into a private `$TMPDIR/boxbox-gpui-drag-*` folder. A server's folders arrive as its ZIP archive; Google Drive folders arrive as folders, with Docs converted. The staged copies are not deleted automatically.

On Wayland the drag is handed to the compositor when the pointer leaves the window (`src/drag_out/wayland.rs`). macOS and Windows are not implemented.

### Wayland

The app is a native Wayland client on Niri, Hyprland and sway. It draws on the GPU the compositor uses (the `linux-dmabuf` main device), so on a laptop with two GPUs frames do not cross between them, and it loads only that GPU's Vulkan driver. Set `GPUI_DEVICE_ID` to a PCI device ID (such as `25a2`) to choose a GPU yourself, or start with `WAYLAND_DISPLAY=` to use XWayland.

### Search, Gallery and Library

Search uses LocalSearch on Linux and Windows Search on Windows. Outside indexed folders, BoxBox walks the folder for matching names. Open **Gallery** to browse photos and videos by month. It uses folders from the system index when available and falls back to Pictures and Videos. A gallery or smart folder walk reads up to 200,000 entries per folder.

Use **Save as smart folder** to keep a search or gallery filter. Add selected files to a collection to keep a fixed set. **Library** shows both. Local views stay on this computer. From a paired BoxBox folder, Gallery and Library use that server and your account there. Owners manage [indexed folders and processing](../docs/search-and-gallery.md) in the web app. Google Drive and buckets have no BoxBox catalog.

Select several files and press **F2** to preview a pattern, check for conflicts and rename the selection. Press **Ctrl+Z** to undo. On buckets, each rename copies and deletes an object. If a later rename fails, earlier changes remain and Undo applies to the completed changes.

The two LocalSearch integration tests run with `BOXBOX_LOCALSEARCH_FIXTURE` set to a test folder on an isolated D-Bus session. Index its `indexed` folder recursively and `single` at one level. The tests expect `indexed/docs/receipt.txt` containing “tram ticket”, an image at `indexed/Photos/2024/blue.jpg`, a video with a duration at `indexed/Photos/clip.mp4` and `single/sub/nested.txt`. Run `cargo test --bin boxbox-gpui -- --ignored a_live_index_answers the_system_index_answers_names_and_words` from this directory.

### Devices and network locations

The sidebar lists disks from UDisks2, and phones and network shares from GVfs, both over D-Bus. A row shows how full a mounted volume is, a mark when it is read-only, and is dimmed while unmounted; an encrypted volume shows a lock and asks for its passphrase. Type `smb://server/share`, `sftp://user@host/path` or `ftp://host` in the location bar (Ctrl+L) to mount and open a network location. Network backends are GVfs packages: `gvfs-smb` for SMB, `gvfs-mtp` for phones.

### Quick Look

Press Space on a file to preview it over the folder, and Space or Escape to close it. The arrow keys, or the strip of the folder's items along the bottom, step through the folder, and Enter opens the file in its app. The controls fade away while the pointer rests. Pictures zoom with the wheel, `+`, `-` and a double click, move when dragged, and turn with `R` (`Shift+R` turns back). PDFs scroll through every page, zoom with Ctrl and the wheel, and turn with `R` too. A touchpad pinch zooms pictures, PDFs and text about its centre; on Wayland, turning two fingers past 40° also turns the picture or pages a quarter. Text opens in [GPUI Kit](https://gpui-kit.com)'s code editor, read-only and uncoloured: lines are numbered, `W` wraps them, Ctrl+F or `/` finds, and the mouse selects and Ctrl+C copies. Open in App gives a real editor's colours. Text sizes up with Ctrl and the wheel or `+`. Quick Look keeps the keyboard until the text is clicked or searched, so the arrow keys step through the folder; Escape gives it back. Video and audio play with seek, mute and a volume slider; the volume carries to the next file. Other types show their thumbnail.

The Details panel (F11) shows the same preview of the selected file above its details, at its final size from the moment it is selected; a video shows its thumbnail until Play. Drag the panel's left edge to size it.

PDFs, video, audio and archives are read in a helper process, the same program started again, so a broken or hostile file takes down only the helper. On Linux, playback uses GStreamer and PDF pages use Poppler's GLib library. Both are loaded when they are needed, so BoxBox starts without them. On Debian and Ubuntu, `sudo apt install gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-libav libpoppler-glib8t64` covers common formats. On Windows, playback uses Media Foundation's Media Engine and PDF pages Windows' own renderer; Windows N needs the Media Feature Pack for video.

An archive's menu has Extract and Extract to…. They use libarchive: `libarchive13` on Linux, and on Windows the copy Explorer extracts with (`archiveint.dll`, Windows 10 1809 and later). They read ZIP, 7z, RAR, tar and its compressions, and ISO. A single item keeps its own name; several go into a folder named after the archive. Extraction stops before it would leave less than 1 GB (or a twentieth of a small drive) free.

### Naming files and folders

Press **Ctrl+Shift+N** for a folder or **Ctrl+Shift+E** for a file. Use the prompt title or **Ctrl+K** to switch commands. Rename appears when one item is selected. Escape returns to the draft, and a second Escape closes it. **F2** still edits a name in place.

### First run and Add location

BoxBox opens straight into your files. To connect another location, choose **Add location** at the bottom of Drives in the sidebar. You can pair a BoxBox server, connect Google Drive or add an S3-compatible bucket. Tab or the arrow keys move between choices. Enter or Space opens the selected connection. Click **×** or press Escape to return to your files.

For a pairing code, open **Settings → Account → Devices → Pair a desktop** on the server.

**Connect Google Drive** appears when the build includes BoxBox's Google client or rclone has an unused Google Drive remote. Opening **Add location** checks for rclone in the background. Otherwise, use **Settings → Connections → Add Google Drive → Use your own Google credentials**.

### Google Drive

Settings → Connections → **Add Google Drive**, or Add location → **Connect Google Drive**, connects a Google account on this computer. **Sign in with Google** opens Google's account choice and consent page in the browser; when it is done, My Drive opens in the window and appears in the sidebar and on the Overview as **Google Drive · Direct** ("This computer connects to Google. Your home server can be offline."). This computer talks to Google itself, so the home server can be offline: no Drive credential, listing or file goes through a BoxBox server. A paired server's drive that the server mounts with rclone (`fuse.rclone`) is labelled **〈drive〉 · Via 〈server〉** instead ("Your files pass through 〈server〉. It needs to be online."); it is not called Google Drive, since rclone reaches many clouds. If Google stops accepting the sign-in (revoked, or expired), the account shows as signed out, and opening it offers **Sign in with Google** again. **Disconnect Google Drive** stops the account on this computer at once, closing its tabs, Back and Forward places and previews even when Google cannot be reached, then revokes the sign-in at Google and forgets it; the files stay in Google Drive. Accounts are saved in their own `google_drives` list in the settings file, so older BoxBox builds still read every saved server.

Nothing in Google Drive is renamed or deleted from here: New File, New Folder, Rename, Hide, Delete, Trash and shared links are not offered for it. Files and folders can be copied in (see **Copying in**). Folders open by their Drive ID (`my-drive/<folderId>/…/<fileId>`), so two files with the same name stay two items, and the path bar, tabs and Back menu show their names. Nothing is renamed: when two items in a folder share a name, the list and the grid show what tells them apart beside the name (modified time and size, the owner when the owners differ, and the end of the Drive ID when everything else matches), and the hover card and the Details panel name the owner and the ID.

**Looking at files.** Quick Look and the Details panel preview Drive files as they preview a server's: the file is fetched straight from Google into a private folder (up to 256 MB, stopped when you move on) and removed with the preview. Google Docs, Sheets and Slides are previewed as PDFs that Google converts; Drawings as pictures. Thumbnails are the ones Drive makes, fetched with this computer's sign-in, and only from Google's own picture hosts. Enter or Open in App downloads a copy and opens it in its app: a Doc as `.docx`, a Sheet as `.xlsx`, Slides as `.pptx`. A file that gives no file opens in Google Drive in the browser instead, and Quick Look and the Details panel say why and offer **Open in Google Drive**: its owner turned off downloading, it is a kind Drive has no file of (Forms, Sites and the like), or Google refused to convert it because the result would pass its 10 MB export limit. Every Drive item's menu has Open in Google Drive.

**Copying out.** Copy and Paste, a drag onto a folder or a sidebar drive, the item menu's **Copy To** (this computer's places and drives, and every paired server's drives) and Ctrl+D (Download, into a folder you pick) go through the normal transfer, with progress, Cancel and the questions it asks. A Doc arrives as `Report.docx`, and the conflict question and the job say so. Nothing moves out of Google Drive. Folders are walked item by item, so two same-named files in one Drive folder ask about the name like any other. A shortcut to a file copies its target, fetched by ID with its resource key, under the shortcut's name with the target's extension (`Paper` to `paper.pdf` arrives as `Paper.pdf`); refreshing the shortcut's folder reads the target again. A shortcut to a folder asks first (**Skip** or **Copy the Folder**, with Do this for the rest), a shortcut that leads back into a folder being copied is left out, and one whose target is gone or no longer shared is explained. Names are made safe before anything is written: no path separators, no `.` or `..`, at most 240 bytes, and on Windows none of the characters or device names it refuses. Dragging Drive items into another app stages each in a folder of its own; with no one to ask there, shortcuts to folders and files that give no file are left out and the window names them, names that meet inside a folder are both kept, and an item that cannot be fetched fails the drag with a notice rather than arriving as a partial folder.

**Copying in.** Paste, a drop onto a Drive folder or onto the account in the sidebar, and files dropped or pasted from another app copy into Google Drive through the same transfer, with progress, Cancel and its questions. Cut and Paste, or a Shift-drag, moves: the original is removed (to Trash on this computer) only after Drive reports the same size and MD5 checksum as the bytes sent. Copies within one Google account are not offered yet.
- The first copy into an account asks once: **Allow BoxBox to add files to your Google Drive?** with **Continue in browser** and **Cancel**. Continue opens Google's page for the same account, asking for `drive` on top of what it allowed before. BoxBox checks that Google granted it, keeps the new sign-in in the keyring in place of the old one under the same connection, and the copy goes on. Cancel, a refusal on Google's page, or unticking that access copies nothing ("Nothing was copied to Google Drive. BoxBox was not allowed to add files.") and the account keeps working as before. If Cancel comes after Google already said yes, BoxBox keeps nothing and revokes that sign-in; Google then ends the account's whole sign-in for BoxBox, so BoxBox asks to sign in again. An rclone remote stays read-only.
- Files up to 5 MiB go in one multipart request. Larger ones go through a resumable upload session in 8 MiB chunks: after a dropped connection or a 5xx answer, BoxBox asks Google how much arrived and goes on from there, waiting 1 s, 2 s, 4 s and so on up to 32 s between tries. A chunk Google answers without taking any of it counts as a failed try too; eight failed tries in a row end the upload with "Google Drive stopped accepting this upload." and Retry or Skip. The session's address stays in memory for that upload only. Cancel ends it at Google, and Disconnect stops it before anything more is sent. Each new file and folder is created with an ID Google gave beforehand, so a retry whose first try did arrive finds that item instead of making a second one. Like uploads to a server, each file is first staged in a private temporary folder.
- Folders are made as Drive folders, then filled item by item, so Retry on a failed file sends that file again and nothing else. Drive allows two items with one name, so a copy looks up the name first (a file only meets a file, a folder only a folder) and asks: **Skip**; **Keep both**, which adds a second item with the same name, told apart by the duplicate hints; **Replace**, which uploads the bytes as a new version of the file there, keeping its ID, sharing and version history; and **Merge** for two folders. Replace is not offered for a folder or for a Google document, form or shortcut.

**Shortcuts while browsing.** A shortcut to a folder opens its target, and the path bar and Back keep the shortcut's own place. A shortcut to a file acts as that file. One whose target was deleted or is no longer shared says so in plain words.

**Searching.** Search in a Google Drive location asks Google Drive itself, from what Drive already knows: names, contents and metadata. Nothing is downloaded, and BoxBox builds no catalog of the Drive. Typing searches names and contents; every word must match. The row under the toolbar shows where and what it looks for, and each chip opens its choices: **All of Google Drive** or **This folder only (not subfolders)**, because Drive's folder filter matches only what is directly in a folder; **Names only**; a type (Folders, Documents, Spreadsheets, Presentations, PDFs, Images, Videos, Audio); when the file was modified; and **Owned by me**. A chip that narrows the search has × to take it off. Results come in Drive's order, 100 at a time, and the next page loads as the list reaches its end. Each result shows the folder it is in and opens, previews and copies out as it does from there, so two files with the same name stay two results; two in one folder show what tells them apart after the folder, as its listing does. A shortcut in the results acts as its target, and This folder only inside a folder shortcut searches the target. A result inside a hidden folder stays hidden unless hidden files are shown. A result outside My Drive sits under **Shared with me**. `*` and `?` are plain text here. If Google cannot be reached, the list says so and offers **Retry**. If Google no longer accepts the sign-in, the account is signed out, nothing more is sent, and the list offers **Sign in with Google**.

None of this goes through a BoxBox server: listings, searches, previews, thumbnails, copies to this computer and uploads reach Google directly, so the home server can be offline.

The sign-in is OAuth for desktop apps: a one-off listener on `127.0.0.1` takes Google's answer, PKCE (S256) and a single-use `state` tie it to this sign-in, and it gives up after five minutes or on Cancel. It asks for `drive.readonly`, plus `openid email` to name the account. The first copy in asks the same account (`login_hint`, `include_granted_scopes`) for `drive` too. `drive` is needed because `drive.file`, the narrower scope, reaches only files BoxBox created or the person picked in Google's web Picker, so it cannot add a file to a folder they browse to here. The refresh token and the OAuth client's secret are kept in the keyring (the Secret Service schema `app.boxbox.GoogleDrive`, or `BoxBox/GoogleDrive/<id>` in Windows Credential Manager), apart from server credentials; access tokens stay in memory.

**Sign in with Google** uses BoxBox's own Google client, which release builds compile in from `BOXBOX_GOOGLE_CLIENT_ID` and `BOXBOX_GOOGLE_CLIENT_SECRET` (`cargo build` reads them; the app never reads them at run time). A build without them shows only **Use your own Google credentials**, which takes any client:

1. In the [Google Cloud console](https://console.cloud.google.com/), create a project and enable the Google Drive API.
2. Configure the OAuth consent screen. While the app is in Testing, add each Google account that will sign in as a test user; Google expires their refresh tokens after seven days, and BoxBox then asks to sign in again.
3. Add the scopes `.../auth/drive.readonly`, `.../auth/drive`, `openid` and `email`. `drive` is asked for only when files are first copied into Drive. Both Drive scopes are restricted: publishing the app beyond test users needs Google's verification for each.
4. Create an OAuth client ID of the type **Desktop app**, and paste its ID and secret under **Use your own Google credentials**. A desktop client's secret is not confidential; it is kept in the keyring all the same.

Drive API quota belongs to the Cloud project that owns the client.

**Google Drives rclone already has.** Someone who already uses rclone with Google Drive on this computer gets those remotes with one click. When rclone 1.67 or later is installed (on `PATH`, or on Windows where winget, Scoop and Chocolatey put it; Scoop's and Chocolatey's launchers are followed to rclone itself, so BoxBox starts and stops rclone directly; an rclone that another user could change or replace, such as one in a folder anyone may write to, is never started) and has `type = drive` remotes, the Google Drive screen lists them at the top under **Already connected on this computer**, each with **Use 〈remote〉**. A used remote is the location **〈remote〉 · Direct** in the sidebar and on the Overview, with the same Direct line, and opens at the remote's own root (My Drive, its shared drive or its `root_folder_id`). **Remove from BoxBox** takes it away: "Your existing connection and files will stay in place." With no rclone, an older one, or one whose Drive backend lacks the `query` command, nothing about rclone shows anywhere; BoxBox never installs rclone or asks anyone to. An rclone whose settings are encrypted gets one plain line instead of the list, and no password prompt; with `RCLONE_CONFIG_PASS` set, rclone reads them as it always does.

BoxBox talks to rclone, not to its config file (`rclone/`): one `rclone rcd` that it starts only when needed (a second after launch if a location is saved, past the first frames, else when the Google Drive screen or Add location opens; each saved location then connects on its own, so a slow account holds up no other), on a Unix socket in a folder only this user can open (on Windows, the `127.0.0.1` port rclone reports it took after BoxBox asked for any free one), behind a random user and password passed through its environment, again if it dies, and stops when nothing uses it and with the app (Linux kills it with BoxBox, Windows through a job object). The remotes come from `config/listremotes` and `config/get`, of which only the type and root settings are read; tokens are skipped as the answer is parsed and never kept. Only the remote's name is saved, in `rclone_drives` beside `google_drives`. BoxBox never creates, changes or removes a remote. Folders list by Drive ID with `<remote>,root_folder_id=<id>,show_all_gdocs=true:`, so Docs and Forms list as themselves and two files with one name stay two items; a file downloads by ID with `backend/command copyid` into a private folder beside its destination, written in place from start to end so BoxBox follows its progress, then moved into place, so it is on disk once; Cancel stops rclone's job, and a job ends with the rclone that ran it; Docs convert through `export_formats` as they do for a direct sign-in; shortcuts, which rclone resolves, follow the same rules as there. Not offered for these locations: search, because rclone's `query` reads every page of results before it answers and does not keep to the remote's root; thumbnails and Open in Google Drive, because rclone gives neither a thumbnail nor a web link; Shared with me; and copying in, because rclone writes by path, where a same-named file would be replaced instead of kept beside the new one. rclone has no call that reads one item by ID, so an item is known from the folder listing it came in. A paired server's `fuse.rclone` drive gets no "Connect directly on this computer" offer yet: the server reports its filesystem type and source, which do not say that it is Google Drive, which account or which root.

### S3-compatible storage

Settings → Connections → **S3-compatible storage** → **Add bucket**, or Add location → **S3-compatible storage**, adds one bucket as a location. Pick the storage provider and the dialog asks only for what it needs to find the bucket: **Amazon S3**, **Backblaze B2** and **Wasabi** a region, **Cloudflare R2** the account ID, and **MinIO or another** its endpoint URL (and a region only if it asks for one). Then the bucket's name, the access key ID and the secret access key ("Find these in your storage provider's dashboard under API keys."), and an optional folder of the bucket to show as its top. **Test connection** lists one key to prove the keys, the bucket, its region and this computer's clock; **Add bucket** runs the same test and keeps the bucket only when it passes. A refusal reads in plain words: wrong keys, no bucket of that name, keys not allowed to see the bucket, the bucket being in another region (named when the provider says which), the endpoint not answering, or this computer's clock being off (by how many minutes).

The bucket sits in the sidebar and on the Overview as **〈bucket〉 · S3**, with its provider and endpoint and the line "This computer connects to your storage provider directly." No request goes through a BoxBox server, so the home server can be offline. The secret access key is kept in the keyring under its own namespace (the Secret Service schema `app.boxbox.S3Bucket`, or `BoxBox/S3Bucket/<id>` in Windows Credential Manager); the rest goes in the settings file's own `buckets` list, which older builds skip. If the keyring no longer holds the secret, opening the bucket asks for it again. Each bucket has one connection that every tab, place and transfer shares; the Overview's Refresh checks it again without replacing it. **Remove from BoxBox** stops that connection everywhere at once, so a cut waiting to be pasted, Undo or a transfer under way fails with "This bucket was removed from BoxBox on this computer." and deletes nothing, then closes its tabs and history places and forgets it and its secret on this computer, after any Save still under way; the files stay in the bucket. Editing a field of the dialog drops an earlier test's result.

Prefixes show as folders and keys are paths (`bucket/2024/beach.jpg`). A key no path can name without doubt, with an empty, `.` or `..` step (`a//b`, `../x`), is left out of listings and stays in the bucket, and a listed key outside the folder asked for is dropped and logged; names are shown with control and direction characters replaced, and a folder hides a file of its own name. Quick Look, the Details panel, opening a file in its app, Copy and Paste, drags and Move To work as for a server's files, in 1 MB chunks that stop on cancel, and the bucket is a Move To and Copy To destination itself. Copying or dropping files in uploads them with progress, Cancel and the usual questions: files up to 8 MB go in one request, larger ones in 8 MB parts, and an upload that fails or is cancelled is aborted so no parts are left behind. New Folder makes an empty object ending in `/`. No write replaces what is there: right before each one, BoxBox asks the bucket whether the name is taken, and a taken name, or one the keys may not look at, is refused. Buckets cannot rename or move, so Rename and moves or copies inside the bucket copy every key on the provider (in parts above 5 GB, carrying the object's stored headers), and a move then deletes each original once its copy is confirmed and only if it was not cancelled; they say so first. A move inside the bucket or out of it reads one version of each file, by its ETag, and deletes the original only while it is still that version, so a file another app changed meanwhile stays. A write counts only when the provider answers with the result it should, or when HeadObject finds the object it made. A folder holding a key with a `.` or `..` step is not moved, copied or deleted inside the bucket, since no request can reach that key. They have no Trash, so Delete says the items are gone for good. Hide, shared links, search and thumbnails are not offered.

Requests are signed with AWS Signature Version 4 (`s3/sigv4.rs`, checked against AWS's published test vectors, with the `hmac` and `sha2` crates already in the tree). Amazon S3, B2 and Wasabi name the bucket in the host (virtual-hosted style) unless its name has dots; R2, MinIO and other endpoints get path style. Not tested against real providers: everything above runs against a fake S3 server that checks each request's signature.

## Screenshots

| List | Grid |
| --- | --- |
| ![List view](screenshots/list.png) | ![Grid view](screenshots/grid.png) |
| ![Folder opened](screenshots/navigate.png) | ![This PC](screenshots/this-pc.png) |

`screenshots/web-grid-reference.png` is the web app's grid view for comparison.

## Run

With no `BOXBOX_URL`, GPUI opens local files directly in Rust. Set `BOXBOX_ROOT` to use an isolated local root for a fixture. To connect to a self-hosted server, set `BOXBOX_URL`; set `BOXBOX_TOKEN` when the server requires a bearer token.

```sh
cd desktop
cargo run --release
BOXBOX_ROOT=/tmp/boxbox-fixture cargo run --release home
BOXBOX_URL=http://127.0.0.1:8080 BOXBOX_TOKEN=... cargo run --release media/movies
```

On Linux, GPUI needs Vulkan and the development packages for xkbcommon, wayland, X11/xcb, fontconfig and freetype. On Debian/Ubuntu, install them with:

`sudo apt install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan1 libx11-xcb-dev libxcb1-dev libfontconfig-dev libfreetype-dev`

On Windows, use Rust's <code>x86_64-pc-windows-msvc</code> toolchain, Visual Studio C++ Build Tools and a Windows SDK containing <code>fxc.exe</code>. Point <code>GPUI_FXC_PATH</code> to the x64 shader compiler for release builds. From the repository root:

~~~powershell
cargo run --locked --manifest-path desktop/Cargo.toml -- 'C:\Users\Public'
cargo test --locked --workspace --manifest-path desktop/Cargo.toml
pwsh -File scripts/package-windows.ps1
~~~

## Install

On Windows 11 x64, extract <code>boxbox-desktop-v&lt;version&gt;-windows-amd64.zip</code> and launch <code>boxbox.exe</code>. The Windows package uses Direct3D 11. Run <code>windows-explorer.ps1</code> from the extracted folder to add **Open in BoxBox** to Explorer's folder menu, or pass <code>-Uninstall</code> to remove it.

On Linux, release downloads hold a `boxbox-desktop-v<version>-linux-amd64.tar.gz` archive. Extract it and run `./install.sh` without sudo. It installs `boxbox` to `~/.local/bin` with a desktop entry and icon. Pass `--set-picker` to use it for other apps' Open and Save dialogs (the xdg-desktop-portal FileChooser; `boxbox --disable-picker` or Settings → General → Interaction undoes it), `--set-default` to make it the default folder handler, or `--uninstall` to remove it; settings in `~/.config/boxbox-gpui` are kept. From a checkout, `bun run install:desktop` builds and installs the same way.

Arch users can install `boxbox-bin` from the AUR. Each release also has x86_64 and aarch64 AppImages.

## Profiling

Set `BOXBOX_PROFILE` to a file to record where time goes:

```sh
BOXBOX_PROFILE=/tmp/boxbox.json cargo run --release
cargo run --release -- --profile-summary /tmp/boxbox.json
```

The summary ranks three things:

- **Journeys**: the time from an action until the frame that shows its result is painted. Recorded journeys are startup, opening a folder, loading drives, sorting, and search (first results and the complete result).
- **Spans**: work on any thread. Every `Api` call (`api.list`, `api.copy`, `api.thumbnail`, …), UDisks2 and GVfs calls, sorting, startup steps, and the root `render`. A span on the UI thread over 4 ms is listed separately because it blocks input.
- **Frames**: time from render to the end of paint, and how many frames took longer than 16.7 ms.

For a timeline, open the file in [ui.perfetto.dev](https://ui.perfetto.dev). Each thread is a track, and journeys are shown as async slices. The file is written as events arrive, so a trace from a killed app still opens. Without `BOXBOX_PROFILE`, each probe costs one atomic load.

To time something new, add `let _span = crate::profile::span("name");`. For a user action, call `crate::profile::journey(...)` and pass it to `crate::profile::ready` where the result is applied.

## Benchmark snapshot

Measured locally on Linux on 2026-11-05, using the same BoxBox server workload and a warm installed desktop runtime. Startup is measured from process launch until the first browse API/page-ready event; memory is settled RSS after approximately three seconds.

| Runtime | Startup | Settled RSS | Notes |
| --- | ---: | ---: | --- |
| GPUI | 177 ms | 113 MB | Native GPUI window plus bundled server |
| MyGo/WebKitGTK | 303 ms | 227 MB | MyGo host, WebKitGTK and private server |
| Electrobun/CEF | 413 ms | 705 MB | Production baseline, CEF helper process tree |

Against the Electrobun baseline, GPUI was approximately 57% faster to first browse request and used 84% less settled memory. These are local point-in-time measurements, not a release performance guarantee; repeat them on the target hardware before making a shipping decision. The benchmark infographic is available as a T3 Canvas artifact in the development workspace.

## Tests

```sh
cargo test
```

These test formatting, sorting, selection/history and a rendered GPUI filesystem workflow. The workflow automatically isolates its settings:

```sh
cargo test
# Build backend/cmd/server first, then run the same controls over HTTP:
BOXBOX_PARITY_SERVER=/absolute/path/to/server cargo test desktop_workflow
```

The rclone tests run against a fake `rclone rcd`. `scripts/rclone-lab/setup.sh` starts a fake Google Drive behind an HTTPS proxy, so a real rclone can be checked through BoxBox's own engine: `cargo test --release --bin boxbox-gpui -- --ignored rclone::live_test`, with the environment the script prints.

The workflow uses a temporary filesystem and, in remote mode, its own loopback Go process. The GPUI test platform cannot open a native file chooser, so wallpaper installation is invoked directly and subsequent settings controls are clicked.

On Linux, the preview and extraction tests use the real system libraries and make their samples with `ffmpeg`. Install them before `cargo test`; on Debian and Ubuntu, `sudo apt install ffmpeg gstreamer1.0-plugins-base libpoppler-glib8t64 libarchive13t64`. On Windows, the Media Engine tests skip on editions without Media Foundation; set `BOXBOX_TEST_VIDEO` to an H.264 MP4 to run the video test too.

## Regenerating icons

```sh
bun install --cwd frontend
bun run desktop/scripts/extract-icons.ts
```

Add the icon name to `ICONS` in the script and to the `icons!` list in `src/assets.rs`.

Add location uses the shared BoxBox logo and two assets in `assets/logos/`. The [Google Drive](https://fonts.gstatic.com/s/i/productlogos/drive_2020q4/v10/192px.svg) and [Amazon S3](https://commons.wikimedia.org/wiki/File:Amazon-S3-Logo.svg) logos are 56 px PNGs rendered from the original vectors.
