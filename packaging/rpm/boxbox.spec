# BoxBox desktop app, built offline from source and vendored crates.
# packaging/rpm/make-srpm.sh makes both source tarballs and sets Version from
# the VERSION file; COPR runs it through .copr/Makefile. See README.md here.

# The release profile already strips symbols, so there is nothing for debuginfo.
%global debug_package %{nil}

Name:           boxbox
Version:        0.4.1
Release:        1%{?dist}
Summary:        Native file manager for local files and self-hosted servers

# BoxBox is MIT. The vendored Rust crates in Source1 keep their own licenses
# (mostly MIT or Apache-2.0); each crate's license file ships in that tarball.
License:        MIT
URL:            https://github.com/jR4dh3y/BoxBox
Source0:        boxbox-%{version}.tar.gz
Source1:        boxbox-%{version}-vendor.tar.xz

ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc
BuildRequires:  pkgconfig
BuildRequires:  pkgconfig(xcb)
BuildRequires:  pkgconfig(xkbcommon)
BuildRequires:  pkgconfig(xkbcommon-x11)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(fontconfig)
BuildRequires:  pkgconfig(freetype2)
BuildRequires:  desktop-file-utils
BuildRequires:  appstream

# Opened at runtime, so the automatic library dependencies miss them.
Requires:       vulkan-loader
Requires:       libwayland-client
Requires:       fontconfig
Requires:       hicolor-icon-theme
# Open With runs gio and falls back to xdg-open.
Requires:       glib2
Requires:       xdg-utils
Recommends:     mesa-vulkan-drivers
# Quick Look opens these at runtime for video, audio and PDF pages, and
# Extract opens libarchive.
Recommends:     gstreamer1-plugins-base
Recommends:     gstreamer1-plugins-good
Recommends:     poppler-glib
Recommends:     libarchive
Suggests:       udisks2
Suggests:       gvfs
Suggests:       gvfs-smb
Suggests:       gvfs-mtp
Suggests:       xclip
Suggests:       ffmpeg-free
Suggests:       poppler-utils
Suggests:       gstreamer1-plugin-libav

%description
BoxBox is a native file manager. Browse folders in list or grid view, open
several locations in tabs or split panes, and search folders by file name.
Connect to a self-hosted BoxBox server to browse its files from the same
window. Local file management works without a server.

%prep
%autosetup -n boxbox-%{version} -a 1

%build
cd desktop
# Fedora's RUSTFLAGS add full debuginfo, which with the release profile's fat
# LTO needs more memory than many builders have; use the profile as it is.
unset RUSTFLAGS
# desktop/.cargo/config.toml (from Source1) points crates.io and git sources at
# desktop/cargo-vendor; the patched crates in desktop/vendor stay path patches.
cargo build --release --locked --offline

%install
install -Dm644 desktop/vendor/fontdb/LICENSE %{buildroot}%{_licensedir}/%{name}/fontdb-LICENSE
install -Dm644 desktop/vendor/taffy/LICENSE.md %{buildroot}%{_licensedir}/%{name}/taffy-LICENSE.md
install -Dm755 desktop/target/release/boxbox-gpui %{buildroot}%{_bindir}/boxbox
install -dm755 %{buildroot}%{_datadir}/applications
sed 's|^Exec=@EXEC@|Exec=%{_bindir}/boxbox|' desktop/packaging/dev.radhey.BoxBox.desktop \
  > %{buildroot}%{_datadir}/applications/dev.radhey.BoxBox.desktop
install -Dm644 desktop/packaging/dev.radhey.BoxBox.metainfo.xml \
  %{buildroot}%{_metainfodir}/dev.radhey.BoxBox.metainfo.xml
for size in 16 24 32 48 64 128 256 512; do
  install -Dm644 desktop/packaging/icons/$size.png \
    %{buildroot}%{_datadir}/icons/hicolor/${size}x$size/apps/dev.radhey.BoxBox.png
done

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/dev.radhey.BoxBox.desktop
appstreamcli validate --no-net %{buildroot}%{_metainfodir}/dev.radhey.BoxBox.metainfo.xml

%files
%license LICENSE
%license %{_licensedir}/%{name}/fontdb-LICENSE %{_licensedir}/%{name}/taffy-LICENSE.md
%doc README.md
%{_bindir}/boxbox
%{_datadir}/applications/dev.radhey.BoxBox.desktop
%{_metainfodir}/dev.radhey.BoxBox.metainfo.xml
%{_datadir}/icons/hicolor/*/apps/dev.radhey.BoxBox.png

%changelog
* Tue Dec 08 2026 Radhey Kalra <radheykalra901@gmail.com> - 0.4.1-1
- First RPM package; release notes: https://github.com/jR4dh3y/BoxBox/releases
