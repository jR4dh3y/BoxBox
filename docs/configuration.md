# Configuration

BoxBox is configured with a YAML file plus optional environment variable overrides.

## Config File Location

The server looks for configuration in this order:

1. The `-config` flag, for example `/app/server -config /app/config.yaml`.
2. The `CONFIG_PATH` environment variable.
3. `config.yaml` in the current directory.
4. `./config/config.yaml`.
5. `/etc/boxbox/config.yaml`.
6. `/etc/filemanager/config.yaml` as a deprecated `v0.2.0` compatibility fallback.

The Docker image includes `/app/config.yaml`, and the compose file bind-mounts `./backend/config.yaml` there.

## Full Example

```yaml
port: 8080
host: "0.0.0.0"

jwt_secret: "replace-with-a-long-random-secret"

users:
  admin: "$2b$12$..."
  media: "$2b$12$..."

rate_limit_rps: 2

allowed_origins:
  - "http://localhost:8080"
  - "https://boxbox.example.com"
  - "*.internal.example.com"

trusted_proxies:
  - "172.18.0.0/16"

max_upload_mb: 10240
chunk_size_mb: 10

mount_points:
  - name: "drives"
    path: "/media/devmon"
    read_only: false
    auto_discover: true

  - name: "home"
    path: "/home/user"
    read_only: false

  - name: "downloads"
    path: "/home/user/Downloads"
    read_only: false

  - name: "backups"
    path: "/mnt/backups"
    read_only: true
```

## Server Options

| Key | Default | Description |
| --- | --- | --- |
| `port` | `8080` | HTTP port inside the container or process. |
| `host` | `0.0.0.0` | Bind address. |
| `server_name` | `"Home server"` | Human-readable server label shown in Account and single-use invitation screens (`BOXBOX_SERVER_NAME`). |
| `owners` | `[]` | Explicit list of owner usernames (`BOXBOX_OWNERS=alice,bob`). Required to resolve ambiguous multi-user legacy upgrades; declarative owners cannot be demoted from the GUI. |
| `jwt_secret` | Required | JWT signing secret of at least 32 bytes. |
| `data_dir` | `/data` | Dedicated directory for persisted settings, shares, and the active authentication-session registry. Relative paths resolve from the process working directory, not the YAML directory. Use one server process per directory. |
| `rate_limit_rps` | `2` | Auth endpoint requests per second per client IP. |
| `allowed_origins` | `[]` | WebSocket origin allow-list. Empty enforces same-origin; `*` explicitly allows all. |
| `trusted_proxies` | `[]` | Proxy IPs/CIDRs allowed to supply client-IP headers. |
| `public_url` | `""` | External origin, such as `https://files.example.com`, used for absolute URLs in share link previews. Empty derives it from each request's `Host` and `X-Forwarded-Proto`. Must have no path: BoxBox is served from the root of its origin. |
| `allow_root_mount` | `false` | Explicit override required for a mount resolving to `/`. |
| `max_upload_mb` | `10240` | Maximum upload size in MiB. |
| `chunk_size_mb` | `10` | Chunk size in MiB that the browser uses for uploads. Lower it when a reverse proxy limits request body size. |

An empty `data_dir` uses `/data`. Filesystem roots, including existing symlink aliases to a root, are rejected before persistence services initialize. Use a dedicated directory: the service restricts its permissions to `0700`, so do not point it at a shared home, application, or system directory.

On Linux, the auth service loads or creates the version 1 `auth-sessions.json` registry under `data_dir` at startup. Its JSON shape is `{"version":1,"sessions":{"<sid>":{"username":"...","refreshHash":"<sha256>","expiresAt":"<timestamp>"}}}`. It stores no raw JWTs. Startup stops if the file is corrupt, unreadable, non-regular, unsupported, or from a future version. Development mode also needs a writable `data_dir` because `--dev` does not bypass registry initialization.

If `auth-sessions.json` is missing, or contains a valid version 1 snapshot with an empty `sessions` map, the server starts with no active sessions. Previously issued access and refresh tokens fail after restart; users can sign in again. A zero-byte or malformed file is not an empty registry and causes startup to fail. The server does not check the registry file on each request. Deleting it while the server runs does not clear in-memory sessions, and a later successful auth write can persist those sessions again. Do not treat runtime file deletion as immediate session revocation.

