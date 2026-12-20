# Sharing Files with Links

Share links are BoxBox's self-hosted file sharing: send a link to a file or folder on your own server or NAS, and the recipient opens it in a browser with no account. Each link can expire, be revoked, and control what the recipient can do.

For a step-by-step example, see [Share a NAS folder with an expiring link](share-nas-folder.md).

## Creating a Share

From the web UI, right-click a file or folder and choose **Share file…** or **Share folder…**:

- **Files:** choose an optional expiry, then click **Create link** and **Copy link**. File links always use view and download permissions (there is no **Access** selector).
- **Folders:** choose an **Access** level and optional expiry, then click **Create link** and **Copy link**.

The link works until it expires or you revoke it.

You can also create shares through the [Share Links API](api-shares.md).

## Access Levels

BoxBox offers these access levels:

- **View only**: The recipient sees the file or folder and can download it. They cannot upload, delete, or edit anything.
- **Upload only**: The recipient can browse, preview, and download existing files and add new files. They cannot replace or delete files. Use an empty folder when collecting uploads you want to keep separate from existing files.
- **Upload + delete**: The recipient can upload new files and delete or replace existing ones. This is not quite full access, since they still cannot create folders or edit files directly.
- **Full access**: The recipient can do everything: view, download, upload, delete, create folders, and edit files in the browser.

File links always use view and download permissions. You can share a folder with any access level.

## Expiry

When you create a share, you can set how long it stays valid. The share dialog offers 1 hour, 1 day, 7 days, 30 days, or Never. The [Share Links API](api-shares.md) accepts any duration up to 100 years in `expiresInSeconds`. Links without an expiry work until you revoke them. An expired link stops working immediately. The share list shows when each link expires.

Expired links are removed from the share list automatically, though the file or folder stays on your server unless you used the delete-on-expiry option (see below).

## Revoking a Share

Revoke a link with **Revoke link** in the item's share dialog or under **Settings → Shared links**, which lists your active links (expired and revoked links are excluded). You can also revoke through the API. Revoked links stop working immediately. Revoking never deletes the shared file, even if the link was set to delete on expiry.

## Delete on Expiry

When you share a file (not a folder), you can check "Delete file when link expires." BoxBox removes the file when the link expires. This option needs an expiry time and a writable mount.

The server checks expired links every minute and when it starts. It deletes the file only if:

- The path still exists and the size and modification time match. On Unix, BoxBox also checks the device and inode to detect a replacement that preserves both values.
- The mount still exists and is writable. If the mount is missing or read-only during cleanup, the file stays and BoxBox clears the deletion request.
- No other link reaches the file. That includes another link to the same file, a folder link that contains it, links through another mount name for the same folder, and links through a hard link or bind mount on Unix. A file kept for this reason stays, even after the other link ends.

The job checks links without blocking other share requests. If links change while it checks, or it cannot read the store or the mount table, it touches no file and tries again later. Files are kept on any error.

Revoking a link never deletes its file.

## Share Pages

The person you share with visits a public URL that looks like `/s/7nArUufciyjMLLFstZGU_zIerVgTpr2Qr2eL1lUTJFY`. They see your wallpaper on the share page. File shares show a preview and download button. Folder shares show the contents, and they can browse, preview, download files, or download the whole folder as a ZIP, depending on the access you gave them.

If the link allows uploading, they also see an upload button. Upload progress appears on the page. With full access they can create folders and edit text files in the browser too.

## Permission Notes

Share links work from any IP. BoxBox rate-limits public share endpoints per client IP to prevent abuse. The recipient does not need a BoxBox account.

Shares created with [NAS mode](nas.md) do not support delete-on-expiry, since the server cannot delete a file as the link's creator after acting as the user who owns the file.
