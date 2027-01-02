# BoxBox UI → GPUI component map

Every Svelte file in `frontend/src` (master `d1bc979`), mapped to the native
file manager. The app looks like BoxBox but behaves like a Linux file manager:
files open in their native apps, and the web-only surfaces are dropped.

The Electrobun rows below say what a feature must do, not how to build it.
Build each one as a native file manager would: through the system's own
interfaces (UDisks2, GVfs, Wayland, freedesktop specs), not by copying the Go
server or shelling out to tools such as `gio`.

This app replaced the Electrobun desktop app; the Electrobun rows record what
it did, as the source of the requirements. An earlier GPUI line (PR #226) sent
every file operation through the Go server; this one handles local files in
Rust (`local/`).

Status: ✓ present · ◐ partial · ✗ missing · — not needed.
"Claimed" means the PR text says so and the code was not run.

## Still to do

From a line-by-line audit of the Electrobun app this replaced (Go server,
desktop host and Svelte UI at master `d1bc979`) and of Thunar (`e3b357c`).
Rows marked partial only because a detail was "not verified" are not repeated
here. Thunar rows are what a mature Linux file manager does, not commitments.

### Parity with the Electrobun app

- Tabs and status bar on shared components.
- Shared freedesktop thumbnails (`~/.cache/thumbnails`, with `fail/boxbox`
  records), and an icon when a thumbnail fails. Images decode in-process;
  videos and other types run the installed `.thumbnailer` entries
  (`local/thumbnailers.rs`, type from the shared-mime-info globs in
  `local/mime.rs`), three at a time with a 10 s limit. Not sandboxed with
  bwrap yet, as GNOME does.
- Location editor: suggestions (120 ms, folders only, hidden only when shown
  or typed `.`), Up/Down, Tab or Right to complete; `~` and `file://` input; a
  typed file path opens its folder and selects the file; click on the blank
  path bar, or F2 or Enter on it, opens the editor.
- "Show in folder" and launch arguments: select the item, accept several
  paths and `--select PATH`. (`--help`, `--version` and refusing unknown
  options are done.)
- File picker (`chooser/`), done: the xdg portal FileChooser backend with
  open, save, save-files, filters, choices, overwrite confirmation and
  opt-in routing (`--enable-picker`, `--disable-picker`, Settings → General → Interaction).
  Left: mounting unmounted drives and browsing network shares from the
  dialog, theme icons and thumbnails in its list, a New Folder button, and
  parenting the dialog to the app's window (GPUI has no xdg-foreign).
- Register as the default folder handler (`inode/directory`,
  `x-scheme-handler/file`), opt-in.
- After a cut is pasted, clear the OS clipboard if it still holds that cut.
- Clipboard on GNOME: data-control is not offered there, so copy and paste
  with other apps fail.
- Transfers: per-item progress, dismiss and clear finished jobs.
- A delayed spinner (150 ms) and a shared `Spinner`.
- Modals close the top dialog on Escape and on a backdrop click, and restore
  focus; context menus close on Escape or an outside click and stay inside
  the window.
- Refuse Trash on network filesystems.
- Wallpaper: preview before applying, SVG and AVIF, test the picker.
- Collapse the sidebar into a drawer on narrow windows.
- Later: a Servers page with per-server status, and icons.

### Native file manager (from Thunar)

Most valuable first.

- Properties: image dimensions, EXIF date and camera, MIME type,
  free space, a group picker; values selectable. (Folder size and counts, all dates, link target and the permissions grid are done.)
- Reorder tabs; restore tabs and split panes on launch.
- Details view: reorder columns by dragging headers; more columns (owner,
  permissions, MIME type, created, accessed); columns remembered per folder.
  (Resizing, sideways scrolling and showing or hiding columns are done.)
- Ask on a right-button drag: GPUI starts drags only with the left
  button and keeps its drag state private, so Alt-drag asks instead.
- Middle-ellipsis for long names in the list, keeping the extension. (The
  grid's second line already loses its middle.)
- Undo for copy, move, create and link as well as Trash and rename; Redo.
- Transfer pause and resume, current file, rate and time left.
- Folder tree in the sidebar.
- Accessibility: names and roles for screen readers.

## Shell and layout

| Svelte | Role | Native scope | PR | Local |
|---|---|---|---|---|
| `routes/+layout.svelte` | shell, theme tokens, wallpaper layers | keep | ◐ `theme.rs` | ◐ `theme.rs`, `workspace/appearance.rs` |
| `routes/+page.svelte`, `routes/browse/+page.svelte` | entry, redirect | `main.rs` | ✓ | ✓ |
| `desktop/BrowseWorkspace.svelte` | tabs, split panes | keep | ✓ `ui/tabs.rs`, `workspace.rs` | ✓ same |
| `BrowseBrowser.svelte` | one pane: toolbar, view, drops, keys | keep | ✓ `ui/browser.rs` | ✓ `ui/browser.rs` |
| `Toolbar.svelte` | back/forward, location, search, actions | keep | ✓ `ui/toolbar.rs` | ✓ `ui/toolbar.rs`; disabled buttons are translucent white, so they show on a wallpaper too |
| `EditablePathBar.svelte` | breadcrumbs ↔ text location | keep | ✓ `location.rs`, `ui/text_input.rs` | ✓ `render_path_bar` with `TextField`; a place such as Downloads starts with the folders above it (Home / Downloads / …); crumbs and their separators take drops across the bar's height, and a drag held on Back goes back |
| `PathEditor.svelte` | location suggestions | keep | ✗ | ✗ |
| `SearchBar.svelte`, `ItemsPage.svelte` | search results | keep | ✓ `search.rs` | ✓ `local/index/`, `local/search.rs`, `ui/results.rs` show system and server matches with snippets and tabs by file type |
| `GalleryView.svelte` | browse photos and videos by month | keep | — | ✓ `ui/gallery.rs`, `workspace/pages.rs` group tiles by month and filter by folder and kind |
| `LibraryView.svelte` | smart folders and collections | keep | — | ✓ `ui/library.rs`, `workspace/library.rs` and `catalog/store.rs` manage local and paired libraries |
| `BulkRenameDialog.svelte` | rename a selection | use F2 | — | ✓ `ui/bulk_rename.rs`, `rename/`, `workspace/bulk_rename.rs` and `workspace/undo.rs` handle the pattern, preview, checks and undo |
| `CommandPalette.svelte` | Ctrl+K | keep | — | ✓ `ui/command_palette.rs` and `workspace/command_palette/` cover file search, places, saved views, devices and selection actions |
| `AddMenu.svelte` | **+** menu: new file, folder, upload | keep (upload → copy in) | ◐ context menu only | ✓ `ui/toolbar.rs` on `ContextMenu`; local folders say “Copy files here…” |
| `Sidebar.svelte` | drives, places, devices, Trash, favorites | keep | ✓ `ui/sidebar.rs`, `devices.rs` | ✓ `components/sidebar.rs` (`SidebarSection`, `NavItem`), one Drives section: Overview, the system drive, then disks, phones and shares from UDisks2 and GVfs (`ui/devices.rs`), then each paired server's drives with the server's name, then Add location, the same in every tab; Home is a place; rows take drops, a server's drives too, and this computer's rows still do while the pane is on a server; folders dropped on Favorites are pinned |
| `StatusBar.svelte` | counts, selection size, view switch | keep | ✓ `ui/status_bar.rs` | ✓ `ui/status_bar.rs` |
| `ui/PaneMessage.svelte` | empty folders, searches and listing errors | keep | ◐ inline text | ✓ `components/pane_message.rs` for lists, grids, drives, Trash and the chooser. Failed browser listings offer Retry in `ui/browser.rs`. |

## Files and drives

| Svelte | Role | Native scope | PR | Local |
|---|---|---|---|---|
| `FileList.svelte` | list view | keep | ✓ `ui/file_list.rs` | ✓ `components/file_list.rs` (`FileListHeader`, `FileRow`); while hidden files are shown, a hidden item's icon and text are greyed to 60 %, as the web's `opacity-60`, and not its row, so a selection is as strong; tiles and the file chooser do the same. Hidden is a dot name, the folder's `.hidden` on Linux and on a server, or Windows' hidden or system attribute; a search result inside a hidden folder is hidden with it (`Hidden::Inside`), which Unhide leaves alone |
| `FileGrid.svelte` | grid with thumbnails | keep | ✓ `ui/file_grid.rs` | ✓ `components/file_grid.rs` (`FileTile`, `GridMetrics`); the name is always two lines tall, so sizes line up across a row (issue #186, still open on the web grid); a local folder shows up to three of its items cascaded inside its icon: a subfolder first when it has one, then files, pictures first, as Windows does; an item without a thumbnail shows its file, app or folder icon, and an empty one stays plain (`workspace/folder_peek.rs`, read on the thumbnail threads and kept by the folder's modified time; Settings → Appearance → Folders show what they hold) |
| `FileThumbnail.svelte` | unused on master | — | — | — |
| `DrivesView.svelte`, `DriveList.svelte`, `DriveRow.svelte`, `DriveCard.svelte` | Overview | keep | ✓ `ui/drives.rs` | ✓ `components/drive_card.rs` (`DriveCard`, usage bar on `ProgressBar`); list rows still in `ui/drives.rs`. Cards and rows cover the system drive and every device (`workspace/overview.rs`); an unmounted or locked one mounts or unlocks on open |
| `DriveContextMenu.svelte` | drive menu | keep | ✓ `context_menu.rs` | ✓ `workspace/drive_names.rs`, `ui/place_menu.rs`: every drive (this computer's, a disk, phone or share, a server's) has Rename and, once renamed, Reset Name, from the Overview cards and table and the sidebar. The name shows on the Overview, in the sidebar, the path bar and device notices; the drive itself is not relabelled. Kept in `drive-names.json` by filesystem UUID (the encrypted one for LUKS, so it holds locked or open), GVfs location, or provider and drive name |
| `FileContextMenu.svelte`, `ui/ContextMenu.svelte` | file and empty-space menus | keep | ✓ `context_menu.rs` | ✓ `ui/overlays.rs` on `ContextMenu`, items as in `fileContextMenu.ts`, plus Move To (`workspace/move_to.rs`): this computer's places, drives and mounted volumes and every paired server's drives, through the normal transfer; a read-only provider's items (Google Drive) get Copy To with the same places |
| `BrowseDialogs.svelte` | create, rename, delete, properties | keep | ✓ `dialogs.rs` | ✓ `ui/operations.rs` and `workspace/name_prompt.rs` share a compact prompt for New folder, New file and Rename. Use the title or Ctrl+K to switch. Delete and Properties use `Modal` and every confirmation uses `workspace/confirm.rs` |
| `ui/InlineRename.svelte` | rename in place | keep | ◐ dialog instead | ✓ `workspace/rename.rs`: the row's or tile's name becomes a field (`rename_box`); Enter or a click elsewhere renames, Escape cancels |
| `KeyboardShortcutsDialog.svelte` | F1 shortcuts | keep | ✓ claimed | ✓ `ui/shortcuts.rs`, grouped by task in one or two columns, listing the keys this app binds, including the movement keys of `workspace/keyboard.rs` |

## Previews: Quick Look; files open in their apps

The web app's preview modal is not ported. Instead, Space shows the item under
the cursor over the folder, as Finder's Quick Look and Windows' Peek do, and
Enter or the band's Open in App button hands it to its native app. The
Details panel shows the same preview of a selected file.

| Svelte | Role | Native scope | PR | Local |
|---|---|---|---|---|
| `FilePreview.svelte`, `preview/*.svelte` | in-app previews | Quick Look over the folder | ✓ claimed | ◐ `quick_look/`: Space (or the item menu's Quick Look) shows the item under the cursor over the dimmed folder, inside the window, with no title bar. It is the window's root's sibling of the workspace (`root.rs`), so its frames redraw it alone and not the cached panes. One band at the bottom, the same height for every type so nothing moves between items (`band.rs`): the name (cut, and scrolling while the pointer rests on it) and facts at the left, the controls for what is shown in the middle, Open in App and Close at the right (the buttons and seek bar are `components/glass.rs`; a narrow window shrinks the name before the controls), over a strip of every item in the folder; it fades out after 2.5 s without pointer movement or keys. GPUI has no backdrop blur, so over a picture the band draws a small blurred copy of it lined up underneath; over video, text and PDFs it is a plain shade. Space or Escape closes it, as does a click beside the file. Its arrow keys and the strip's tiles move the folder's cursor, and the preview follows. The folder's own keys wait while it is open, and a hover card under the pointer goes. Pictures (`picture.rs`: the built-in raster decoders with EXIF orientation, animated GIF, WebP and APNG, SVG through resvg; HEIF, AVIF and RAW from the system thumbnailer at 1024 px on Linux) zoom about the pointer with the wheel, `+`/`-`/`0`/`1` and a double click, up to 1600 %, move when dragged and turn with `R` (`zoom.rs`). Text and code, the first 1 MB, as a sheet of numbered lines that scrolls both ways, laid out a screen at a time, sized with Ctrl and the wheel or `+`/`-` (`text.rs`, UTF-8 and UTF-16, binary files refused). PDFs as one column of pages that scrolls, zooms with Ctrl and the wheel or the band (25–500 %), and turns a page with Page Up/Down or ‹ ›; only pages on screen are drawn, nearest the middle first, at their shown width (`pages.rs`; `pdf/`: Poppler's GLib API on Linux, `Windows.Data.Pdf` in a helper process on Windows). Video and audio with play, pause, seek, mute and a volume slider (the wheel turns it; the volume and mute carry to the next file, as in Totem and mpv); while a video or PDF loads its thumbnail stands where its first frame or page will be; frames are scaled to the room they are shown in (`player/`: GStreamer's `playbin` into an `appsink` on Linux, Media Foundation's Media Engine in frame-server mode into a WIC bitmap on Windows; a player opens paused and Quick Look starts it once its load is accepted). GStreamer and Poppler are opened at runtime, so the app starts without them and the preview names what is missing. Any other type shows the system thumbnail or the file's icon. A server's or Google Drive's file is copied to a private folder first (up to 256 MB) under its representation's name, so a Google Doc is previewed as a PDF, and removed with the preview. PDFs, video, audio and archives are read in helper processes (`helper.rs`: this program started as `--helper pdf\|media\|extract`, its replies checked as untrusted, gone with the app; on Linux the PDF and extract helpers have an address-space limit). Not yet: text search, syntax colours, archives' contents |

Thumbnails come from `desktop/thumbnail` (a workspace crate) through the shared
freedesktop cache (`~/.cache/thumbnails`, `local/thumbnails.rs`), on their own
threads (`thumbnail_queue.rs`). Installed freedesktop thumbnailers are still to add.

## Desktop integration

| Svelte | Role | Native scope | PR | Local |
|---|---|---|---|---|
| `desktop/TrashPage.svelte` | Trash, restore, delete forever | keep | ✓ `trash.rs` | ✓ `local/trash.rs`, `ui/trash.rs`, `workspace/trash_table.rs`: the folder lists' table of name, original location, deletion date and type, sortable by each; rows select as a folder's do, and Restore and Delete Permanently act on the selection from the toolbar, the row menu and the Delete key, as in Thunar |
| `desktop/TransferJobs.svelte` | transfer progress, cancel | keep | ✓ `jobs.rs`, `sse.rs` | ◐ `ui/jobs.rs`: percent of the bytes to copy, counted for server uploads and downloads too (`progress.rs`; a file staged through this computer counts once); one bar per job, not per item |
| `desktop/TransferConflictDialog.svelte` | Skip or Keep both | keep | ✓ `clipboard.rs` | ✓ `transfer.rs`, `workspace/transfers.rs`, `ui/transfer_question.rs`: a paste or drop runs on its own thread and asks as it goes, as Thunar does. A taken name: Skip, Rename (to `name (copy N)`, shown), Replace, or Merge for two folders, which asks again for names that meet inside; the dialog compares both sides' size and date. A failed item: Retry or Skip, and the rest go on. "Do this for the rest" remembers the answer for later items of the same kind. Before starting, too little free space asks to go on anyway. On FAT and exFAT drives, names lose `"*/:<>?\|`, control characters and trailing dots or spaces, inside folders too. A copy pasted into its own folder is named without asking. A move that has to copy (to another provider, or another filesystem on the same one) removes each item once it is copied and a folder only once it is empty, so a file added to the folder during the move stays, and the window says which folder it kept. The ✕ or Escape cancels the transfer. Transfers, imports and extractions are jobs that run beside each other and beside the window's one operation (navigation, rename, delete), which never ends or blocks them; their questions queue, one at a time, each answered to the job that asked |
| `desktop/OpenWithDialog.svelte`, `desktop/ApplicationIcon.svelte` | Open With, set default | keep | ✓ `desktop.rs` | ✓ `open_with.rs`, `ui/open_with.rs`; icons from the desktop's icon theme and its parents (`icon_theme.rs`, theme name from the settings portal); "Use as default" beside Open |
| `desktop/DesktopUndoShortcut.svelte` | Ctrl+Z | keep | ✓ `undo.rs` | ✗ |
| `desktop/FileChooser.svelte`, `desktop/ChooserLocations.svelte`, `routes/chooser/+page.svelte` | system file picker | keep (portal) | ✗ | ✗ |
| `Notifications.svelte`, `ui/Toast.svelte` | toasts | keep | ✓ `notifications.rs` | ✓ `workspace/notifications.rs`, `ui/notifications.rs` on `Toast` |

## Remote BoxBox servers: a later network location

| Svelte | Role | Native scope | PR | Local |
|---|---|---|---|---|
| `desktop/ServersPage.svelte`, `desktop/RemoteCatalog*.svelte`, `desktop/DeploymentIcon.svelte` | saved servers | later | ✗ | ◐ connections in settings: a server pairs once by the code from its Settings → Account (`workspace/servers.rs`), the credential lives in the keyring over the Secret Service (`secrets.rs`), a refused one asks to pair again, and removing revokes it and forgets it. Saved servers connect in the background at launch; their drives join the Overview and the sidebar (`workspace/overview.rs`) and open in the same tab, which moves to that server (`pane::Place` history keeps each step's provider). Files move both ways with Move To or a drop on a sidebar drive: a move is a copy, then the original goes, to Trash here or for good on the server after asking, and only once the server confirmed the upload's checksum or the whole download landed (`transfer.rs`). Files and folders dropped from another app upload. Run against a local server and GNOME Keyring |
| `ShareModal.svelte`, `ShareLinkList.svelte`, `settings/ShareLinksSettings.svelte` | share links (server only) | later | ✗ | ✓ `ui/settings.rs` |
| `settings/PairingCodeSettings.svelte` | pair a device | later | ✗ | ✗ |

## Google Drive: reached from this computer

| Behaviour | Local |
|---|---|
| Sign in | ✓ `google/oauth.rs`, `workspace/google_drive.rs`, `ui/google_drive.rs`: Settings → Connections → Add Google Drive → Sign in with Google (BoxBox's client, compiled in by release builds) or Use your own Google credentials (any Desktop app client ID and secret; the only way in a build without BoxBox's client). The browser shows Google's consent; a one-off `127.0.0.1` listener takes the answer, PKCE S256 and a single-use `state` tie it to the sign-in, Cancel or five minutes stop it. Refresh token and client secret in the keyring (`secrets.rs`, `windows/secrets.rs`, their own namespace), the access token in memory (`google/session.rs`: one session per account that every tab and history place shares; renewed before it expires and once on a 401). A sign-in is kept, and the account saved, before Drive is asked anything. One account is one connection: a sign-in for an account whose earlier sign-in is still going into the keyring waits its turn under the same connection, so the keyring ends with the newest. Any refusal later (a listing, a lookup, the space) signs the account out, sends nothing more, and opening it offers Sign in with Google for the same connection. Disconnect Google Drive ends the session at once, so no tab, Back or Forward place, Quick Look or held `Api` reaches Google even if the revoke fails, then revokes the sign-in and forgets it. Saved in `google_drives`, apart from `connections`, which older builds read unchanged. Run against fake Google servers only; real consent is unverified |
| Browse | ✓ `api/drive.rs` (the provider, on Drive's own API or on rclone (`rclone/drive.rs`): ID paths `my-drive/<folderId>/…/<fileId>`, names cached per account for the path bar, tabs and Back menu, hostile names made safe) on `google/drive.rs` (Drive API v3 behind the `DriveEngine` interface: `files.list` by parent with every page, `files.get`, `about.get`). My Drive sits in the sidebar and on the Overview as Google Drive · Direct with the account and its quota, which Refresh asks for again; a typed path's folder names are looked up off the UI thread, and Refresh looks up the open path's folders again, so a folder renamed in Google Drive shows its new name. Search results outside My Drive open under `shared-with-me/…`, whose top lists Drive's own Shared with me (`sharedWithMe = true`); it has no sidebar entry yet. Not yet: shared drives |
| Search | ✓ Drive's own search, nothing downloaded and no catalog: `api/drive/search.rs` (the filters in plain words and the engine's typed `Query`), `google/query.rs` (the `files.list` `q`, every value a literal with `\` and `'` escaped; each word `name contains` or also `fullText contains`, a type as MIME types, `modifiedTime` bounds, `'me' in owners`, `'<id>' in parents`, always `trashed = false`), `api/drive.rs` (pages of 100 with `nextPageToken`, an empty page handed back with its token; each result placed by its `parents`, the folders on the way read again once per search, eight at a time, the first results first, and kept with that search (`search::Run`), so a search in another pane cannot disturb it; a search sends at most 300 requests on its own (`search::BUDGET`: folder lookups, shortcut targets read again and pages nobody scrolled to), and a result whose folders it stopped looking up sits under Unknown folder (`unknown-folder/…`, from the highest folder it read; Unknown folder itself does not list), never at a guessed path; so does a result below a folder Drive no longer has (deleted or unshared since the search answered, a 404 or a 403 that is not a rate limit), which the search asks for once, while the rest of the page shows; a folder moved in Drive is placed where it is now, and a result's path runs from My Drive or Shared with me and previews, opens and copies out as from its folder, shortcuts included; a shortcut result's target that BoxBox holds is read again, as a listing does, the first results first, and one past the budget is forgotten so opening asks Google; same-named results in one folder get the hint a listing gives them, and keep a listing's; This folder only inside a folder shortcut asks for its target's children; a result inside a dot-named folder hides with it, and a folder shortcut on the searched path counts as its target, as browsing opened it), `pane.rs` (`More`: pages one at a time; when the text, a filter or the folder changes, the search and its next pages stop asking Google and their answers are dropped; a spinner and "Searching Google Drive…" only after 150 ms, and still while pages of only hidden results load; a page that leaves fewer than 20 new rows, so the end of the list stays in view, has its next asked for on its own up to 3 times in a row and from the budget, then `More::Paused` says "Some results are in hidden folders. Show hidden files to see them, or load more." or "Google Drive has more results.", with Show hidden files and Load more results, in the list or beside the filters), `workspace/drive_search.rs` (first page at once on Enter or a filter change, after the 300 ms wait while typing; the next page when the list or grid draws its last 20 rows; Retry; a refused sign-in signs the account out as a listing's does, sends nothing more and offers Sign in with Google), `ui/search_filters.rs` (the chips under the toolbar: All of Google Drive or This folder only (not subfolders), Names and contents or Names only, type, modified, owner; × takes a narrowing one off). Tested against a fake Google: the `q` for each filter and the escaping, pages, folder-only scope, duplicate names opening their own item, a renewed token on 401, a stale answer dropped, a folder moved between two searches, a search stopped mid-request, two panes searching one account at once, results in hidden folders and folder shortcuts, results converted, copied out and told apart across pages, and a typed search while a paired BoxBox fake hears nothing, a deep shared-folder chain that looks up no more than the budget, a folder gone mid-search that moves only its own results, a shortcut result whose target's owner turned downloading back on previewing after the next search, and endless pages of hidden results that stop after three. Not yet: suggesting filters from a sentence |
| Nothing changed in place | ✓ `api::Capabilities` (`writable: false`): no New File or Folder, rename, hide, delete, Trash or shared links; such controls are hidden or say so. Properties shows its owner, a Google type, a shortcut's target and whether its owner turned downloads off |
| Copy in | ✓ `api::Capabilities::upload` (`Upload::{Yes, AfterConsent, No}`): Paste, Paste Into Folder, drops on Drive folders and on the account's sidebar row, and files from other apps (`operations::receive_from_this_computer`) go through `transfer.rs`. The first copy into an account BoxBox may only view asks "Allow BoxBox to add files to your Google Drive?" (`workspace/drive_uploads.rs`, `ui/google_drive.rs`): Continue in browser runs the sign-in again for the same account with `drive` added (`oauth::Consent::Write`: `login_hint`, `include_granted_scopes`), checks the granted scope (`google::Scope`) and, once Google's yes reaches the window with the question still open, stores the new sign-in in the keyring over the old one and gives it to the account's session; Cancel or a refusal copies nothing and says so, and a yes that lands after Cancel is revoked. The question waits in the window's queue beside transfer questions (`workspace/transfers.rs` `Asked`), one shown at a time, and Escape answers the one on screen. Uploads (`google/drive/upload.rs`): multipart up to 5 MiB, else a resumable session in 8 MiB chunks that asks `bytes */total` and goes on after a dropped connection or 5xx with backoff up to 32 s; a chunk Google answers without taking any of it is a failed try too, and eight in a row end the upload ("Google Drive stopped accepting this upload."); Cancel ends the session; creates carry IDs from `files.generateIds`, so a retry never makes a second item; an upload counts once Drive's size and MD5 match. Conflicts look the name up (`Api::existing`, a file meets only a file): Skip, Keep both (`transfer::KeepBoth::SameName`, same name), Replace (`api::Replace::NewVersion`, a new version by ID, files with bytes of their own only), Merge for folders. Moves remove the original only after that match. Copies within one account are refused with a line. rclone remotes stay read-only (their engine's `Offers::upload` is `No`). Run against a fake Drive only |
| Preview and open | ✓ `api::Representation` (`api/representation.rs`): what an item gives, worked out before anything is fetched: its own bytes, a conversion, or only its page in Drive, each with its type and a safe file name with the right extension (`api/drive/formats.rs`: Docs, Sheets and Slides as PDF for a preview and DOCX, XLSX, PPTX for a copy, Drawings as PNG; Forms, Sites and other Google types, files whose owner turned off downloading, and Docs Google refused to export past its 10 MB limit open only in Drive). Quick Look, the Details panel, media staging, transfers and drags to other apps start from it. Bytes come from `files.get?alt=media` or `files.export` (`google/drive.rs`), in 1 MB chunks, bounded for previews, stopped on cancel, and a partial file is removed. Thumbnails are Drive's `thumbnailLink`, fetched with the access token only from Drive's origin or Google's picture hosts. A file with no bytes shows why, and Quick Look's Open and the Details panel offer Open in Google Drive (its `webViewLink`, https only); every Drive item's menu has it. Enter opens a staged copy in its app |
| Copy out | ✓ `transfer.rs`: Copy and Paste, drops on folders and sidebar drives, the item menu's Copy To (Move To for writable providers) and Ctrl+D into a chosen folder copy to this computer or a paired server through the normal transfer; nothing is moved out of Drive. Folders are walked item by item (`Capabilities::unique_names`), so same-named files ask; a conversion's name (`Plan.docx`) shows in the job and the conflict question, which says its size is not known yet. File shortcuts copy and stage their target, fetched by ID with its resource key (the engine keeps keys by ID), under their own name with the target's extension, and a folder refresh reads held targets again; folder shortcuts ask Skip or Copy the Folder; a folder met again on the walk (`Api::folder_identity`) and a target that is gone are left out with a reason (Question::Unavailable, Skip only). Drags to other apps stage each item in its own folder through `transfer::copy_out`, which leaves shortcuts and files with no bytes out, keeps both of two names that meet, and fails on an item it cannot fetch; the window names what was left out and says why a drag failed (`drag_out::staging`). Untested: the drag itself with a Drive item (X11 and Wayland need a real session) |
| Shortcuts and duplicates | ✓ a folder shortcut lists as a folder and opens its target under its own path (`my-drive/…/<shortcutId>`), so the path bar and Back keep it; a file shortcut acts as its target; a broken one says so. Same-named items are never renamed: list rows and grid tiles show a hint (`api/drive/twins.rs`: the end of the ID when all else matches, the owner when owners differ, then modified time and size, the one that differs first); a tile cuts it to fit and keeps its start. The hover card and Details name the owner and Drive ID. A file shortcut's thumbnail is Drive's own, else its target's, looked up when no listing brought it |
| Route labels | ✓ `workspace/overview.rs`: a paired server's `fuse.rclone` drive is "〈drive〉 · Via 〈server〉" in the sidebar and on the Overview, with "Your files pass through 〈server〉. It needs to be online." as its tooltip and hover card Route; a direct account is "Google Drive · Direct" with "This computer connects to Google. Your home server can be offline." |
| rclone remotes | ✓ `rclone/` (`rcd.rs`: one `rclone rcd` on a Unix socket in a private folder (Windows: the loopback port rclone reports), with a random user and password in its environment, started once on first use and again when it died, stopped off the UI thread, ended with the app; `detect.rs`: rclone on `PATH` or Windows' install folders, Scoop's and Chocolatey's launchers followed to rclone itself, only one no other user can change (`trust.rs`: owner and access list on Windows, owner and mode on Linux, for the program and every folder above), 1.67 or later with the drive backend's `query`, `type = drive` remotes from `config/listremotes` and `config/get`, an encrypted config as Locked; `drive.rs`: the second `DriveEngine`, listing by `root_folder_id`, `copyid` into a private folder beside the copy, moved into place, `export_formats`, rclone's shortcut IDs), `workspace/rclone_drives.rs` (each location connects on its own), `workspace/waiting.rs` (the one location a click waits to open, shared with servers and Google accounts, so the last click wins), `ui/google_drive.rs`: Already connected on this computer with Use 〈remote〉 at the top of the Google Drive screen, 〈remote〉 · Direct in the sidebar and on the Overview, Remove from BoxBox ("Your existing connection and files will stay in place."). Saved as `rclone_drives` (the remote's name only). Hidden for these locations: search (rclone's `query` reads every page and ignores the remote's root), thumbnails, Open in Google Drive, Shared with me. Tested against a fake rc server, and against rclone 1.76.1 with a fake Google Drive (`scripts/rclone-lab`). Not yet: Connect directly on this computer for a paired server's `fuse.rclone` drive, which the server API cannot tell apart as Google Drive |
| Provider identity | ✓ `api::ProviderId` (this computer, a server by URL, a Google connection by id) replaces "no server URL means local" in transfers, favorites, folder views, folder looks, drive names, thumbnails, history and drag and drop. Drive folders cannot be favorites yet |

## First run and Add location

| Behaviour | Local |
|---|---|
| First launch | ✓ Opens the configured start location directly. |
| Add location | ✓ The last row of Drives in the sidebar opens `ui/starting_point.rs` on demand. Pair a server, connect an available Google Drive or add an S3-compatible bucket. `workspace/starting_point.rs` checks for rclone and handles Tab, arrows, Enter, Space and Escape. |

## S3-compatible bucket: reached from this computer

| Behaviour | Local |
|---|---|
| Add and remove | ✓ `workspace/buckets.rs`, `ui/bucket.rs`: Settings → Connections → S3-compatible storage → Add bucket. Presets (`s3/service.rs`) fill the endpoint from what each provider asks for: Amazon S3, Backblaze B2 and Wasabi a region, Cloudflare R2 the account ID, MinIO or another its endpoint URL; then the bucket, the access key ID, the secret access key and an optional folder. Test connection, and Add bucket before it keeps anything, list one key; refusals in plain words (`s3/problem.rs`: wrong keys, no such bucket, not allowed, wrong region, unreachable endpoint, clock off by N minutes). The secret in the keyring (`secrets.rs`, `windows/secrets.rs`, its own namespace), the rest in `buckets`, which older builds skip. Each saved bucket is checked at start and on the Overview's Refresh, which keeps its one `Api`; one whose secret is gone asks for it again when opened. Editing a dialog field drops an earlier test's result. Remove from BoxBox stops that `Api` wherever it is held (clipboard, Undo, transfers), leaves its panes and history, and forgets its secret after any Save under way; the files stay |
| Browse | ✓ `api/bucket.rs`: keys as paths under `bucket/`, prefixes as folders, inside the connection's folder; "〈bucket〉 · S3" in the sidebar, the Overview and Move To, with "This computer connects to your storage provider directly." Keys with an empty, `.` or `..` step are left out; names are made safe to show; a folder hides a file of its name |
| Files | ✓ previews, opening in an app, Copy and Paste, drags out and Move To through the representation and the transfer, as a server's files. Copying or dropping in uploads with progress, Cancel and conflict questions (`s3/client.rs`: PutObject up to 8 MB, multipart above, aborted on failure or cancel). New Folder is an empty `name/` object; no write replaces a taken name or one the keys may not look at. Rename and moves or copies inside the bucket copy every key on the provider, then a move deletes each original once its copy is confirmed and not cancelled, and they say so first; a move inside or out of the bucket reads each file by its ETag (`x-amz-copy-source-if-match`, `If-Match`) and keeps an original another app changed; Delete says there is no Trash. No Hide, shared links, search or thumbnails |
| Protocol | ✓ `s3/sigv4.rs` (AWS Signature Version 4, AWS's test vectors), `s3/xml.rs` (ListObjectsV2 with a delimiter, continuation tokens and URL-encoded keys; multipart and error answers), virtual-hosted and path-style addresses. Run against a fake S3 server that checks every signature (`s3/fake.rs`); real providers are unverified |

## Settings

| Svelte | Role | Native scope | PR | Local |
|---|---|---|---|---|
| `settings/SettingsModal.svelte`, `settings/SettingsRow.svelte` | settings frame | keep | ✓ `settings.rs` | ✓ `ui/settings.rs` uses `Modal`, `SettingsTab` and `SettingsRow` with a fixed sidebar and independently scrolling sections |
| `settings/GeneralSettings.svelte` | browse preferences | keep | ✓ `settings.rs`, `preferences.rs` | ✓ `ui/settings/preferences.rs` and `ui/settings/preview.rs` show List and Grid previews, start location, Display, Folders and Interaction. Files open in their own apps. |
| `settings/AppearanceSettings.svelte` | accent, wallpaper, fit, frost, tint | keep | ✗ | ✓ `ui/settings/preferences.rs`, `workspace/appearance.rs` and `workspace/palette.rs` support a live preview, wallpaper colors, swatches, hex input, file icons, transparency, wallpaper fit, tint and frost. GPUI uses the GPU and Ctrl+minus reduces row height. |
| `settings/wallpaper/WallpaperPickerModal.svelte` | wallpaper picker | keep (native chooser) | ✗ | ◐ chooser untested |
| `settings/AccountSettings.svelte` | sign out | — web only | — | — |

## Primitives

| Svelte | Native scope | PR | Local |
|---|---|---|---|
| `ui/Input.svelte` | real text input with selection, IME and clipboard | ✓ `ui/text_input.rs` | ✓ `components/input.rs` frame + `components/text_field.rs` (from PR #226, scrolls to the caret, masks tokens), used by every field |
| `ui/Modal.svelte`, `ui/Button.svelte` | keep | ✓ `ui/modal.rs` | ◐ `components/modal.rs`, `components/button.rs`; dialogs not moved yet |
| `ui/Select.svelte`, `ui/Toggle.svelte` | keep | ✓ `segmented`, `toggle` | ✓ `components/select.rs` with an option menu (`ui/select_menu.rs`), `components/toggle.rs` |
| `ui/ProgressBar.svelte`, `ui/Spinner.svelte` | keep | ◐ in `jobs.rs` | ◐ `components/progress_bar.rs`, with the sweep for an unknown amount; no spinner |
| `ui/ContextMenu.svelte`, `ui/Toast.svelte` | keep | ✓ | ✓ `components/context_menu.rs`, `components/toast.rs` |

## Shared components

`src/components/` holds one Rust component per Svelte component, with the same
names, props and states. Views call them and do not style controls
themselves. Colours come from `frontend/src/routes/layout.css` (`build.rs`
generates `theme::*`), and icons from the Lucide set `scripts/extract-icons.ts`
copies, so a token or icon change on the web side reaches the native app on
the next build.

`cargo run -- --gallery` renders `frontend/src/routes/dev/gallery/gallery.json`;
the web app renders the same manifest at `/dev/gallery` (dev server only).
`scripts/compare-gallery.py` diffs the two cell by cell.

| Component | Svelte | Gallery | Used by views |
|---|---|---|---|
| `Button` | `ui/Button.svelte` | ✓ 8 variants and sizes | ✓ name dialog |
| `Input`, `TextField` | `ui/Input.svelte` | ✓ | ✓ name dialog |
| `Toggle` | `ui/Toggle.svelte` | ✓ (disabled knob is an exception: GPUI has no group opacity) | ✓ settings |
| `Select` | `ui/Select.svelte` | ✓ | ✓ settings |
| `ProgressBar` | `ui/ProgressBar.svelte` | ✓ | not yet |
| `ContextMenu`, `MenuItem` | `ui/ContextMenu.svelte` | ✓ | ✓ file menu, **+** menu; 24 px rows with 12 px labels on Linux, inset rows with 13 px labels on Windows; a row shows a glyph or a picture (an app's icon); long labels end in an ellipsis; a menu taller than the window keeps 8 px from its edges and scrolls, and its submenus are drawn outside the scroll |
| `Modal` | `ui/Modal.svelte` | ✓ | ✓ dialogs, properties |
| `Toast` | `ui/Toast.svelte` | ✓ | ✓ notices |
| `FileListHeader`, `FileRow` | `FileList.svelte` | full-window shot | ✓ `ui/file_list.rs` |
| `SidebarSection`, `NavItem` | `Sidebar.svelte` | full-window shot | ✓ `ui/sidebar.rs` |
| `FileTile`, `GridMetrics` | `FileGrid.svelte` | full-window shot | ✓ `ui/file_grid.rs` |
| `DriveCard` | `DriveCard.svelte` | full-window shot (0.1% differs: label and live sizes) | ✓ `ui/drives.rs` |
| `SettingsRow`, `SettingsTab` | `settings/SettingsRow.svelte`, `SettingsModal.svelte` | full-window shot (0.6% of the modal differs) | ✓ `ui/settings.rs` |

Next: tabs, toolbar, status bar and drive cards, then move
dialogs, menus, settings and notices onto the primitives above.

Known differences from the web app, kept on purpose: the home folder is
labelled "Home" as in other Linux file managers, and list rows show icons,
not thumbnails (thumbnails belong in the grid), and grid tiles show video and PDF
thumbnails as well as images, and files and folders use the desktop icon theme instead of Lucide glyphs.

## Web only: not part of the native app

`routes/login/+page.svelte`, `routes/s/[token]/+page.svelte` (public share
page), `UploadPanel.svelte` and `UploadProgress.svelte` (browser uploads;
copying in uses transfers), `AnimatedLogo.svelte`, `PicoLogo.svelte`.

## Native work with no Svelte counterpart

| Behaviour | PR | Local |
|---|---|---|
| "Show in folder" from other apps (`org.freedesktop.FileManager1`) | ✗ | ✓ `filemanager1.rs`, only when no other file manager owns the name; opens the folder, does not select the item yet |
| Single instance, launch opens a tab | ✓ `instance.rs` | ✓ `instance.rs` (from PR #226); real paths and `file://` URIs open their folder |
| Live folder refresh | ✓ `watch.rs` (server stream) | ✓ `workspace/watching.rs` (inotify) |
| Drag out | ◐ X11 only | ✓ `drag_out/`: XDND on X11; on Wayland `drag_out/wayland.rs` starts a `wl_data_device` drag on GPUI's own connection once the pointer leaves the window (run on sway only; no drag icon outside the window); it takes a new pointer when the seat regains one |
| Drag inside the window | ✓ `dnd.rs` | ✓ `workspace/drag_drop.rs`: onto a folder row or tile, a pane or a sidebar entry; moves on one filesystem and copies to another, Ctrl copies, Shift moves, Ctrl+Shift links (by full path, under the item's name or a free one; local only) and Alt asks with a Move Here, Copy Here, Link Here, Cancel menu at the drop; resting 0.7 s on a folder row, tile, crumb or sidebar place opens it and the drag goes on; within 40 px of a list's or grid's top or bottom it scrolls, faster nearer the edge; an item refuses itself, its own inside and the folder it is in; the target under the pointer is highlighted |
| Drop in from other apps | ✓ `dnd.rs` | ✓ the same targets and highlight as a drag inside the window; files are copied, since GPUI does not report the action the other app offered |
| OS file clipboard (GNOME copied-files, uri-list) | ✓ claimed, through the server | ✓ `os_clipboard.rs`: owns the Wayland clipboard via data-control (not GNOME); `xclip` on X11 |
| Devices: mount, unlock, eject | ✓ `devices.rs` (server) | ✓ `devices/udisks.rs`: UDisks2 over D-Bus (`zbus`), live, with LUKS unlock and lock. `devices/gvfs.rs`: GVfs mounts and volume monitors over D-Bus; `smb://`, `sftp://`, `ftp://` and `mtp://` typed in the location bar mount and open, and a backend's password or host-key question opens a dialog. Rows show a usage bar, a read-only mark and a dimmed unmounted state. Run against a Samba share, an SSH login and a LUKS loop image; a phone mounted by location is merged with its MTP volume (one row, the volume's name) |
| Wayland rendering | ◐ untested | ✓ native on Niri, Hyprland and sway; `render_gpu.rs` draws on the compositor's GPU (`linux-dmabuf` main device) instead of the first Vulkan device. Run on a live Hyprland session and in nested niri; a Niri session on real hardware was not run. GPUI 0.2.2 panicked if a new keyboard sent modifiers before its keymap, and dropped the first key of a newly added keyboard, both seen only with `wtype` virtual keyboards; not checked again on GPUI 0.3 |
| Keyboard focus movement, type-ahead | ✗ | ✓ `workspace/keyboard.rs`: arrows (by row in the grid), Home, End, Page Up/Down; Shift extends, Ctrl moves the cursor alone, Ctrl+Space toggles; Menu and Shift+F10; type-ahead with a 1 s pause; the cursor scrolls into view |
| Read-only folders | — | ✓ checked with `access(2)` on load; New, Rename, Cut, Paste and Delete say "This location is read-only or unavailable" |
| History | — | ✓ `workspace/history.rs`: right-click Back or Forward for the places; places that no longer exist are skipped and dropped; the mouse's side buttons go back and forward in the pane under the pointer; Back and Forward return to the folder's selection, cursor and scroll position (`pane::ViewMemo`), and a newly opened folder starts at its top |
| Tabs from a folder | — | ✓ a middle-click on a folder row, tile or crumb opens it in a new tab; with Ctrl, behind the current one |
| Start location | — | ✓ Settings → General: the Overview, the home folder or the last location (kept in `$XDG_STATE_HOME/boxbox-gpui/last-location`); a remembered folder that is gone starts on the Overview |
| Per-folder view and sort | — | ✓ `workspace/folder_views.rs`: List or Grid picked in the status bar and the sort picked from a column header or the Grid's Sort by menu stick to that folder (by server and path, in `$XDG_STATE_HOME/boxbox-gpui/folder-views.json`). Each General settings toggle controls whether that choice is remembered per folder or shared across folders. Turning it back on restores saved folder choices. Search has a temporary sort and the Overview keeps its own view. |
| Theme icons | — | ✓ `file_icons.rs`, `workspace/file_icons.rs`, `icon_theme.rs`: rows and tiles draw the desktop icon theme's icons, as Thunar does: `folder`, the home and XDG user folders' own (`user-home`, `folder-download`, …, by every virtual path that reaches them), and for files the MIME type from the name (shared-mime-info `icons` and `generic-icons`, then `text-x-generic`). Each theme folder is listed once into a name index; SVGs are drawn with resvg at device pixels in size buckets (16–256), PNGs only scaled down, all off the UI thread and kept per type and size. Grid icons stand without a frame (thumbnails keep theirs) and folder names keep the text colour; the Lucide glyph stays as the fallback when the theme has none; the slot stays empty while a theme icon is made, so the glyph never flashes first. Settings → Appearance → File icons picks System theme, BoxBox tinted or BoxBox grey. BoxBox's set (`format::Kind`) has a Lucide glyph per kind (script, config, package, disc image, font, key, database, diff, slides and the rest) and marks special folders with an emblem, at the bottom left in a gap of the outline from 40 px up and inside the folder below that; a folder's menu → Customize Folder… picks its colour, an emblem from every Lucide icon (`emblems.rs`, built from `assets/emblems.tsv`) with search, and the emblem's own colour or the folder's, kept by its real path (`workspace/folder_looks.rs`); with the System theme style these and folder previews are not shown; tinted colours each group (code blue, images teal, video purple, audio orange, PDFs red, sheets green, slides rose, archives amber), folders take the accent (also one taken from the wallpaper) and every other kind keeps its own colour. Local AppImages, debs and rpms show their own application icon in every icon style, as Explorer does for an `.exe` (`package_icons/`): an AppImage's `.DirIcon` (or its root desktop entry's icon) read from its squashfs image, a deb's or rpm's desktop entry `Icon=` found in the hicolor theme or pixmaps it ships, preferring an SVG, else the PNG nearest above 256 px; packages are streamed and never run, each file version is read once, and the type icon shows until it is ready. Not yet: following a theme change while running, `.desktop` files' own icons, a link emblem, drive icons from UDisks2 |
| App icons | — | ✓ `file_icons.rs` `render_app`, `open_with.rs` `default_app_icon`: as Windows and File Pilot draw files, a file takes the icon of the app that opens its type (the default from `mimeapps.list`, else the first recommended, as GIO launches), in every icon style; a thumbnail stays and shows that icon as a badge at its bottom left. Launchers, programs, shell scripts and packages keep their own icons, and a type no app opens keeps the style's icon. Settings → Appearance → Files show their app's icon |
| Zoom | — | ✓ `workspace/zoom.rs`: Ctrl+plus, Ctrl+minus, Ctrl+wheel (capture phase, so the list does not scroll), Ctrl+0 resets; the list (4 steps) and the grid (5) keep their own step in the preferences, and replace the old Compact rows setting; large grid steps ask for 256 px thumbnails. Ctrl+wheel tested only with a simulated event |
| Details table | — | ✓ `components/columns.rs`, `components/file_list.rs`: the folder lists, Trash and the file chooser share one table, Name, Size, Type, Modified in that order; Name fills the room the others leave, so the last column ends at the right edge, as in Nautilus; the others have a width in pixels, dragging a border sizes the column to its right while Name gives or takes the difference, and the table scrolls sideways when wider than the pane (Shift+wheel or a sideways swipe). A double click on a border puts the column it sizes back; a right click on the header shows or hides columns and resets them. Kept per table in the settings. Shared and Expiry (`share_status.rs`, `workspace/share_status.rs`) are off by default: on a server pane they show an item's link count and its last link's end, read with each folder load and after a link is made or revoked; this computer's panes leave them empty |
| Details panel | — | ✓ `ui/details.rs`: Electrobun's `FileDetailsPanel` as Dolphin's Information panel: F11 or the toolbar's info button shows it, 260 px wide until its left edge is dragged (200–640 px, at most half the window, kept), under the toolbar of the rightmost pane, whose grid narrows to fit, and the choice is kept. From the top: one file shows itself (`quick_look/panel.rs`: Quick Look's loaders at the panel's width once the selection rests 80 ms; the preview takes the file's final size at once, with its thumbnail, or a pulsing box of its kind's shape, standing in, so nothing grows when it loads; pictures, the first PDF page and the first 40 lines of text open Quick Look when clicked; a video keeps its thumbnail as its poster until Play or a seek while its player opens, and Play pressed meanwhile plays once it is ready; play, seek, mute and a volume slider, which the wheel also turns), a folder its thumbnail or icon, then its name, then Type, Size, Location and Modified under "Details" as label and value columns; several show their counts, the files' size and their names; none shows the folder and its item count. No Share or Properties buttons (the item menu has them) |
| Hover card | — | ✓ `ui/hover_card.rs`: resting on a row or tile (GPUI's tooltip, then 0.25 s more: 0.75 s) shows a card with the thumbnail or icon, name and type, then Size, Contains (a folder's files and folders and their total, counted off the UI thread and stopped when the card closes; a server's folder counts its own listing), Dimensions for an image, Opens with (the default app), Modified, and Location in search results. A thumbnail carries a small badge of the app that opens it. Sidebar drives (this computer's, disks and phones, servers' drives) show their own card instead of a text tooltip: kind, a usage bar with free, total and used, location or server, device, filesystem and read-only. Places and Favorites show theirs (`PlaceHover`): the name and this computer or the server, then Location (`~/…` on this computer, the path on a server), Contains and Size as a row's card counts them, and no date, as a folder's own says little about what it holds; Recent says how many files it lists; Network has none, as counting its servers would browse the network; a favorite on a server that is not connected shows its location only. It gives way to menus, dialogs and drags; Settings → General → Interaction → Show details on hover turns it off |
| Motion | — | ✓ `components/motion.rs`: transitions are long enough to be seen moving (180–300 ms) and eased so they do not jump at the start. A folder's contents and the Overview's drives are not animated: they are there as soon as they are listed. Menus drop 6 px in 180 ms, hover cards settle in 220 ms, dialogs rise 12 px and notices 16 px in 260 ms. The Details panel opens and closes by its width over 300 ms, so the contents beside it make room as it comes; a dismissed notice slides off to the right as the stack closes over it, and a closed tab folds away where it stood. A tab opened after launch slides out of the + button. Selections wash in (150 ms) and fade out (260 ms) in rows and tiles; hover fills ease in (180 ms) and out (280 ms) as a 12% white wash; buttons brighten while pressed. Sidebar sections fold through a clip as their chevron turns, the sort arrow turns over when the order flips, and usage bars grow to their value. Settings → Appearance → Animations, and the desktop's own `enable-animations` (settings portal) or Windows' animation effects, turn it all off |
| About | — | ✓ `workspace/about.rs`, `ui/about.rs`: Settings → About shows the default web cover and the BoxBox logo (the web app's `logo-boxbox-3d.svg`, drawn with resvg, as GPUI's loader refuses it) and BoxBox, the version from `git describe` at build time (`0.3.2 (dev, 094620b)` between releases), when the binary was installed and the system's os-release name, read off the UI thread when About opens; the banner pinned to the foot of the page has Star on GitHub, Sponsor (GitHub Sponsors, from `FUNDING.yml`) and Report an issue, which open through the desktop's OpenURI portal |
| Rubber-band selection | — | ✓ `workspace/band.rs`, `ui/pointer.rs`: a drag from empty space selects every row or tile it touches (hit-tested by arithmetic on the uniform layout), Ctrl or Shift adds, past the edge it scrolls; a click on empty space clears the selection. Toasts and transfers occlude, so clicks on them stay theirs |
| Select by pattern | — | ✓ Ctrl+S: `*` and `?` match the whole name, plain text anywhere, case ignored (`search::matches_pattern`); Ctrl+I inverts the selection |
| Delete permanently | — | ✓ Shift+Delete, always after asking; on the Trash page Delete and Shift+Delete both delete the selection for good, after asking |
| Server drives at launch | — | ✓ each server's drives as last seen (`$XDG_CACHE_HOME/boxbox-gpui/server-drives.json`) stand in place with a pulsing usage placeholder (`components/skeleton.rs`) until the server answers; one opened meanwhile opens when it does, unless the pane went elsewhere or another location was chosen in it since (`workspace/pending_open.rs`: one pending open per pane, for a server's drive or a Google account) |
| Breadcrumbs | — | ✓ `ui/toolbar.rs` `render_crumbs`: menu (Open in New Tab, Paste Into Folder, Properties), middle-click, drops, open after 0.7 s of dragging, "…" for crumbs that do not fit, full path on hover |
| Places | — | ✓ Recent (`recently-used.xbel`), Templates, Network (Avahi over D-Bus; untested here, as Avahi is disabled on this machine), Desktop; every sidebar entry has a menu (`ui/place_menu.rs`) |
| Favorites | — | ✓ local favorites are the GTK bookmarks file, shared with other file managers and watched; server favorites stay in BoxBox's file; drag to reorder |
| Trash | — | ✓ `workspace/trash.rs`: Empty Trash, a full or empty icon kept current by watching Trash, drops onto Trash, Restore offers Show and recreates folders deleted since; folders list first, then the most recently deleted; the page keeps the toolbar (Back works, the rest greyed out, Empty Trash at its end); `.trashinfo` written 0644 by other apps lists, a broken entry or a mount the user cannot read is skipped, as Nautilus does |
| Templates | — | ✓ `workspace/templates.rs`: "New from Template" in the folder and + menus; the copy opens for renaming |
| Item menu | — | ✓ `workspace/item_actions.rs`, `workspace/menu_extras.rs`: opening rows first, as in Thunar and Nautilus: Open (a folder), "Open With <default app>" with the app's icon and an Open With submenu of the other recommended apps, with Other Application… for the dialog (`open_with.rs`; the app list is read again only when an applications folder changes, and is warmed a second after launch); Open in New Tab, Open in Terminal (also in the folder's own menu, in the user's terminal: `xdg-terminal-exec`, `$TERMINAL`, then a common one); custom actions (`custom_actions.rs`) from KDE service menus (`kio/servicemenus`, and KF5's `kservices5/ServiceMenus`; type, count and protocol rules, `X-KDE-Submenu`, top-level ones inline and the rest under Actions as Dolphin does; menus needing a running app or a D-Bus call are left out, and the user's own must be executable as KDE requires) and Thunar's `uca.xml` (patterns, file classes, range, submenu), each with its icon, also on the folder's own menu; an action that only opens a terminal gives way to Open in Terminal. The menu waits up to 150 ms for apps and actions so it opens complete (warm: under 10 ms). Compress (ZIP); Hide while any selected item is shown, else Unhide (`HiddenChange`, greyed out for dot names and Windows system files, which only a rename or the system shows again): on Linux it edits the folder's `.hidden` (`local/hidden_list.rs`: one name per line as GLib and KIO read it, other lines kept, replaced whole, removed once empty, a link at that name refused), on Windows it sets or clears the hidden attribute, and on a server it sends `PATCH {hidden}`; Extract and Extract to… on one archive (`workspace/extract.rs`, `local/extract.rs`: libarchive opened at runtime, as gnome-autoar does for Nautilus, so ZIP, 7z, RAR, tar and its compressions, ISO; a lone `.gz` and the like is decompressed; a lone item keeps its name and several go into a folder named after the archive, numbered when taken, through a private folder beside it; an entry that climbs out with `..` stops it and leaves nothing; Extract to… asks the folder chooser portal; on Windows through `archiveint.dll`, the libarchive Explorer extracts with; it stops before the drive would have under 1 GB or a twentieth free, or past a million entries; untested: Extract to…'s chooser); no "Create Link" beside the item (links are made where they are dropped), and Open With, Open in Terminal and Properties each have their own icon; Send To (Desktop, removable drives, mail through the Email portal; mail untested, as it opens the mail app) |
| Running files | — | ✓ `launch.rs`, `workspace/run.rs`: executable scripts and programs ask first; launchers run when trusted (executable or installed) and ask otherwise; a `Terminal=true` launcher runs in the default terminal (`xdg-terminal-exec`, then `$TERMINAL`, then a common one) |
| Properties | — | ✓ `workspace/properties.rs`, `ui/properties.rs`: the name and icon in the title; rows with the label left and the value right, grouped: type, size, contents, location (its end kept when long), link target; modified, accessed, created; then owner, group and others each with a Read · Write · Run control (Open for folders) whose parts toggle one bit each; Run shows only for things that can run (already executable, a program, script, AppImage or launcher type, or a file starting with `#!` or ELF), so a video has none; "Apply to contents" for folders (files lose execute unless they were programs), and the mode as `ls` and octal show it. Changes chmod at once; for anyone but the owner the controls are dimmed and inert. For several items, counts and total size, read off the UI thread |

## Search

`search.rs` owns the rules and `local/search.rs` the walk. The field waits
300 ms after the last key and needs two characters; Escape clears it, in the
field or in the list. Every word of the query must be in the name, and a word
with `*` or `?` is a pattern for the whole name. Results come best first: an
exact name, then a name that starts with the text, then a word that does,
then any other place; nearer folders break ties. They keep that order until a
column header is clicked. Each result shows the folder it is in.

The local walk is breadth-first, shows its matches while it runs, stops when
the text changes, skips hidden folders unless hidden files are shown, does not
enter linked folders, and keeps the best 1000. A server is asked for the
longest word and its answer is matched and ranked the same way.

Google Drive is searched by Drive itself, a page at a time, with its own
filters; see Google Drive: reached from this computer above.

## Joining the two lines

The Local line's Rust provider is the base. The PR line's UI modules sit on
the server API, so each needs rewiring onto the Rust provider: `dialogs.rs`,
`context_menu.rs`, `clipboard.rs` (conflicts), `jobs.rs` (progress becomes
in-process), `undo.rs`, `desktop.rs` (Open With), `devices.rs`,
`notifications.rs`, `instance.rs` and `ui/text_input.rs`.
