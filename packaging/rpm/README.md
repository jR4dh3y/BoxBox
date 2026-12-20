# Fedora COPR package

`boxbox.spec` builds the BoxBox desktop app from source, offline, from two
tarballs that `make-srpm.sh` makes from a git checkout:

- `boxbox-<version>.tar.gz`: `git archive` of the checkout;
- `boxbox-<version>-vendor.tar.xz`: every crate from `cargo vendor`, plus the
  `desktop/.cargo/config.toml` that points cargo at them.

`make-srpm.sh` takes the version from `VERSION`, so the spec's `Version:` line
never needs a manual bump. COPR runs it through `.copr/Makefile`.

## Build it locally

In a Fedora container, from a checkout with everything committed:

```bash
sudo dnf install git cargo rpm-build
packaging/rpm/make-srpm.sh out
sudo dnf builddep out/boxbox-*.src.rpm
rpmbuild --rebuild out/boxbox-*.src.rpm
```

## Release publishing

The [BoxBox COPR project](https://copr.fedorainfracloud.org/coprs/jr4dh3y/boxbox/) builds from the Git tag when GitHub sends a tag creation event. The package-specific webhook accepts **every new tag**. Reserve tags for releases and update `VERSION` before tagging. The RPM version comes from that file. Creating a GitHub release for an existing tag does not trigger another build.

Check the [build results](https://copr.fedorainfracloud.org/coprs/jr4dh3y/boxbox/builds/) for each architecture. If a delivery fails, check the GitHub webhook delivery history before retrying.

## One-time COPR setup

1. Sign in at https://copr.fedorainfracloud.org with a Fedora account and
   create a project, for example `boxbox`. Pick the chroots to build for,
   such as `fedora-44-x86_64`, `fedora-44-aarch64`, `fedora-45-x86_64` and
   `fedora-45-aarch64`. Fedora 40 and newer have glibc 2.39; EPEL 9 and 10 are
   too old.
2. In the project, add a package: **Packages → New package → SCM**.
   - Package name: `boxbox`
   - Clone URL: `https://github.com/jR4dh3y/BoxBox.git`
   - Committish: leave empty
   - Spec file: `packaging/rpm/boxbox.spec`
   - SRPM build method: `make_srpm`
   - Tick **Auto-rebuild**.
3. Build it once by hand (**Rebuild**) and check that it succeeds.
4. Turn on rebuilds for new tags. In COPR, open **Settings → Integrations**
   and copy the GitHub webhook URL. Add `boxbox/` to its end, because the
   tags are `v0.4.2` and not `boxbox-0.4.2`:
   `https://copr.fedorainfracloud.org/webhooks/github/<ID>/<UUID>/boxbox/`
5. In GitHub, open **Settings → Webhooks → Add webhook** on jR4dh3y/BoxBox:
   - Payload URL: the URL from step 4
   - Content type: `application/json`
   - Events: **Let me select individual events**, then only **Branch or tag
     creation**, so commits to master do not trigger builds.

## Install from the BoxBox project

```bash
sudo dnf copr enable jr4dh3y/boxbox
sudo dnf install boxbox
```

The source RPM is about 100 MB, because `cargo vendor` also keeps the Windows
crates the Linux build never compiles.
