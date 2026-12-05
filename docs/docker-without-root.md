# Running Docker Without Root

BoxBox runs as a non-root user inside the container by default. The Dockerfile creates user and group `boxbox` with UID and GID `10001`, and the container runs as that identity.

## Default Behavior

The container drops all Linux capabilities and runs unprivileged. No `--privileged` flag is needed. The user inside the container is `10001:10001`, which has no special permissions on the host or in the container.

From `docker-compose.yml`:

```yaml
user: "${PUID:-10001}:${PGID:-10001}"
privileged: false
cap_drop:
  - ALL
security_opt:
  - no-new-privileges:true
```

The runtime directories `/data` and `/tmp/boxbox` are owned by `10001:10001` inside the container. The server writes uploads, session storage, and share metadata there.

## Changing the Runtime User

Set `PUID` and `PGID` in `.env` before first start to run as a different UID and GID. This is useful when your mounted files are owned by a specific user on the host, so the container can read and write them.

```env
PUID=1000
PGID=1000
```

BoxBox does not chown host paths or existing named volumes. Grant the runtime identity only the host permissions it needs.

## File Permissions on Mounted Paths

The container user needs read and write access to any mounted paths you configure. If your files are owned by `1000:1000` on the host, run the container as `1000:1000` with `PUID` and `PGID`. Otherwise the container cannot list folders or save uploads.

For read-only mounts (marked in `config.yaml`), the container user needs only read and execute permissions.

## Per-User Files

If each person on your server owns their own folders, [NAS users](nas.md) lets BoxBox act as each person instead of one shared identity. The server switches to each person's UID and GID for file operations, so created files get the right owner.

That feature needs `CAP_SETUID` and `CAP_SETGID`. When you enable it, remove those capabilities from `cap_drop` in `docker-compose.yml`:

```yaml
cap_drop:
  - ALL
cap_add:
  - SETUID
  - SETGID
```

Even with those capabilities, the runtime user is still `10001:10001` and the container is not privileged.

## Why Non-Root Matters

Running as root inside a container gives an attacker who exploits a container vulnerability more options to escalate or break out. Running as an unprivileged user, dropping all capabilities, and disabling new privileges narrows what an attacker can do if they get in.

BoxBox's default setup follows the principle of least privilege: it gets only the permissions it needs, and nothing more.
