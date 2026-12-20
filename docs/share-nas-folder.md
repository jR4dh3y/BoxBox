# Share a NAS Folder with an Expiring Link

BoxBox gives you self-hosted file sharing with expiring links that need no account. Your files stay on your own NAS or server. You send a link, the recipient opens it in a browser without signing up or installing anything, and the link stops working when it expires or when you revoke it. BoxBox serves the files from where they already are, so nothing is copied to another service.

This guide shares an existing folder of vacation photos for 7 days with view-only access, then shows how to revoke the link early. For every option, see [Sharing files with links](share-links.md).

## Before You Start

- BoxBox is running. If not, follow the [quick start](quickstart.md).
- BoxBox can see the photo folder through a [mount point](mounts.md). For example, add the NAS dataset to the existing `volumes` list in your Compose file as a read-only bind mount (keep your existing entries):

  ```yaml
  services:
    boxbox:
      volumes:
        - /mnt/tank/photos:/srv/photos:ro
  ```

  Then add it to the existing `mount_points` list in `config.yaml` (keeping your existing entries) and run `docker compose up -d boxbox` to recreate the container with the new mount (`docker compose restart` does not apply new volume bindings):

  ```yaml
  mount_points:
    - name: "photos"
      path: "/srv/photos"
      read_only: true
  ```

  A read-only mount means nobody can change these files through BoxBox, including people who open a share link. The container user needs read access to the folder. See [Running Docker without root](docker-without-root.md#file-permissions-on-mounted-paths).
- The recipient can reach your BoxBox address. For people outside your home network, put BoxBox behind a [reverse proxy with HTTPS](docker-options.md#reverse-proxy-or-traefik) and set `public_url` in the [configuration](configuration.md#server-options). Open BoxBox through that public address when copying an external link—**Copy link** uses your browser's current address, even when `public_url` is set.

## Share the Folder

1. Sign in to BoxBox and open the **photos** drive.
2. Right-click the folder you want to share, such as `Vacation 2026`, and choose **Share folder…**.
3. Under **Access**, choose **View only**.
4. Under **Expires**, choose **7 days**.
5. Click **Create link**. The new link appears at the top of the dialog's list.
6. Click **Copy link** and send it by chat or email.

The dialog offers **Never**, **1 hour**, **1 day**, **7 days** and **30 days**. To pick another duration, create the link through the [Share Links API](api-shares.md) with `expiresInSeconds`.

## What the Recipient Sees

The link opens a share page in any browser. The recipient does not need a BoxBox account, a password or an app. With **View only** they can:

- Browse the folder and its subfolders.
- Preview photos and videos without downloading them.
- Download single files, or the whole folder as a ZIP.

They cannot upload, rename or delete anything. When the link expires, the page says *This share is no longer available*.

## Pick the Access

Folder links offer four access levels:

| Access | The recipient can |
| --- | --- |
| **View only** | Browse, preview and download. |
| **Upload only** | Also add new files, without replacing or deleting existing ones. |
| **Upload + delete** | Also delete or replace files. |
| **Full access** | Also create folders and edit text files in the browser. |

**View only** is the download option: it always includes downloads, and BoxBox has no separate download-only level. To collect photos from family or friends instead, share an empty folder with **Upload only**. Upload levels need a writable mount.

## Revoke the Link

To stop a link before it expires:

1. Open **Settings → Shared links** to see your active links (expired and revoked links are not shown), or right-click the folder and choose **Share folder…** to see that folder's active links.
2. Click **Revoke link** next to the link.

The link stops working right away. A revoked or expired link shows the same *This share is no longer available* page, so the recipient cannot tell which happened. Revoking never deletes the shared files, and a folder link never deletes anything when it expires.

## On a NAS with Several Users

With [NAS users](nas.md) turned on, a share link acts as the person who created it. It can never reach more than that person's NAS account can, and files uploaded through it belong to that person. If the creator loses their NAS identity, the link stops working. See [Moves, copies and share links](nas.md#moves-copies-and-share-links).

## Keep Links Safe

- The link is the only credential. Anyone who has it can open the folder until it expires or you revoke it, so prefer an expiry over **Never**.
- Each link holds a 256-bit random token, and public share pages are rate-limited per client IP.
- Chat apps that preview links can show the shared folder's name.
- Recipients see your BoxBox wallpaper on the share page.

See [Security](security.md#share-links) for the full details, and [Share link returns 404](troubleshooting-files.md#share-link-returns-404) if a link stops working early.
