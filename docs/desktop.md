# Desktop app

BoxBox is a native file manager for Windows and Linux with the BoxBox look. It manages the files on your computer directly and browses paired BoxBox servers. It needs no Docker, browser engine or local server.

It replaced the Electrobun desktop app shipped in v0.3.2. Settings from that app are not carried over.

## Windows

BoxBox runs on Windows 11 x64 with a Direct3D 11-capable graphics driver. Download `boxbox-desktop-v<version>-windows-amd64.zip` and `SHA256SUMS` from [GitHub Releases](https://github.com/jR4dh3y/BoxBox/releases/) or [Downloads](https://boxbox.radhey.dev/download/). To check the archive, compare its SHA-256 from `Get-FileHash` with the matching line in `SHA256SUMS`. Extract the archive and launch `boxbox.exe`. To update, extract the new ZIP and replace the previous app.

To install with Scoop, add the BoxBox bucket once and install the app.

```powershell
scoop bucket add boxbox https://github.com/jR4dh3y/BoxBox
scoop install boxbox/boxbox
```

The sidebar lists Windows drives and known folders, including Recent. Use Ctrl+L for drive-letter paths, UNC paths or SMB URLs such as `smb://server/share`. BoxBox uses the Windows credential prompt when a share requires it. Right-click a removable or mapped drive to eject or disconnect it.

Open With uses the Windows app chooser. Copy, cut, paste and file dragging work with Explorer. The grid uses Windows thumbnail handlers, renders the first page of PDFs, and falls back to an audio waveform if Media Foundation can decode the file. Video thumbnails depend on the installed Windows codecs. Windows Properties opens the native sheet for attributes and security permissions. Windows Trash uses the Recycle Bin, and Mail Recipient opens a draft in a configured Simple MAPI client.

To add **Open in BoxBox** to Explorer's folder menu, run `windows-explorer.ps1` from the extracted folder. Run it again with `-Uninstall` to remove the entry. A second launch opens the folder in a tab. Settings live under `%APPDATA%\BoxBox\Config`, state and cache under `%LOCALAPPDATA%\BoxBox`, and paired server credentials in Windows Credential Manager.

Windows applications keep using their own Open and Save dialogs. Windows Explorer handles portable devices such as MTP phones. SFTP and FTP mounts use the Linux GVfs integration.

## Linux

Desktop builds target **Linux with glibc 2.39 or newer** (Ubuntu 24.04, Debian 13, Fedora 40 and later), built on Ubuntu 24.04. The archive and the AUR package are x86_64; the .deb, .rpm and AppImage are x86_64 and ARM64. It runs as a native Wayland client (tested on Niri, Hyprland and sway) or on X11. The server remains available for Linux amd64 and arm64.

It draws with Vulkan. On Ubuntu 24.04 install:

```bash
sudo apt install libvulkan1 mesa-vulkan-drivers libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libfontconfig1 libfreetype6 libglib2.0-bin
```

Optional, for the features that use them:

- `udisks2`: disks and removable drives in the sidebar, with mount, unlock and eject.
- `gvfs` and `gvfs-backends`: phones (MTP) and network locations (`smb://`, `sftp://`, `ftp://`).
- `ffmpeg` and `poppler-utils`: video and PDF thumbnails.
- GStreamer (`gstreamer1.0-plugins-base`, `-good`, `-libav`) and Poppler's GLib library (`libpoppler-glib8t64`): video, audio and PDF pages in Quick Look and the Details panel.
- `libarchive13`: Extract and Extract to… in an archive's menu.
- A Secret Service keyring, such as GNOME Keyring or KeePassXC: saved server credentials.

On a laptop with two GPUs it draws on the GPU the compositor uses. Set `GPUI_DEVICE_ID` to a PCI device ID to pick one yourself.

### Download and install on Linux

If you previously set BoxBox as the default folder handler using `io.boxbox.desktop`, set it again in your desktop settings after upgrading, or run `xdg-mime default dev.radhey.BoxBox.desktop inode/directory`.

On Ubuntu 24.04+ and Debian 13+ (amd64 or arm64), add the signed BoxBox APT repository once. Future releases arrive through normal APT upgrades.

```bash
curl -fsSL https://jr4dh3y.github.io/boxbox-apt/boxbox-archive-keyring.gpg \
  | sudo tee /usr/share/keyrings/boxbox-archive-keyring.gpg >/dev/null
echo "deb [signed-by=/usr/share/keyrings/boxbox-archive-keyring.gpg] https://jr4dh3y.github.io/boxbox-apt stable main" \
  | sudo tee /etc/apt/sources.list.d/boxbox.list
sudo apt update && sudo apt install boxbox
```

On Fedora 44 and 45 (x86_64 or ARM64), enable the [BoxBox COPR repository](https://copr.fedorainfracloud.org/coprs/jr4dh3y/boxbox/) once, then install BoxBox.

```bash
sudo dnf copr enable jr4dh3y/boxbox
sudo dnf install boxbox
```

Arch Linux users can install from the AUR:

```bash
paru -S boxbox-bin
```

For a manual install on Ubuntu, Debian or Fedora, download the package for your system from the [GitHub release](https://github.com/jR4dh3y/BoxBox/releases) with its `.sha256` file and install it. The package manager pulls in the libraries above:

```bash
sha256sum --check boxbox-desktop-v<version>-amd64.deb.sha256
sudo apt install ./boxbox-desktop-v<version>-amd64.deb        # Ubuntu, Debian
sudo dnf install ./boxbox-desktop-v<version>-x86_64.rpm       # Fedora
```

ARM64 machines take `boxbox-desktop-v<version>-arm64.deb` or `boxbox-desktop-v<version>-aarch64.rpm`. To update, install the newer package the same way. If you enabled the file picker override, run `boxbox --disable-picker` before removing the package. Then run `sudo apt remove boxbox` or `sudo dnf remove boxbox`.

Otherwise, open [Downloads](https://boxbox.radhey.dev/download/) or the [GitHub release](https://github.com/jR4dh3y/BoxBox/releases) and download `boxbox-desktop-v<version>-linux-amd64.tar.gz` with `SHA256SUMS`. Verify, extract and install:

```bash
sha256sum --check --ignore-missing SHA256SUMS
tar -xzf boxbox-desktop-v<version>-linux-amd64.tar.gz
cd boxbox-desktop-v<version>-linux-amd64
./install.sh
```

Run the installer **without sudo**. It puts `boxbox` in `~/.local/bin` and adds a desktop entry and icon under `~/.local/share`. It leaves your default file manager unchanged. To make BoxBox the default folder handler:

```bash
./install.sh --set-default
```

Pass `--set-picker` to use BoxBox for other apps' Open and Save dialogs through the xdg-desktop-portal FileChooser. `boxbox --disable-picker`, or **Settings → General**, undoes it.

To update, install a newer archive the same way. To remove it, run `./install.sh --uninstall`. Settings in `~/.config/boxbox-gpui` and saved state in `~/.local/state/boxbox-gpui` are kept; delete them yourself to start fresh.

### AppImage

Each release also has `boxbox-desktop-v<version>-x86_64.AppImage` and `boxbox-desktop-v<version>-aarch64.AppImage`, each with a `.sha256` file:

```sh
sha256sum --check boxbox-desktop-v<version>-x86_64.AppImage.sha256
chmod +x boxbox-desktop-v<version>-x86_64.AppImage
./boxbox-desktop-v<version>-x86_64.AppImage
```

If FUSE is unavailable, add `--appimage-extract-and-run`. AppImages do not install a desktop entry or change the default file manager. The host still needs the Vulkan and windowing libraries above.

## Local files and connected servers

- On Linux, browse drives, home folders, disks, phones and network shares. Type `smb://server/share`, `sftp://user@host/path` or `ftp://host` in the location bar (Ctrl+L) to mount and open one.
- Use tabs, split panes, list and grid views, search, favorites and Trash. On Linux, bookmarks and Trash use shared desktop formats.
- Press `Ctrl+K` for the command palette. Use `Tab` to switch between All, Files, Places and Actions. Press `Enter` to open a result, `Alt+Enter` to show it in its folder or `Esc` to cancel.
- Files open in their default app. Use **Open with** to choose another app.
- Sort from a column header in List or **Sort by** in the Grid status bar.
  **Settings → General → Remember sort per folder** is enabled by default.
  Turn it off to share one sort across folders. Turning it back on restores
  saved folder sorts. Changing the sort in search affects only the results.

To connect a server:

1. Run a BoxBox server with the pairing API (v0.3.2 or newer). Reach any server beyond your own machine over HTTPS with a trusted certificate; the pairing code and credential travel with each request.
2. In the server's web UI, open **Settings → Account → Devices → Pair a desktop**, confirm your password and generate a single-use code.
3. In the desktop app, open **Settings → Connections** (Ctrl+Shift+O), enter the server's address and the code.

Finish first-run setup in the server's web UI before pairing; until then the server refuses pairing.

BoxBox stores the credential in Windows Credential Manager or the Linux Secret Service. Saved servers connect in the background at launch, and their drives join the sidebar and Overview. Removing a connection revokes it on the server and forgets it here; it does not touch files on the server.

## Build from source

On Linux, install Rust, Bun and the development packages for the libraries above (on Ubuntu: `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libx11-xcb-dev libxcb1-dev libfontconfig-dev libfreetype-dev`), then run:

```bash
bun run build:desktop
bun run install:desktop
```

On Windows, install stable Rust for `x86_64-pc-windows-msvc`, the Visual Studio C++ Build Tools, and a Windows SDK with the x64 `fxc.exe`. Set `GPUI_FXC_PATH` to that executable and package from the checkout:

```powershell
pwsh -File scripts/package-windows.ps1
```

The ZIP lands under `dist/release/`.

See the [desktop README](https://github.com/jR4dh3y/BoxBox/blob/master/desktop/README.md) for development, profiling and tests, and [the paired-client API](connect-api.md) for the authorization contract.
