# Files and Sharing Problems

Fixes for mounts, permissions, uploads, previews, share links and live updates. For problems starting BoxBox or signing in, see [Troubleshooting](troubleshooting.md).

## Mount Point Does Not Show Up

Check that the path exists inside the container:

```bash
docker compose exec boxbox ls -la /home/user
docker compose exec boxbox ls -la /media/devmon
```

Remember that `config.yaml` paths are container paths, not host paths.

A mount without an explicit `kind` that sits inside another configured mount is listed under **Places**, not **Drives**, and does not appear on **This Server**. Auto-discovered mounts and mounts nested only under a `/` mount stay drives. Set `kind: drive` on the mount point to list it as a drive.

## Permission Denied

Check host permissions and whether the container path is mounted read-only:

```bash
ls -la /path/on/host
docker compose exec boxbox id
docker compose exec boxbox ls -la /path/in/container
```

For sensitive paths, prefer keeping the mount read-only rather than expanding container permissions.

## Upload Fails

Check:

- The destination mount is not `read_only`.
- `/tmp/boxbox` has enough space for chunks.
- Your reverse proxy request size limit allows the upload.
- `max_upload_mb` is large enough.
- The browser request includes `X-Chunk-Size` and `X-Total-Size`.

Logs:

```bash
docker compose logs -f boxbox
```

## Preview or Download Fails

Preview and download endpoints require a valid token. The web app appends a token query parameter automatically for direct media URLs.

Direct API callers can use:

```http
Authorization: Bearer <access-token>
```

Or:

```text
/api/v1/stream/preview/home/video.mp4?token=<access-token>
```

## Video Share Thumbnail Is Missing

Video share previews need Linux, FFmpeg 6 or later, and util-linux `prlimit` on the server's `PATH`. The Docker image includes both. When either tool is missing, the share uses `og-default.png`.

If the log says `FFmpeg could not load a shared library`, the server's FFmpeg build needs more virtual address space than BoxBox allows. BoxBox caps the helper at 320 MB and runs it through `prlimit`. Some distribution builds, especially ones with Vulkan or many optional codecs, cannot map all their shared libraries inside that cap and exit with `error while loading shared libraries`.

Confirm with the same limit:

```bash
prlimit --as=335544320 --cpu=3 --stack=2097152 --core=0 -- "$(command -v ffmpeg)" -version
```

If that fails, use the BoxBox Docker image or a smaller FFmpeg build. The limit is a compile-time constant, so there is no setting to raise it.

## Share Link Returns 404

Unknown, expired, and revoked links all return the same `404`. Also check that:

- The link still appears under **Settings → Shared Links** for the account that created it.
- The shared path still exists and its mount point was not renamed or removed from `config.yaml`.
- The `boxbox-data` volume was kept when the container was recreated. Links are stored in `/data/shares.json`.

## WebSocket Does Not Connect

Check:

- The URL is `/api/v1/ws`.
- A token is supplied as `?token=` or `Authorization: Bearer`.
- Your reverse proxy forwards WebSocket upgrade headers.
- `allowed_origins` includes the browser origin if you configured an allow-list.

