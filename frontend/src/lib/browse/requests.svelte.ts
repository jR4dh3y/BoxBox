import { untrack } from 'svelte';
import { directoryUrl, listDirectory, listRoots, getDriveStats } from '#lib/api/files.js';
import type { SearchResponse } from '#lib/api/search.js';
import { earlyStart, type EarlyStartSource } from '#lib/api/earlyStart.js';
import { isRemotePath } from '#lib/api/remotePaths.js';
import { isNativePath } from '#lib/api/desktop.js';
import { CONFIG } from '#lib/config.js';

// Recent and search are opened by choice, so their code loads with their first read.
const readRecent = async (signal: AbortSignal) =>
	(await import('#lib/api/recent.js')).listRecentFiles(signal);
const search = async (path: string, query: string, signal: AbortSignal) =>
	(await import('#lib/api/search.js')).search(path, query, signal);

type Confirmation =
	{ kind: 'idle' } | { kind: 'pending' } | { kind: 'ready' } | { kind: 'failed'; error: Error };

/** Aborting also cancels retry backoff and offline waits. */
function waitForRequest(signal: AbortSignal, delay: number, path: string): Promise<void> {
	return new Promise((resolve) => {
		let stopOnline = () => {};
		const finish = () => {
			clearTimeout(timer);
			signal.removeEventListener('abort', finish);
			stopOnline();
			resolve();
		};
		const online = () => {
			if (typeof navigator === 'undefined' || navigator.onLine !== false) finish();
		};
		signal.addEventListener('abort', finish, { once: true });
		const timer = setTimeout(() => {
			if (!isNativePath(path) && typeof navigator !== 'undefined' && navigator.onLine === false) {
				window.addEventListener('online', online);
				stopOnline = () => window.removeEventListener('online', online);
			} else finish();
		}, delay);
		if (signal.aborted) finish();
	});
}

/** Private request mechanics; the owner below supplies all browse policy. */
class ConfirmationRequest<T> {
	private snapshot = $state.raw<T>();
	private state = $state<Confirmation>({ kind: 'idle' });
	confirmed = $state(0);
	readers = 0;
	idleSince = Date.now();
	private disposed = false;
	private generation = 0;
	private holds = 0;
	private request: { controller: AbortController; done: Promise<void> } | undefined;

	constructor(
		private readonly fetch: (signal: AbortSignal) => Promise<T>,
		private readonly path = '',
		private readonly retainSnapshot = true
	) {}

	get value() {
		return this.state.kind === 'ready' || (this.retainSnapshot && this.state.kind !== 'idle')
			? this.snapshot
			: undefined;
	}
	get error() {
		return this.state.kind === 'failed' ? this.state.error : null;
	}
	get pending() {
		return this.state.kind === 'pending';
	}

	/** While held, the value shown stays: reads wait, and a read already in flight is not shown. */
	private get kept() {
		return this.holds > 0 && this.snapshot !== undefined;
	}

	acquire(): () => void {
		this.readers++;
		void this.load();
		let released = false;
		return () =>
			untrack(() => {
				if (released) return;
				released = true;
				if (--this.readers === 0) {
					this.idleSince = Date.now();
					this.cancel();
				}
			});
	}

	load(): Promise<void> {
		if (this.disposed || this.kept) return Promise.resolve();
		if (this.request) return this.request.done;
		const controller = new AbortController();
		const { signal } = controller;
		this.state = { kind: 'pending' };
		const done = (async () => {
			// Yield so cancellation and publication always see the installed request identity.
			await Promise.resolve();
			try {
				let generation: number;
				do {
					generation = this.generation;
					for (let attempt = 0; ; attempt++) {
						await waitForRequest(signal, attempt ? 1000 : 0, this.path);
						if (signal.aborted) return;
						try {
							const value = await this.fetch(signal);
							if (signal.aborted) return;
							if (generation === this.generation && !this.kept) {
								this.snapshot = value;
								this.confirmed = Date.now() > this.confirmed ? Date.now() : this.confirmed + 1;
								this.state = { kind: 'ready' };
							}
							break;
						} catch (error) {
							if (signal.aborted) return;
							if (generation !== this.generation) break;
							if (attempt === 1) throw error;
						}
					}
				} while (generation !== this.generation && !signal.aborted);
			} catch (error) {
				if (!signal.aborted)
					this.state = {
						kind: 'failed',
						error: error instanceof Error ? error : new Error(String(error))
					};
			} finally {
				if (this.request?.controller === controller) this.request = undefined;
			}
		})();
		this.request = { controller, done };
		return done;
	}

