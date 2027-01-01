# Release Workflow

Use this workflow to keep stable releases and nightly builds in separate GHCR packages while still getting automatic nightly and branch images for testing.

What changed in each version, and how to upgrade, is in [Release notes](release-notes.md).

## Desktop and server packages

Each release ships the desktop app for Linux x86_64 and Windows x64 alongside the Linux amd64/arm64 server packages. v0.3.2 shipped the Electrobun app; later releases ship the native GPUI app from `desktop/`. See [Desktop app](desktop.md) for dependencies and pairing.

`VERSION` is the release source of truth; the desktop app's About page reads it when the checkout has no tags. The server's About version comes from `scripts/server-version.sh` (`git describe --tags --dirty`, else `v` plus `VERSION`); a tagged release stamps the server with that tag, and the nightly and branch images fetch full history so the version names the commit. Build the full distribution locally with:

```bash
bun scripts/package-release.ts
```

This builds the desktop binary and its installer archive, both standalone server targets, `SHA256SUMS` and `release-manifest.json` under `dist/release/`. Every packaging run builds the desktop from the current checkout so its manifest cannot describe a stale bundle. A local working-tree build is marked dirty in its manifest; official tag builds require clean source.

On Windows x64, <code>pwsh -File scripts/package-windows.ps1</code> builds the portable ZIP under <code>dist/release/</code>. CI expands that ZIP and launches its executable on a temporary folder. The tag workflow adds the Windows ZIP to the release manifest and <code>SHA256SUMS</code> before publishing, with a version-free copy, <code>boxbox-desktop-windows-amd64.zip</code>.

For a public stable release, merge both the desktop PR and its website/release follow-up into master first. Set `VERSION` to the intended version, keep `docs/releases/v0.4.2.md` current, and tag the tested master commit with `v0.4.2`. The release workflow verifies that the tag matches VERSION and belongs to master. It validates the server, website, Docker build, desktop tests and artifacts before publishing. Then it publishes in this order, so a server on the new version can link its own desktop downloads from its first start:

1. The Linux and Windows desktop packages, both AppImages and the server image build at the same time. The image is pushed to GHCR by digest, without a tag. The AppImages and Linux packages are attached to a draft GitHub release.
2. When all of them have succeeded, the other files are attached and the release becomes public.
3. The image then gets its version tags and, for a stable release, `latest`. Scoop, WinGet, the AUR and apt start once the release is public.

A failed desktop build or image build keeps the release a draft and the image untagged. Fix the cause and rerun the failed jobs; the draft's files are replaced. If only tagging the image fails, rerun that job. Published releases are not overwritten.

Manual workflow dispatch prepares CI artifacts without creating a public release or moving Docker `latest`. Only a version tag publishes. Publishing an unmerged desktop branch as stable is rejected.

## Test Branch Model

- Do normal development on a branch, not on `master`.
- Use `test/*` when you want GitHub to build a clearly unstable test image for that branch.
- The nightly workflow checks `master` once per day and publishes only when it changed since the last successful nightly.
- Public releases come from `v*` tags. Stable tags such as `v0.2.0` update `latest`; optional prerelease tags such as `v0.2.0-rc.1` do not.
- Keep `master` protected in GitHub so changes land through pull requests after CI passes.

## Nightly Channel

At 02:00 Asia/Kolkata each day, the nightly workflow checks the newest commit on `master`. If that commit has not already had a successful nightly run, it publishes these multi-platform images:

```text
ghcr.io/jr4dh3y/boxbox-nightly:latest
ghcr.io/jr4dh3y/boxbox-nightly:<full-commit-sha>
```

Nightly is a dedicated GHCR package, not a tag in the stable `ghcr.io/jr4dh3y/boxbox` package. Use `boxbox-nightly:latest` to follow the newest development build. Use the commit-specific tag when you need a reproducible deployment or want to roll back after a later nightly breaks. The Nightly workflow does not update the stable package, and the release workflow does not update the Nightly package.

```bash
BOXBOX_IMAGE=ghcr.io/jr4dh3y/boxbox-nightly:latest docker compose pull
BOXBOX_IMAGE=ghcr.io/jr4dh3y/boxbox-nightly:latest docker compose up -d
```

The workflow can also be run manually for `master` from the GitHub Actions page. Manual runs always rebuild, even when the commit has already been published. Concurrent runs are cancelled so the rolling tag converges on a single build.

## 1. Work on a Test Branch

```bash
git switch -c test/my-change
# edit, commit, and push as usual
git push -u origin test/my-change
```

