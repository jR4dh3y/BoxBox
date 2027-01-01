# People and server setup

Give a person access to a folder without exposing its siblings. Keep everyday tasks in the file manager. Only owners see server configuration.

## Account and profiles

Keep Settings → Account and the current pairing and sign-out controls. The profile shortcut opens this same panel. Use SettingsRow, existing small buttons, theme tokens, secondary text and familiar file icons. Show one compact detail pane at a time. On phones drill into full-width pages with a Back action. Restore focus and scroll on return. Escape goes back, with a discard prompt for unsaved grants. Give icon buttons accessible names and visible keyboard focus.

~~~text
Account
  Mira Chen                         Switch account
  Home server · Owner
  My access                                      ›
  Sessions and paired devices                    ›
  Pair a device                                  ›

  People                             + Add person
  Sam Patel                     2 folders        ›
  Jo Li                         Invite pending   ›
  Server storage                                 ›
                                          Sign out
~~~

Switch account lists remembered identities by server and username with the current one checked, plus Sign in to another account and Forget. Reauthenticate as needed. Keep this separate from creating a user. Warn about active transfers before leaving. Tear down old requests and subscriptions, clear previews, history, shelf, selection, caches and private navigation before rendering another identity. Ignore late responses. On failure show sign-in without any previous files.

My access lists effective folder rights and their source. Sessions shows this device, last activity and Revoke per other session or paired device. Handle revoked clients immediately. Keep local desktop Connections intact. Scope remote identities to each server.

## Add person

Replace the panel contents in place. Keep Back and one primary action anchored below the list.

~~~text
‹ People                 Add person · 1 of 2
  Name                   Sam Patel
  Find a folder…
  ⌄ Media
    ☑ Photos                         View only ▾
    ☐ Movies
  › Projects
  Archive                            Unavailable
  1 folder selected                    Review →
~~~

Start with nothing selected. Expanding a row never grants access. Selection covers descendants, so show inherited access and explain how to choose narrower folders. Show the full path for duplicate names. Offer View only and Can edit with explicit capabilities, capped by server and filesystem rights. Disable impossible choices and explain why. Review lists exact paths, rights and account name. Recheck on submit. If access changed, highlight the affected rows and keep the rest.

Offer Create account with credentials or Create invitation with visible expiry. Display the single-use link once with Copy link and Revoke. Pending invites can be replaced, invalidating the old one. Recipients see server, grants and Finish profile before choosing credentials. Expired, revoked or used links offer a new invitation through the owner. Editing a person reuses the picker with Save changes and a summary of lost rights. Protect the last owner. Migrate the verified legacy owner explicitly, requiring operator selection if ambiguous.

## Storage

Server storage shows authorized roots and lazy subfolders with Available, Read only, Permission denied or Unavailable in text. Show whose access is being checked. Rescan refreshes only authorized roots and updates browse, search, jobs and sharing together. Preserve selection and announce changes.

Always show Missing a drive? even for an empty list. Ask the owner where they expect the folder. Explain separately how to check permissions, a missing container bind and a nested mount added after start. When uncertain say so. Show escaped, matching Compose and BoxBox configuration previews with Copy and Recheck. Never apply host changes or request privileged credentials or a Docker socket.

Label locked rows Managed by YAML or Managed by environment and explain where to edit them. Identify conflicting records without exposing secrets. Persist GUI records across restarts. Keep NAS identity mapping under operator control.

## Files and recovery

- Place Shared with me near Favorites. Show sender and rights. Open with normal file actions. In Share, offer People and Link separately. Pick a person, choose rights and confirm. Show current recipients with Change access and Remove access. Revocation removes stale entries and explains lost access on open files.
- Add to shelf from selection toolbar, context menu and touch overflow. Show Shelf (3) only when occupied. Open a compact tray with source folders, Remove, Clear, Copy to, Move to and Share. Deduplicate by identity and source. Recheck each item at execution, retain failures for retry and explain unsupported combinations.
- Show Trash per server with original location, deletion date and expiry. Restore to the original path with conflict choices, never silently overwrite. Confirm Delete permanently with count and reason when recovery is unavailable. Server storage → mount → Trash sets byte limit and retention with a preview of affected items. Keep retained content outside ordinary listings, search, indexing and links.

## Release coverage

| Surface | Required evidence |
| --- | --- |
| Web, narrow touch layouts and keyboard | Create, invite, edit, switch, revoke, sign out and return. Check empty, loading, offline, denied and retry states in both themes. |
| API, persistence and config | Restart with a limited user. Test migration, concurrent invite redemption, configuration conflicts, inherited grants and NAS denial. |
| Browse, search, links, jobs and paired clients | Test overlapping parent mounts, revocation during queued work, rescan and stale caches. Distinguish missing binds from denied paths. |
| Remote GPUI on Windows and Linux | Exercise paired account isolation, direct and relay access, transfer, shelf and restore. Local OS and independent cloud credentials remain outside server grants. |
| Recovery and sharing | Verify expiry, budget, collision, partial failures and inaccessible retained files through every read path. |
| Operator and user docs | Document configuration, migration, diagnostics, API contracts and recovery limits. |