	invalidate(): Promise<void> {
		if (this.kept) return Promise.resolve();
		this.generation++;
		if (this.request) return this.request.done;
		if (this.readers) return this.load();
		this.snapshot = undefined;
		this.state = { kind: 'idle' };
		this.confirmed = 0;
		return Promise.resolve();
	}

	/** Keeps the shown value until released, then reads again for what it held back. Release once. */
	hold(): () => void {
		this.holds++;
		let released = false;
		return () =>
			untrack(() => {
				if (released) return;
				released = true;
				if (--this.holds === 0) void this.invalidate();
			});
	}

	private cancel(): void {
		this.request?.controller.abort();
		this.request = undefined;
		this.state = { kind: 'idle' };
	}

	dispose(): void {
		this.disposed = true;
		this.cancel();
		this.snapshot = undefined;
	}
}

/** What this server lists besides folders, made again for each session. */
function catalogRequests() {
	return {
		roots: new ConfirmationRequest((signal) => listRoots(undefined, signal)),
		stats: new ConfirmationRequest((signal) => getDriveStats(undefined, signal)),
		recent: new ConfirmationRequest(readRecent)
	};
}

/** Source-qualified folders and catalogs shared by panes, prefetch and change producers. */
export class BrowseRequests {
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- Cache membership is private; only snapshots are reactive.
	private folders = new Map<
		string,
		ConfirmationRequest<Awaited<ReturnType<typeof listDirectory>>>
	>();
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- Query text changes must not subscribe effects to cache membership.
	private searches = new Map<
		string,
		{ path: string; request: ConfirmationRequest<SearchResponse> }
	>();
	private local = catalogRequests();
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- Listener registration is not render state.
	private changes = new Set<(event: 'changed' | 'reset') => Promise<unknown> | void>();
	private session = $state(0);
	private sessionController = new AbortController();
	private enabled = true;

	constructor(private readonly early: EarlyStartSource = earlyStart) {}

	folder(path: string) {
		void this.session;
		let entry = this.folders.get(path);
		if (!entry) {
			entry = new ConfirmationRequest(async (signal) => {
				const early = await this.early.takeDirectory(directoryUrl(path));
				if (signal.aborted) throw signal.reason;
				return early ?? listDirectory(path, signal);
			}, path);
			this.folders.set(path, entry);
		}
		return entry;
	}

	/** The drives, their space and the account's Recent. */
	catalog() {
		void this.session;
		return this.local;
	}

	matches(path: string, query: string) {
		void this.session;
		const key = JSON.stringify([path, query]);
		let entry = this.searches.get(key);
		if (!entry) {
			entry = {
				path,
				request: new ConfirmationRequest((signal) => search(path, query, signal), path, false)
			};
			this.searches.set(key, entry);
		}
		return entry.request;
	}

	observe(path: string): () => void {
		this.prune();
		return this.enabled ? this.folder(path).acquire() : () => {};
	}

	/** The drives page also reads the space; Recent reads its list again each time it opens. */
	observeCatalog(view: 'drives' | 'recent' | 'folder'): () => void {
		if (!this.enabled) return () => {};
		const { roots, stats, recent } = this.local;
		const releaseRoots = roots.acquire();
		const releaseView =
			view === 'folder' ? () => {} : (view === 'drives' ? stats : recent).acquire();
		return () => {
			releaseRoots();
			releaseView();
		};
	}