Pushing a `test/*` branch runs:

- `CI Validation`: Go tests, Svelte check/build, website build, and Docker build validation.
- `Branch Test Docker Image`: publishes GHCR tags for that branch and commit without touching `latest`.

For `test/my-change`, the branch image tag is:

```text
ghcr.io/jr4dh3y/boxbox-branch:branch-test-my-change
```

Branch images are a dedicated GHCR package, like nightly, so test builds never touch the stable `boxbox` package.

The workflow also publishes a `sha-<short-sha>` tag for immutable testing.

## 2. Test the GitHub-built Image on Your Server

On the server, point Compose at the branch image:

```bash
BOXBOX_IMAGE=ghcr.io/jr4dh3y/boxbox-branch:branch-test-my-change docker compose pull
BOXBOX_IMAGE=ghcr.io/jr4dh3y/boxbox-branch:branch-test-my-change docker compose up -d
```

Or edit `.env` and keep the tag there while testing:

```env
BOXBOX_IMAGE=ghcr.io/jr4dh3y/boxbox-branch:branch-test-my-change
```

Then run:

```bash
docker compose pull
docker compose up -d
docker compose ps
docker compose logs -f boxbox
```

Rollback is just changing `BOXBOX_IMAGE` back to `ghcr.io/jr4dh3y/boxbox:latest` or the last known-good version tag, then pulling and restarting.

## 3. Merge Through a Pull Request

Open a pull request into `master`. The PR template asks for the release-safety checks that matter for a self-hosted app: upgrade impact, rollback, storage, permissions, Docker image behavior, docs, and verification.

Recommended GitHub branch protection for `master` after these workflows are on the default branch:

- Require a pull request before merging.
- Require the `CI Validation` checks to pass.
- Require branches to be up to date before merging.
- Block force pushes and branch deletion.
- Include administrators if you want the same rules for maintainers.

## 4. Ship a Stable Release

When the tested change is merged into `master`, tag the release:

```bash
git switch master
git pull --ff-only
git tag v0.4.2
git push origin v0.4.2
```

The release workflow runs the preflight again, publishes the version tags, and updates:

```text
ghcr.io/jr4dh3y/boxbox:latest
```

Use a new patch tag if you need a hotfix. Do not retag an already-published version.

## Optional: Versioned Prerelease

You do not need prerelease tags for normal testing because `test/*` branch images already cover that. Use a prerelease only if you want a named image for other people to test before a stable release:

```bash
git tag v0.4.2-rc.1
git push origin v0.4.2-rc.1
```

Set `VERSION` to `0.4.2-rc.1` and add matching release notes before creating that tag. It publishes `ghcr.io/jr4dh3y/boxbox:v0.4.2-rc.1` but does not update `latest`.

## Google sign-in for the desktop app

