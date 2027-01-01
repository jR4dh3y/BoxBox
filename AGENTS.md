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

- Before raising a finding, trace who can trigger it, what it costs them and what happens to users. Apply the same standard to Greptile, other bots and human reviewers.
- Skip "just for the sake of it bugs" that require contrived conditions and have no credible user impact. Do not open a review comment, change code or ask the user to decide.
- When handling existing PR feedback, resolve those threads and keep going. Briefly explain the unlikely precondition and missing impact in the user summary or, when authorized to post, in the GitHub thread. If you cannot resolve a thread, say so.
- Investigate plausible harm even when rare. A cheap denial of service through ordinary authenticated inputs, data loss or a permissions bypass warrants action.

### Examples to skip and why

- **BoxBox search retaining gigabytes of hidden names.** A folder with thousands of files can have no `.hidden` list at all. Reaching 1 GiB of raw list data at the 1 MiB cap would require reading 1,024 full lists in one search. That calculation says little about actual heap use. Check parsed maps, cached paths and empty entries before dismissing memory pressure on large trees or a cheap way to trigger it.
- **SQLite CLI memory error under `--unsafe-testing`.** A user has to launch the CLI with a flag that deliberately enables unsafe tests. Ordinary queries cannot turn that flag on. Investigate if the same failure occurs with default settings.
- **Stack overflow from 4,000 chained generated columns.** In a trusted schema, a developer would have to define thousands of columns that each depend on the previous one. Adding millions of rows never deepens that chain. Reconsider if users can supply schemas.
- **End-of-month calculation fails in December 9999.** A file manager working with ordinary file dates would need a timestamp in the last month of year 9999 to hit this path. Check whether the application uses that date to mean “never expires” since that could make it common.
- **`abs(-0.0)` returns negative zero.** Both zeros compare equal, so a caller checking whether a value is zero gets the same answer. Investigate if the sign affects displayed output, serialization or a later calculation.

## Pull requests

- Explain the user problem first. Then explain the solution.
- Do not commit, push or merge without permission.
