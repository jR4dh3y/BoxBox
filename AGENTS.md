# Working on BoxBox

BoxBox is a self-hosted file manager. A Go API server (`backend/`) embeds a SvelteKit app (`frontend/`).

The root scripts also run the native desktop file manager (`desktop/`, Rust and GPUI) and the marketing site (`website/`). Install JS dependencies with `bun install --cwd frontend` or `bun install --cwd website`. Each package has its own `bun.lock`. Go dependencies remain in `backend/go.mod`; Rust dependencies in `desktop/Cargo.lock`.

Read the code that runs before you change it. Prefer the smallest complete change.

## Commands

- Desktop, from the root: `bun run dev:desktop`, `bun run build:desktop`, `bun run check:desktop`, and `bun run test:desktop`. They wrap `cargo` in `desktop/`. See `desktop/README.md` for Windows and Linux prerequisites and remote mode.

- Backend, from `backend/`: `go vet ./...` and `go test ./...`. The service tests take about 80 seconds. Add `-race` for concurrency changes.
- Frontend, from `frontend/`: `bun run format`, `bun run check`, `bun run lint`, `bun run test`, `bun run build`. Tests use `node:test` and run under `bun test`. A test that imports `.svelte.ts` code needs the preload in `frontend/test/`, which `bun run test` already uses.
- Add a package with `bun add`. Do not edit `package.json` by hand.

## Code

- Use strong types. Do not use `any`. Do not use `as` to silence the compiler.
- Parse external data (WebSocket frames, JSON) into typed values at the boundary. Trust the types inside.
- Model states as unions, not as a bag of optional fields.
- Every Svelte component has `lang="ts"`. Use Tailwind for styling.
- Keep logic out of components. Put it in `frontend/src/lib/`.
- Split files by the knowledge each one owns. Do not write monolithic files.
- Before you add code, check whether it exists or whether you can extend what exists.
- Remove dead code and old paths when you replace them. Do not keep compatibility code for removed behaviour.
- Keep comments short. Explain a reason or a contract, not what the code does.

## Backend

- Resolve every virtual path (`media/movies/a.mkv`) with `mounts.resolve` in `backend/internal/service/mounts.go`. Do not call the validator from a service.
- Keep the confinement helpers in `path_safety.go` for real paths that are already resolved, such as job revalidation and share sub-folders. They are not a replacement for `mounts.resolve`, and you must not remove them.
- Map service errors to HTTP in `backend/internal/handler/errors.go`.

## Frontend

- State uses runes in `.svelte.ts` files. Do not add `svelte/store`.
- A method that an `$effect` calls must not read the state it changes. Wrap that read in `untrack`.
- The browse page is wired from `lib/browse/`: location, data, actions, uploads and selection.

## Desktop file manager (GPUI)

`desktop/` is a native Windows and Linux file manager that looks like BoxBox. It is not a port of the web app or of the Electrobun app it replaced.

- Build each feature the way a native file manager does: talk to the system directly (D-Bus services such as UDisks2 and GVfs, Wayland protocols, freedesktop specs, the kernel). Do not copy how the Go server or the Electrobun host did it, and do not shell out to a command-line tool where the system offers an API.
- Follow Linux file manager behaviour (Thunar, Nautilus, Dolphin) when it differs from the web UI. The web UI sets the look, not the behaviour.
- Hand files to their native apps for editing. Quick Look (`desktop/src/quick_look/`) previews them with the system's own libraries; do not rebuild the web previews or editors.
- Keep filesystem, D-Bus, process and sorting work off the UI thread.
- `desktop/UI_MAP.md` lists what exists and what is left.

## Performance

- Measure the journey the user feels, from click to rendered, before you change anything. A component's own loading state does not count.
- Gate CI on deterministic proxies (allocations, bytes), not wall-clock time. Check that a proxy moves wall-clock time before you trust it, and delete the benchmark if it does not.
- Every benchmark gets a ceiling that only goes down. Lower it when you win. Never raise it to pass a change.
- Do not cut requests that do not block the page. A stale view costs more than a background request. Cache only with an invalidation path, and show cached data only while the server confirms it.
- Keep heavy work off the main thread and load it lazily.
- Show a spinner only after a short delay. Do not animate per token.
- Skip a change that adds real complexity for a few milliseconds.
- When a target is hit, measure the next slow spot. Propose bolder ideas with numbers, and show before/after evidence for visible changes.

## Verify

- Test the changed behaviour at the nearest real boundary. A build does not prove runtime behaviour.
- State each check that passed and each flow you did not test.

## Code review

- Classify findings with contrived preconditions and no credible real-world impact as "just for the sake of it bugs", and ask the user to review them before acting on them.
- List those items separately as nonblocking notes, each with a short reason and a direct question, so actionable issues keep moving.
- Judge findings by realistic reachability, cost and actual user consequences, not by rarity or whether an AI raised them.
- Odd behaviour in a deliberately unsafe test mode may qualify, while a cheap denial of service via normal authenticated inputs is actionable.

## Pull requests

- Explain the user problem first. Then explain the solution.
- Do not commit, push or merge without permission.