Release builds compile BoxBox's own Google "Desktop app" OAuth client into the desktop app from the repository secrets `BOXBOX_GOOGLE_CLIENT_ID` and `BOXBOX_GOOGLE_CLIENT_SECRET`, which the release workflow passes to the desktop builds. Without them, a build offers Google Drive only with a person's own client. Before a release carries the client, Google must have verified it for both restricted scopes: `drive.readonly`, asked for when someone connects Google Drive, and `drive`, asked for the first time they copy files into it. Without verification for `drive`, Google shows its unverified-app warning when someone allows copying into Drive. See the [desktop README](../desktop/README.md#google-drive).

## Desktop AppImages and Linux packages

To reproduce the AppImageHub checks locally on Ubuntu 22.04, install `desktop-file-utils` and `appstream` alongside the desktop build dependencies. Run `bun run build:desktop` followed by `bash scripts/ci-appimage.sh`. This downloads and verifies the pinned packaging tools, builds the AppImage in `dist/appimages/`, then extracts it and checks the launcher, desktop entries, icons and AppStream tree without publishing anything.

Keep `BoxBox` as the first README heading and the application name. The catalog accepts the `boxbox-desktop` filename prefix. Its older validators reject Desktop Entry `Version=1.5` and the AppStream `vcs-browser` URL type.

While the GitHub release is still a draft, the release workflow calls [Publish desktop AppImages and Linux packages](../.github/workflows/appimages.yml). Native Ubuntu 24.04 runners build the x86_64 and ARM64 desktop app, then for each architecture:

- an AppImage with its AppStream metadata, launched under Xvfb with software Vulkan until it paints a folder;
- a `.deb` and an `.rpm` from the same binary (`scripts/package-linux.sh`, using nfpm), installed on clean Ubuntu 24.04 and Fedora containers to check that every library resolves and the desktop entry and metainfo validate (`scripts/check-linux-packages.sh`). The verified `.deb` files also receive GitHub Artifact Attestations so the apt publisher can verify CI provenance (repository, `appimages.yml` workflow, release tag and commit) before loading the apt signing key.

Each file gets a `.sha256` beside it. If the .deb or .rpm fails, the AppImages still publish without them. The upload adds `boxbox-desktop-x86_64.AppImage`, a version-free copy of the x86_64 AppImage with its own `.sha256`. With the Windows copy, `https://github.com/jR4dh3y/BoxBox/releases/latest/download/<name>` always gets the newest stable release; the web app's desktop download buttons use these links on development builds and the versioned files on releases. The release becomes public only after these uploads succeed. This job does not modify the GHCR images, `SHA256SUMS` or `release-manifest.json`.

Use a fresh output directory for each local build. The validation script expects exactly one Debian package and one RPM.

```bash
output=$(mktemp -d)
NFPM=/path/to/nfpm bash scripts/package-linux.sh desktop/target/release/boxbox-gpui "$output"
ENGINE=podman bash scripts/check-linux-packages.sh "$output"
```

The apt repository job and the Fedora COPR package are off until their one-time setup is done; see [packaging/apt/README.md](https://github.com/jR4dh3y/BoxBox/blob/master/packaging/apt/README.md) and [packaging/rpm/README.md](https://github.com/jR4dh3y/BoxBox/blob/master/packaging/rpm/README.md).

For an existing release that ships the GPUI app, manually run **Publish desktop AppImages and Linux packages** and provide that tag. Tags up to `v0.3.2` hold the Electrobun app and cannot be packaged by the current tools. Packaging tools come from the workflow revision; application code comes from the release tag. Uploads refuse to overwrite the files of a published release. If a run fails before uploading, fix the failure and rerun it.

If the release already has AppImages and is missing a Debian package or RPM, run the packaging workflow for the same tag after fixing package validation. Download the `appimage-*` artifacts from that run even if its release-upload job failed because the AppImages already exist. Confirm each missing package against its accompanying checksum from the same artifact, then upload only the missing package files and their missing checksum files with `gh release upload <tag> <files...>`. Leave existing AppImages and checksums in place. For an APT backfill, use packages attested from a workflow run on the release tag. See the [desktop guide](desktop.md#appimage) for runtime dependencies and launch instructions.

## AUR publishing

Stable releases also call **Publish AUR package**, which generates `boxbox-bin` metadata from the published desktop archive and its SHA-256 checksum. GitHub Actions builds the package in an Arch Linux container, runs namcap, and pushes the packaging files to `aur.archlinux.org/boxbox-bin.git`. The template lives in `packaging/aur/PKGBUILD` and installs the binary, desktop entry, hicolor icons, and AppStream metadata from the release archive. Only x86_64 is supported because the desktop archive is x86_64.

The repository secret `AUR_SSH_PRIVATE_KEY` must contain a key authorized for the AUR maintainer account. The workflow uses an SSH agent and the pinned AUR host key; it does not commit credentials. Publishing occurs only through GitHub Actions. Use the workflow's manual tag input to publish an existing stable release that ships the GPUI app. Prereleases do not update AUR. Install or update with `paru -S boxbox-bin`.

## Windows package managers

The first WinGet submission is manual. After publishing the Windows ZIP, replace the placeholder SHA-256 with the published checksum. Copy `packaging/winget/manifests/r/Radhey/BoxBox/0.4.2/` into a fork of `microsoft/winget-pkgs` and open a PR, or submit it with wingetcreate. After it is accepted, create a classic GitHub PAT with `public_repo` scope for an account with a `microsoft/winget-pkgs` fork, and save it as the repository secret `WINGET_TOKEN`. The fork must belong to the repository owner, or the action's `fork-user` input must be set to the account that owns it.

After each stable GitHub release is published, the optional WinGet job submits an update PR. It skips when the secret is absent and cannot fail the release. Review the submitted manifest, including the versioned path inside the ZIP.

The Scoop bucket manifest is `bucket/boxbox.json`. After each stable release, use a Scoop bucket updater with `checkver` and `autoupdate`, or manually update the version, URL, extract directory and SHA-256 from the release's `SHA256SUMS`. There is no updater bot configured in this repository. The manifest can also be submitted to Scoop Extras.