An older valid backup can restore sessions, including their access tokens and current refresh tokens. Rotate `BOXBOX_JWT_SECRET` after restoring an older backup. `auth-revocations.json` is ignored and is not deleted; its denylist cannot be converted into active sessions. Legacy JWTs without a session ID are rejected rather than enrolled. Incompatible experimental session-store formats fail startup; the server does not migrate them or fall back to another store. If you downgrade to a validator that ignores session IDs and the registry, rotate the JWT secret because that validator may accept those tokens.

## Users

Users are configured as a map of username to bcrypt hash:

```yaml
users:
  admin: "$2b$12$..."
```

You can also set users through environment variables:

```bash
BOXBOX_USERS_admin='$2b$12$...'
BOXBOX_USERS_radhey='$2b$12$...'
```

Generate a hash with `htpasswd -bnBC 12 admin 'your-password' | cut -d: -f2`. A configured value that is not a bcrypt hash makes BoxBox fail to start. With single sign-on enabled, accounts listed in `oidc.users` count, so a server can have no password users.

If `users` is empty and there is no single-sign-on account, BoxBox starts in setup mode. The first browser visit asks for a username and password. BoxBox stores the bcrypt hash in `admin-account.json` in the data directory (mode `0600`) and signs that person in. The file is kept across restarts. Setup can be completed once. Until it is, every API route except health and the setup page is closed, including files and share links.

The setup page also asks for a setup token, so reaching the port is not enough to claim the server. BoxBox prints a new random token in the server log at each start while setup is waiting (`setup_token=...`). To choose the token yourself, set `BOXBOX_SETUP_TOKEN` to at least 16 characters, such as the output of `openssl rand -hex 16`; BoxBox then does not print it. A shorter value stops startup.

First-run setup needs `v0.4.1` or later (including `latest`). Published images through `v0.4.0` still refuse to start without a configured account.

A hash in `users` or `BOXBOX_USERS_<name>` skips setup. That list is the account list: the saved file is not merged with it. To keep the setup account and add another, put every hash in the config. A damaged `admin-account.json` stops startup instead of opening setup again. `oidc.disable_password_login` with no usable account still stops startup, because there is no password to choose. In [NAS mode](nas.md), the unprivileged API reads the saved owner after the supervisor hands off the configuration if no sign-in is configured. You can invite mapped usernames that do not have logins yet.

YAML lowercases `users:` keys, so a setup username `Admin` written as `Admin:` becomes `admin` and no longer matches the saved account. Set that name with `BOXBOX_USERS_Admin`. Names from `BOXBOX_USERS_<name>` and `oidc.users` keep their case.

## Single Sign-On (OIDC)

BoxBox can sign users in through any OpenID Connect provider: one that publishes `/.well-known/openid-configuration` and supports the authorization code flow. Nothing in BoxBox is specific to one provider. Sign-in is off until `oidc.issuer_url` is set, and password users keep working unless you turn them off.

```yaml
oidc:
  issuer_url: "https://auth.example.com"
  client_id: "boxbox"
  client_secret: "..."
  redirect_url: "https://files.example.com/api/v1/auth/oidc/callback"
  provider_name: "My SSO"
  users:
    - carol
```

Two URLs must match exactly:

- `redirect_url` is the full address browsers use to reach BoxBox, with scheme and host, followed by `/api/v1/auth/oidc/callback`. Behind a reverse proxy, use the public URL, not the container address. Register the same URL as the client's redirect URI at the provider. If they differ, the provider rejects the sign-in. BoxBox runs at the root of its origin, so prefixes such as `/boxbox/` are not supported.
- `issuer_url` must equal the `issuer` field in `<issuer_url>/.well-known/openid-configuration`, including the trailing slash or its absence. Copy it from that document.

BoxBox trusts the `username_claim` value as the user's identity. Choose a claim that users cannot change at the provider; if users can rename themselves, one could take another account's name. The claim must be present for every account. `preferred_username` is optional in OpenID Connect, so if your provider does not always send it, use `email` or another claim it always sends.

