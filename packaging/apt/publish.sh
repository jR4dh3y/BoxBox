#!/usr/bin/env bash
# Adds BoxBox .deb files to a signed apt repository and rebuilds its indexes.
#   packaging/apt/publish.sh <repo-dir> <file.deb>...
# Needs apt-ftparchive (apt-utils), dpkg-deb and gpg holding the signing key;
# APT_SIGNING_KEY_ID names that key. The repository looks like:
#   pool/main/b/boxbox/boxbox_<version>_<arch>.deb   the packages (newest 3 kept)
#   dists/stable/{Release,InRelease,Release.gpg}
#   dists/stable/main/binary-{amd64,arm64}/Packages(.gz)
#   boxbox-archive-keyring.gpg (.asc)        the public key users install
set -euo pipefail
[ $# -ge 2 ] || { echo "usage: $0 <repo-dir> <file.deb>..." >&2; exit 2; }
key=${APT_SIGNING_KEY_ID:?set APT_SIGNING_KEY_ID to the signing key}
repo=$(realpath -m "$1")
shift
keep=3
pool="$repo/pool/main/b/boxbox"
mkdir -p "$pool"
for deb; do
	# Debian pool names (name_version_arch.deb), which apt-ftparchive --arch matches.
	target="$pool/$(dpkg-deb -f "$deb" Package)_$(dpkg-deb -f "$deb" Version)_$(dpkg-deb -f "$deb" Architecture).deb"
	# A published file never changes; a different file under the same name is a mistake.
	if [ -e "$target" ]; then
		cmp -s "$deb" "$target" || { echo "$target already exists with other contents" >&2; exit 1; }
	else
		cp "$deb" "$target"
	fi
done
for arch in amd64 arm64; do
	mapfile -t old < <(find "$pool" -name "*_$arch.deb" -printf '%f\n' | sort -V | head -n -"$keep")
	for file in "${old[@]}"; do rm -f "$pool/$file"; done
done

cd "$repo"
dist=dists/stable
rm -rf "$dist"
for arch in amd64 arm64; do
	mkdir -p "$dist/main/binary-$arch"
	apt-ftparchive --arch "$arch" packages pool >"$dist/main/binary-$arch/Packages"
	gzip -9nkf "$dist/main/binary-$arch/Packages"
done
apt-ftparchive \
	-o APT::FTPArchive::Release::Origin=BoxBox \
	-o APT::FTPArchive::Release::Label=BoxBox \
	-o APT::FTPArchive::Release::Suite=stable \
	-o APT::FTPArchive::Release::Codename=stable \
	-o APT::FTPArchive::Release::Architectures="amd64 arm64" \
	-o APT::FTPArchive::Release::Components=main \
	-o APT::FTPArchive::Release::Description="BoxBox desktop app" \
	release "$dist" >"$dist/Release.tmp"
mv "$dist/Release.tmp" "$dist/Release"
gpg --batch --yes --local-user "$key" --clearsign --output "$dist/InRelease" "$dist/Release"
gpg --batch --yes --local-user "$key" --armor --detach-sign --output "$dist/Release.gpg" "$dist/Release"
gpg --batch --yes --export "$key" >boxbox-archive-keyring.gpg
gpg --batch --yes --armor --export "$key" >boxbox-archive-keyring.asc
touch .nojekyll
echo "apt repository updated: $repo"
