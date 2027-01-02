# NAS Users

NAS mode (NAS user and group identities) shipped in [BoxBox v0.4.0](https://github.com/jR4dh3y/BoxBox/releases/tag/v0.4.0) and is included in every later release, including the [latest stable release](https://github.com/jR4dh3y/BoxBox/releases/latest). Any `ghcr.io/jr4dh3y/boxbox` image tagged `v0.4.0` or later supports it.

On a NAS, each person usually owns their own folders under their own UID. By default BoxBox reaches every file as one container user, so files you upload belong to that user, and BoxBox can only reach folders that user can reach.

NAS mode maps each BoxBox account to a NAS identity. BoxBox then does that account's file work as that identity, and the NAS decides what each person can read and write:

- Files and folders you create, upload, copy or extract belong to your UID.
- New files in a setgid folder get that folder's group, as on the NAS itself.
- Your NAS groups apply, so a shared group folder works the same in BoxBox.
- A folder your NAS account cannot open returns *Permission denied* in BoxBox.
- An account without a NAS identity cannot browse or change files.

## Configure Identities

Map each account to its numeric UID, primary GID and any supplementary groups. Use numbers because the container cannot look up your NAS's user names. On TrueNAS SCALE they are under **Credentials → Users** and **Credentials → Groups**.

```yaml
users:
  alice: "$2b$12$..."
  bob: "$2b$12$..."

nas:
  identities:
    alice: { uid: 3000, gid: 3000, groups: [3001] }
    bob:   { uid: 3001, gid: 3001, groups: [3000] }
```

Or set one environment variable per account, as `uid:gid` or `uid:gid:group,group`:

```bash
BOXBOX_NAS_IDENTITY_alice=3000:3000:3001
BOXBOX_NAS_IDENTITY_bob=3001:3001:3000
```

You can map a username before it has a login. If you use browser setup, choose a mapped username for the owner so the account can browse files. **Invite people** shows existing password and single sign-on accounts alongside unprovisioned mappings. Only a link bound to that username can claim a mapping. BoxBox reads the configured mappings and does not scan system accounts. Write single sign-on names in lowercase, because identity names are read in lowercase. BoxBox refuses UID or GID `0`, and group `0`.

Restart BoxBox after changing an identity. Jobs and uploads in progress stop, so an upload started as one identity never finishes as another.

## Run the Container

NAS mode starts as root and keeps only the two capabilities it needs to switch identities. Images with the ownership-repair entrypoint detect NAS mode from the configuration and limit the supervisor to `SETUID` and `SETGID`. The Compose service below sets the root identity explicitly.

Use `v0.4.0` or later. Images before `v0.4.0` ignore `nas` and would run the whole server as root. Check the [release notes](release-notes.md) before changing `user`.

Change the Compose service:

```yaml
services:
  boxbox:
    user: "0:0"
    cap_drop:
      - ALL
    cap_add:
      - SETUID
      - SETGID
    security_opt:
      - no-new-privileges:true
    # Shutdown can take up to 40 seconds; Docker sends SIGKILL after 10 by default.
    stop_grace_period: 45s
```

Keep the rest of the service as it is. This snippet gives the container exactly `SETUID` and `SETGID`. If you instead keep the default Compose capability list on an image with the ownership-repair entrypoint, keep `SETPCAP` so the entrypoint can drop the extra capabilities before starting the supervisor. BoxBox starts these processes:

| Process | Runs as | Does |
| --- | --- | --- |
| Supervisor | root, only `SETUID` and `SETGID` | Starts the other processes. Never touches files. |
| API | `10001:10001` with no capabilities | Serves the web app, sign-in and share links. |
| One worker per active account | That account's UID, GID and groups, with no capabilities | Opens, creates, renames and deletes that account's files. |

A worker starts the first time an account touches a file and exits after five idle minutes. Workers get no environment variables, so they never see the JWT secret or password hashes.

### File Permissions for BoxBox Itself

Only the supervisor reads `config.yaml`. It passes the loaded configuration to the API, so neither the API nor any worker opens the file. In NAS mode root has no override, so it reads files only through their normal permissions. A file owned by a host user with mode `0600` stops BoxBox from starting. Make root its owner and let nobody else read it, because it holds password hashes:

```bash
chown root:root config.yaml
chmod 0600 config.yaml
```

The API writes the configured data directory (`data_dir` or `BOXBOX_DATA_DIR`, `/data` by default) and `/tmp/boxbox`, as it does without NAS mode. The image creates both for `10001:10001`. NAS mode keeps the entrypoint as root and does not change their ownership. To run the API as another identity, set `nas.service_uid` and `nas.service_gid`, or `BOXBOX_NAS_SERVICE_UID` and `BOXBOX_NAS_SERVICE_GID`. Then give that identity those two paths and the files already in them.

### TrueNAS SCALE

Install BoxBox as a custom app with **Install via YAML**, using the full Compose service above, and use absolute dataset paths for the config file, `/data` and your shares. Keep `user: "0:0"` in the service so the NAS supervisor starts as root. The custom app form does not keep the capability settings.

### Check the Deployment

The container health check only shows that the API answers. To check NAS mode, sign in as a mapped account and upload a file. On the host, confirm with `ls -ln` that it has that account's UID. Then open a folder that account should not reach, and confirm BoxBox says *Permission denied*.

## Shared Folders

To let a household write to one folder, give it a shared group and the setgid bit, and add each person to the group. Check the folder's ACL with `getfacl` first. On a dataset with POSIX ACLs, `chmod` changes the ACL mask and can narrow existing grants. Datasets that use the TrueNAS SMB or Apps presets use NFSv4 ACLs; set those in the TrueNAS ACL editor instead.

```bash
chgrp family /mnt/tank/shared
chmod 2770 /mnt/tank/shared
```

Files created in it get the `family` group.

> **New files are not group-writable yet.** BoxBox creates files as `0644` and folders as `0755`. Other members of the group can read and download each other's files and open each other's folders, but cannot change a file in place or add files to a folder someone else created. This lasts until a follow-up lets BoxBox create group-writable files (`0664` and `0775`).

Because members can write to the shared folder itself, they can still delete or rename a file in it, or replace it with a new one. BoxBox's editor saves that way.

Meanwhile, the owner of an item can make it group-writable in Properties: turn on Write for Group, and for a folder choose Apply to contents. Only the owner can change permissions, and BoxBox keeps the setgid bit. On a dataset with POSIX ACLs this is a `chmod` too, so it also changes the ACL mask.

## Moves, Copies and Share Links

- **Copy:** you own the copy.
- **Move within one dataset:** a rename, so the file keeps its owner.
- **Move between datasets:** a copy followed by a delete, so you own the result. If removing the source fails after the copy finished, the job says the destination is complete.
- **Share links:** a visitor acts as the person who created the link. Uploads through the link belong to the creator, and the link can never reach more than the creator can. If the creator loses their NAS identity, the link stops working.

## Indexed Folders

BoxBox reads an [indexed folder](search-and-gallery.md) as the owner who added it, through that owner's worker, so the catalog holds only what that account can open. The worker also adds the folder's inotify watches, so the kernel checks the owner's rights for them; the API keeps receiving changes after the worker exits.

A person searching or browsing the gallery sees an item only after their own worker opens it. A member whose UID cannot read a file does not see it, its words or its thumbnail, even though the owner's account indexed it. The gallery's month counts and smart folder counts are the exception: they follow BoxBox grants and can count files a member's UID cannot read.

## Trust Model

The supervisor picks every UID from its own copy of the configuration. The API only names the account. This prevents bugs from mixing up identities, such as one person's upload finishing as another.

It does not protect against a compromised API. An attacker who controls the API process can ask for any mapped account's worker. Treat the API as you would without NAS mode, and map only the accounts that need file access.

## Limitations

- NAS mode needs Linux. It cannot be combined with `--dev` or `--desktop`.
- Drive usage on This Server is read as the API's identity. If `10001` cannot reach a mount's root, its usage is missing.
- `auto_discover` lists drives as the API's identity, once at startup.
- Share links cannot delete their file on expiry. Creating one with `deleteOnExpiry` returns `400`, and no expired link deletes a file, because the cleanup cannot act as the link's creator.
- New files are `0644` and folders `0755`, so a shared group can read but not modify them. See [Shared Folders](#shared-folders).
- Tested on Linux with plain POSIX permissions and a setgid shared folder, not yet on TrueNAS or with NFSv4 ACLs. The kernel enforces ACLs for workers too, but that is untested.

## Troubleshooting

| Message | Cause |
| --- | --- |
| `NAS mode must start as root` | The container runs as a non-root user. Remove the `user:` override, or set `user: "0:0"`. |
| `Start API process; NAS mode needs the SETUID and SETGID capabilities` | Usually `cap_add` is missing `SETUID` or `SETGID`. The error that follows in the log says which. If Docker remaps user namespaces (`userns-remap`), an ID outside the container's mapping also fails here, and mapped IDs appear as different IDs on the host. |
| `Failed to load configuration` with *permission denied* | Root cannot read `config.yaml`, usually because a host user owns it. See [File Permissions for BoxBox Itself](#file-permissions-for-boxbox-itself). |
| *This account has no NAS identity* | Add the account under `nas.identities`. |
| *File access is temporarily unavailable* | The account's worker could not start. The server log names the reason. |
