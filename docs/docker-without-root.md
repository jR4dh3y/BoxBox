# Running Docker Without Root

In standard mode, the BoxBox server runs as UID and GID `10001` by default.

## Default Behavior

The standard Compose service runs without privileged mode and enables `no-new-privileges`. The server needs writable storage at `/data` for application data and at `/tmp/boxbox` for uploads.

## Changing the Runtime User

In Compose, set `PUID` and `PGID` in `.env` to match the user who can access your mounted files.

```env
PUID=1000
PGID=1000
```

On both new and existing deployments, the runtime user also needs access to `/data` and `/tmp/boxbox`. For images through `v0.4.0`, use the [volume initialization command](docker.md#preferred-deployment) before starting with a custom identity. On `v0.4.1` and later (which include automatic ownership repair), set `BOXBOX_USER=0:0` in Compose so the entrypoint can prepare both volumes and then drop privileges.

For standalone `docker run` deployments through `v0.4.0`, use `--user` to select a different identity and prepare both volumes yourself. On `v0.4.1` and later (which include automatic ownership repair), see the [standalone Docker options](docker-options.md#simple-local-container).

## File Permissions on Mounted Paths

The container user needs read and write access to any mounted paths you configure. If your files are owned by `1000:1000` on the host, run the container as `1000:1000` with `PUID` and `PGID`. Otherwise the container cannot list folders or save uploads.

For read-only mounts (marked in `config.yaml`), the container user needs only read and execute permissions.

## Per-User Files

If each person on your server owns their own folders, [NAS users](nas.md) lets BoxBox act as each person instead of one shared identity. The server switches to each person's UID and GID for file operations, so created files get the right owner.

Follow the [NAS container setup](nas.md#run-the-container). The supervisor starts as root with `SETUID` and `SETGID`. The API and file workers run as unprivileged users.

## Why Non-Root Matters

Running as root inside a container gives an attacker who exploits a container vulnerability more options to escalate or break out. Running as an unprivileged user, dropping all capabilities, and disabling new privileges narrows what an attacker can do if they get in.

In standard mode, the entrypoint drops its startup capabilities before it launches the server.