	observeSearch(path: string, query: string): () => void {
		this.prune();
		return this.enabled ? this.matches(path, query).acquire() : () => {};
	}

	prefetch(path: string): Promise<void> {
		this.prune();
		const entry = this.folder(path);
		return this.enabled && Date.now() - entry.confirmed > CONFIG.query.prefetchStaleTimeMs
			? entry.load()
			: Promise.resolve();
	}

	async changed(path?: string): Promise<void> {
		if (!this.enabled) return;
		const work: Promise<unknown>[] = [];
		for (const [folder, entry] of this.folders)
			if (path === undefined || folder === path) work.push(entry.invalidate());
		// A folder change may alter recursive search results in a different pane.
		for (const { request } of this.searches.values()) work.push(request.invalidate());
		const { roots, stats, recent } = this.local;
		if (path === undefined) work.push(roots.invalidate(), stats.invalidate());
		// A rename, move or delete anywhere can take a file out of Recent.
		work.push(recent.invalidate());
		for (const changed of this.changes) work.push(Promise.resolve(changed('changed')));
		await Promise.all(work);
	}

	onChange(changed: (event: 'changed' | 'reset') => Promise<unknown> | void): () => void {
		this.changes.add(changed);
		return () => this.changes.delete(changed);
	}

	/**
	 * Keeps Recent's order while a preview walks through it, against every reload; the last
	 * release reads Recent again for what it held back. Release once.
	 */
	holdRecent(): () => void {
		return this.local.recent.hold();
	}

	/** Deferred file actions keep this signal for their entire lifetime. */
	get sessionSignal(): AbortSignal {
		return this.sessionController.signal;
	}

	reset(): void {
		this.enabled = false;
		this.sessionController.abort();
		for (const entry of this.folders.values()) entry.dispose();
		for (const { request } of this.searches.values()) request.dispose();
		for (const request of Object.values(this.local)) request.dispose();
		this.folders.clear();
		this.searches.clear();
		this.local = catalogRequests();
		this.session++;
		for (const changed of this.changes) void changed('reset');
	}

	startSession(): void {
		this.sessionController.abort();
		this.sessionController = new AbortController();
		this.enabled = true;
		this.session++;
	}

	/** One lifecycle per workspace, rather than per pane. */
	connect(): () => void {
		const confirm = (poll = false) => {
			if (!this.enabled || document.visibilityState === 'hidden') return;
			const load = (entry: ConfirmationRequest<unknown>) => {
				if (entry.readers) void entry.load();
			};
			const { roots, stats, recent } = this.local;
			load(roots);
			if (!poll) {
				load(stats);
				load(recent);
			}
			for (const [path, entry] of this.folders) if (!poll || isRemotePath(path)) load(entry);
			for (const { path, request } of this.searches.values())
				if (!poll || isRemotePath(path)) load(request);
			this.prune();
		};
		const focus = () => confirm();
		window.addEventListener('focus', focus);
		window.addEventListener('online', focus);
		document.addEventListener('visibilitychange', focus);
		const timer = setInterval(() => confirm(true), 15_000);
		return () => {
			clearInterval(timer);
			window.removeEventListener('focus', focus);
			window.removeEventListener('online', focus);
			document.removeEventListener('visibilitychange', focus);
		};
	}

	private prune(): void {
		const evict = <T>(
			entries: Map<string, T>,
			request: (entry: T) => ConfirmationRequest<unknown>
		) => {
			const inactive = [...entries]
				.filter(([, value]) => request(value).readers === 0)
				.sort((a, b) => request(a[1]).idleSince - request(b[1]).idleSince);
			for (const [index, [key, entry]] of inactive.entries()) {
				if (inactive.length - index <= 32 && Date.now() - request(entry).idleSince < 300_000) break;
				request(entry).dispose();
				entries.delete(key);
			}
		};
		evict(this.folders, (entry) => entry);
		evict(this.searches, (entry) => entry.request);
	}
}

export const browseRequests = new BrowseRequests();
