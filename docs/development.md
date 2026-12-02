# Development

This guide covers the local BoxBox development workflow.

## Prerequisites

- Go 1.27+
- Bun 1.1+
- Node.js 22+ for Svelte tooling compatibility
- Rust (stable) for the native desktop app in `desktop/`
- `air` for backend hot reload:

```bash
go install github.com/air-verse/air@latest
```

Make sure `$GOPATH/bin` is on your `PATH`.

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

- SvelteKit frontend through Vite.
- Go backend through `air -c backend/.air.toml`.

The backend uses `backend/config.yaml`. For a safer local setup, edit that file to point at temporary directories instead of broad host paths:

```bash
mkdir -p /tmp/boxbox/media /tmp/boxbox/documents
```

```yaml
mount_points:
  - name: "media"
    path: "/tmp/boxbox/media"
    read_only: false
  - name: "documents"
    path: "/tmp/boxbox/documents"
    read_only: false
```

Run `bun run local:test` to start the web app and backend without Air or
Docker. Sign in with the values you set in `BOXBOX_LOCAL_USER` and
`BOXBOX_LOCAL_PASSWORD`. Each defaults to `admin` for loopback testing.

## Run Pieces Separately

Backend:

```bash
cd backend
go run ./cmd/server -config config.yaml
```

Frontend:

```bash
bun run --cwd frontend dev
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

For local testing without login credentials:

```bash
./dist/boxbox --dev -config backend/config.dev.yaml
```

Development mode disables HTTP and WebSocket authentication and always binds to
`127.0.0.1`, even if the configuration specifies another host. Never use it for
a shared or production deployment.

Production container:

```bash
docker build -t boxbox:local .
```

The Dockerfile builds the frontend first, copies `frontend/build` into `backend/internal/static/dist`, and compiles the Go server with embedded assets.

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