The value must exactly match a BoxBox account. Matching is case-sensitive. There are two kinds of account:

- `users` holds password accounts, each with a bcrypt hash. They can sign in with a password or through the provider.
- `oidc.users` lists names that sign in only through the provider. They have no hash.

Any other account at the provider is refused, and the server logs the name so you can add it.

Behind a reverse proxy, set [`trusted_proxies`](#server-options) to the proxy's address. Otherwise the login rate limit sees every request as coming from the proxy, and users share one limit.

| Key | Default | Description |
| --- | --- | --- |
| `oidc.issuer_url` | `""` (off) | Provider issuer. It must match the provider's `iss` exactly, including any trailing slash. |
| `oidc.client_id` | Required | OAuth client ID. |
| `oidc.client_secret` | `""` | Client secret. Leave empty for a public client; PKCE is always used. |
| `oidc.redirect_url` | Required | Full browser-visible callback URL, as above. |
| `oidc.provider_name` | `SSO` | Button label: "Sign in with <name>". |
| `oidc.username_claim` | `preferred_username` | Claim trusted as the account name. Users must not be able to change it. `email` also requires `email_verified`. BoxBox reads UserInfo when the ID token lacks the claim. |
| `oidc.scopes` | `openid, profile, email` | Requested scopes; must include `openid`. |
| `oidc.users` | `[]` | Names that sign in only through the provider, with no password hash. They cannot pair desktop clients, which asks for a password. |
| `oidc.disable_password_login` | `false` | Hides the password form and rejects password login with `403`. If the provider is down, unset it and restart to sign in with a password. |

Common providers, as a starting point; they have not each been tested with BoxBox. Check the issuer in your provider's discovery document, since it must match exactly:

| Provider | `issuer_url` | `username_claim` |
| --- | --- | --- |
| Authelia | `https://auth.example.com` | `preferred_username` |
| Authentik | `https://authentik.example.com/application/o/<app-slug>/` (trailing slash) | `preferred_username` |
| Keycloak | `https://keycloak.example.com/realms/<realm>` | `preferred_username` |
| Pocket ID | `https://id.example.com` | `preferred_username` |
| Kanidm | `https://idm.example.com/oauth2/openid/<client-id>` | `preferred_username` |
| Zitadel | `https://<instance>.zitadel.cloud` | `preferred_username` |
| Google | `https://accounts.google.com` | `email` |
| Microsoft Entra ID | `https://login.microsoftonline.com/<tenant-id>/v2.0` | `preferred_username` or `email` |
| GitLab | `https://gitlab.com` | `preferred_username` |

Only one provider can be configured. OAuth2-only logins without OpenID Connect, such as GitHub, and reverse-proxy header login (forward auth) are not supported.

A sign-in stays valid for the normal 7-day rolling refresh, even after the user is removed at the provider. Remove the name from BoxBox and restart to end it. Single sign-on settings are ignored before validation in `--dev` and desktop mode, so incomplete provider settings do not block local startup.

On a NAS where each person owns their files under their own UID, map accounts to NAS identities so BoxBox reads and writes as each person. See [NAS users](nas.md).

## Search and Processing

Owners choose the folders BoxBox indexes, and who processes data, in **Settings → Search**. These keys fix or tune that; see [Search and gallery](search-and-gallery.md) for how it works.

```yaml
catalog:
  poll_minutes: 10
processing:
  provider: ollama
  endpoint: "http://ollama:11434"
```

| Key | Default | Description |
| --- | --- | --- |
| `catalog.poll_minutes` | `10` | Minutes between checks of indexed folders on network and FUSE mounts, which the kernel cannot report changes for. Local folders follow changes at once. |
| `processing.provider` | Unset | `off`, `ollama`, `openai` (any OpenAI-compatible server) or `gemini`. Setting it fixes the processor, and Settings shows it read-only. Unset leaves the choice to Settings, where it starts as off: nothing leaves the server. |
| `processing.endpoint` | Per provider | The processor's address. Ollama defaults to `http://localhost:11434`. |
| `processing.embed_model` | Per provider | The search model: `embeddinggemma-2` on Ollama, `gemini-embedding-2` on the Gemini API. |
| `processing.read_model` | Per provider | The model that reads text in images and transcribes speech: `gemma4:e2b` on Ollama. |
| `processing.api_key` | `""` | Key for a hosted processor. BoxBox reads keys only from here or the environment, never from the browser. |
| `processing.monthly_requests` | `0` | Requests allowed per calendar month; `0` means no limit. |
| `processing.monthly_tokens` | `0` | Tokens allowed per calendar month, as the processor reports them; `0` means no limit. |

The catalog lives in `data_dir/catalog/`, and gallery thumbnails in `data_dir/thumbnails/`, up to 2 GiB.

## Environment Variables

Environment overrides use the `BOXBOX_` prefix:

| Environment variable | Config key |
| --- | --- |
| `BOXBOX_JWT_SECRET` | `jwt_secret` |
| `BOXBOX_PORT` | `port` |
| `BOXBOX_HOST` | `host` |
| `BOXBOX_RATE_LIMIT_RPS` | `rate_limit_rps` |
| `BOXBOX_MAX_UPLOAD_MB` | `max_upload_mb` |
| `BOXBOX_CHUNK_SIZE_MB` | `chunk_size_mb` |
| `BOXBOX_ALLOWED_ORIGINS` | `allowed_origins`, comma-separated |
| `BOXBOX_TRUSTED_PROXIES` | `trusted_proxies`, comma-separated CIDRs |
| `BOXBOX_PUBLIC_URL` | `public_url` |
| `BOXBOX_ALLOW_ROOT_MOUNT` | `allow_root_mount` |
| `BOXBOX_DATA_DIR` | `data_dir` |
| `BOXBOX_USERS_<username>` | `users.<username>` |
| `BOXBOX_SETUP_TOKEN` | First-run only. The token the setup page requires, at least 16 characters. Unset prints a random token in the server log. |
| `BOXBOX_OIDC_ISSUER_URL` | `oidc.issuer_url` |
| `BOXBOX_OIDC_CLIENT_ID` | `oidc.client_id` |
| `BOXBOX_OIDC_CLIENT_SECRET` | `oidc.client_secret` |
| `BOXBOX_OIDC_REDIRECT_URL` | `oidc.redirect_url` |
| `BOXBOX_OIDC_PROVIDER_NAME` | `oidc.provider_name` |
| `BOXBOX_OIDC_USERNAME_CLAIM` | `oidc.username_claim` |
| `BOXBOX_OIDC_SCOPES` | `oidc.scopes`, comma-separated |
| `BOXBOX_OIDC_USERS` | `oidc.users`, comma-separated |
| `BOXBOX_OIDC_DISABLE_PASSWORD_LOGIN` | `oidc.disable_password_login` |
| `BOXBOX_CATALOG_POLL_MINUTES` | `catalog.poll_minutes` |
| `BOXBOX_PROCESSING_PROVIDER` | `processing.provider` |
| `BOXBOX_PROCESSING_ENDPOINT` | `processing.endpoint` |
| `BOXBOX_PROCESSING_EMBED_MODEL` | `processing.embed_model` |
| `BOXBOX_PROCESSING_READ_MODEL` | `processing.read_model` |
| `BOXBOX_PROCESSING_API_KEY` | `processing.api_key` |
| `BOXBOX_PROCESSING_MONTHLY_REQUESTS` | `processing.monthly_requests` |
| `BOXBOX_PROCESSING_MONTHLY_TOKENS` | `processing.monthly_tokens` |

`CONFIG_PATH` is also supported as a convenience for selecting the YAML file path.

For `v0.2.0`, deprecated `FM_*` variables still work as aliases for older deployments. Rename them to `BOXBOX_*` before a future breaking release. If both old and new names are set, `BOXBOX_*` wins and the server logs a migration warning. See [Release notes](release-notes.md#v0-2-0-upgrade-notes) for the full upgrade notes and the check-only migration helper.

Mount points, read-only mounts and Docker path mapping are covered in [Mount points](mounts.md).

## Restart After Changes

Configuration is loaded on startup. Restart the container or process after editing YAML or environment variables.

```bash
docker compose restart boxbox
```
