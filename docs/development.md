# Development

This guide covers the local BoxBox development workflow.

## Prerequisites

- Go 1.27+
- Bun 1.1+
- Node.js 22+ for Svelte tooling compatibility
- Rust (stable) for the native desktop app in `desktop/`
- Optional: `air` for Go backend hot reload (`bun run dev` and `bun run dev:backend` build and run the backend directly when `air` is not installed):

```bash
go install github.com/air-verse/air@latest
```

Make sure `$GOPATH/bin` is on your `PATH` if you install `air`.

## Repository Layout

```text
backend/      Go API server and embedded static host
frontend/     SvelteKit app compiled to static files
desktop/      Native Windows and Linux file manager (Rust, GPUI)
website/      Astro marketing site
docs/         Markdown project documentation
scripts/      Local development helpers
Dockerfile    Single-container production build
```

## Install Dependencies

Each JavaScript package has its own `bun.lock`:

```bash
bun install --cwd frontend
bun install --cwd website
cd backend && go mod download
```

Rust dependencies are tracked in `desktop/Cargo.lock` and downloaded automatically by Cargo on the first build.

## Run the Product App

From the repository root:

```bash
bun run dev
```

This starts:

- SvelteKit frontend through Vite, which proxies `/api` and `/health` to the backend (default `http://127.0.0.1:8080`, override with `BOXBOX_BACKEND_URL` or `BOXBOX_PORT`).
- Go backend in `--dev` mode using `backend/config.dev.yaml` (via `air` if installed, or built and run directly otherwise). No manual edits to `backend/config.yaml` are needed.

`backend/config.dev.yaml` binds to `127.0.0.1`, disables authentication, stores local state under `/tmp/boxbox-dev`, and mounts `backend/` (the folder the server runs in) as `workspace` and `/tmp` as `tmp`.

Run `bun run local:test` (or `bun run dev:test`) to start the web app and backend with password authentication enabled and a temporary config mounting the filesystem root read-only, the repository read-write, and your configured home folders and drives. Sign in with the values you set in `BOXBOX_LOCAL_USER` and `BOXBOX_LOCAL_PASSWORD` (each defaults to `admin` for loopback testing).

### Test first-run setup

Run `bun run dev:test --setup` from the root. Open the printed frontend URL and use the `setup_token` from the server log. This starts Vite with hot reload and an authenticated Go server on loopback. The first account you create is the owner.

Each run uses temporary account data and a temporary home with Documents and Photos folders. The runner ignores existing server credentials, mounts and `BOXBOX_LOCAL_DATA_DIR` in this mode. Stopping the runner removes the test data. Restart it to repeat setup in the same browser.

## Run Pieces Separately

Backend (uses `air` when installed, otherwise builds and runs the server with `--dev -config config.dev.yaml`):

```bash
bun run dev:backend
```

Frontend (proxies `/api` and `/health` to `BOXBOX_BACKEND_URL`, defaulting to `http://127.0.0.1:8080`):

```bash
bun run dev:frontend
```

Native desktop app (from the repository root; install the [source-build prerequisites](desktop.md#build-from-source) first):

```bash
bun run dev:desktop
bun run check:desktop
bun run test:desktop
```

Marketing website:

```bash
bun run --cwd website dev
```

## Build

Frontend app:

```bash
bun run --cwd frontend build
```

Self-contained executable with the embedded frontend:

```bash
bun run build:single
./dist/boxbox -config backend/config.yaml
```

The build command uses Bun to generate the static frontend and Go to produce the
only runtime artifact. Bun is not required on the machine that runs the binary.
It stamps the version Settings → About shows from `scripts/server-version.sh`
(`git describe --tags --dirty`, or `v` plus `VERSION` without tags); set
`BOXBOX_VERSION` to override it. A plain `go build` or `bun run dev` reports `dev`.

For local testing without login credentials:

```bash
./dist/boxbox --dev -config backend/config.dev.yaml
```

Development mode disables HTTP and WebSocket authentication and always binds to
`127.0.0.1`, even if the configuration specifies another host. Never use it for
a shared or production deployment.

Production container:

```bash
docker build --build-arg BOXBOX_VERSION="$(sh scripts/server-version.sh)" -t boxbox:local .
```

The Dockerfile builds the frontend first, copies `frontend/build` into `backend/internal/static/dist`, and compiles the Go server with embedded assets. The image cannot see `.git`, so the `BOXBOX_VERSION` build argument carries the version About shows; without it the server reports `dev`.

## Backend Patterns

Use the existing Handler -> Service -> Model/Filesystem shape:

- Handlers parse requests and write responses.
- Services own business logic and filesystem work.
- Models define request, response, and domain types.
- Shared constants belong in `backend/internal/config/constants.go`.
- File operations should go through `internal/pkg/filesystem` and existing validators.

## Frontend Patterns

- Use Svelte 5 patterns already present in the repo.
- API calls belong in `frontend/src/lib/api`.
- Shared UI primitives belong in `frontend/src/lib/components/ui`.
- Formatting belongs in `frontend/src/lib/utils/format.ts`.
- File type logic belongs in `frontend/src/lib/utils/fileTypes.ts`.
- Central config belongs in `frontend/src/lib/config.ts`.

To test and validate a change, see [Testing and CI](testing.md).
