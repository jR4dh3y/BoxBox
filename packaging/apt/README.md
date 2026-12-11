# Signed apt repository

`publish.sh` adds the release's `.deb` files to an apt repository, keeps the
newest three versions per architecture, rebuilds the indexes and signs them.
`.github/workflows/apt-repo.yml` runs it after each stable release, but only
once the repository variable `APT_REPO` exists, so it is off until the setup
below is done.

## One-time setup

1. **Make the signing key** on your own machine (not in CI), without a
   passphrase so CI can use it:

   ```bash
   gpg --batch --pinentry-mode loopback --passphrase '' --quick-gen-key "BoxBox apt repository <radheykalra901@gmail.com>" ed25519 sign 5y
   gpg --armor --export-secret-keys "BoxBox apt repository" > boxbox-apt-private.asc
   ```

   Keep a backup of `boxbox-apt-private.asc` somewhere safe and offline.
2. **Make the repository that serves it**: a new public GitHub repository,
   for example `jR4dh3y/boxbox-apt`, with one commit (a README is enough).
   Under **Settings → Pages**, serve the default branch from `/ (root)`. It
   will be at `https://jr4dh3y.github.io/boxbox-apt`, or at a custom domain
   such as `apt.radhey.dev`.
3. **Make a token** that can push to it: a fine-grained personal access
   token with access to only that repository and **Contents: Read and
   write**.
4. **Add these to jR4dh3y/BoxBox** under **Settings → Secrets and variables
   → Actions**:
   - secret `APT_SIGNING_KEY`: the contents of `boxbox-apt-private.asc`
   - secret `APT_REPO_TOKEN`: the token from step 3
   - variable `APT_REPO`: `jR4dh3y/boxbox-apt`
5. **Fill it for the current release**: run **Publish apt repository** from
   the Actions tab with a stable tag whose `.deb` packages were built and
   attested by `.github/workflows/appimages.yml` on that release tag. Later
   stable releases publish on their own from the same-run build artifacts after
   verifying CI provenance before the signing key is loaded.

## What users run

```bash
curl -fsSL https://jr4dh3y.github.io/boxbox-apt/boxbox-archive-keyring.gpg \
  | sudo tee /usr/share/keyrings/boxbox-archive-keyring.gpg >/dev/null
echo "deb [signed-by=/usr/share/keyrings/boxbox-archive-keyring.gpg] https://jr4dh3y.github.io/boxbox-apt stable main" \
  | sudo tee /etc/apt/sources.list.d/boxbox.list
sudo apt update && sudo apt install boxbox
```

It works on Ubuntu 24.04 and newer and Debian 13 and newer, because the app
needs glibc 2.39.

## Another host

`publish.sh` only writes files, so any static host works. For a Cloudflare R2
bucket, replace the clone and push in the workflow with a sync of the
directory, for example `rclone sync apt-repo r2:boxbox-apt`, and keep the
current files between runs by syncing them down first.
