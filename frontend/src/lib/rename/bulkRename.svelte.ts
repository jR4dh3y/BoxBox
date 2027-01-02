/**
 * Bulk rename's state: the pattern, the new names it gives, what the server says of them in a
 * dry run, and the rename itself, which the server does for every item or none.
 */
import { isCatalogItem } from '#lib/api/catalogItem.js';
import type { FileInfo } from '#lib/api/files.js';
import { renameMany } from '#lib/api/rename.js';
import { browseRequests } from '#lib/browse/requests.svelte.js';
import {
	NO_CONTENTS,
	NO_DATES,
	NO_RESULTS,
	byPath,
	dryRun,
	foldersOf,
	readCatalogDates,
	readContentTypes
} from './checks.js';
import {
	DEFAULT_PATTERN,
	insertToken,
	normalize,
	patternProblem,
	removeToken,
	renderName,
	setText,
	setToken,
	type Caret,
	type NamedItem,
	type Part,
	type Token
} from './pattern.js';
import { previewRows, renameRequest, summary, type PreviewRow } from './preview.js';

/** The server renames up to 5,000 items at once. */
export const RENAME_LIMIT = 5000;
const CHECK_DELAY_MS = 250;

export type Phase =
	{ kind: 'editing' } | { kind: 'renaming' } | { kind: 'failed'; message: string };

const message = (error: unknown, fallback: string) =>
	error instanceof Error ? error.message : fallback;

export class BulkRename {
	pattern = $state.raw<Part[]>(normalize(DEFAULT_PATTERN));
	/** Between the old name and its extension, where a token usually goes. */
	caret = $state.raw<Caret>({ part: 2, offset: 0 });
	phase = $state.raw<Phase>({ kind: 'editing' });
	/** The server's last answer for each path. */
	private server = $state.raw(NO_RESULTS);
	private contents = $state.raw(NO_CONTENTS);
	/** Capture dates the catalog gave for items listed without them. */
	private dates = $state.raw(NO_DATES);
	private datesAsked = false;
	private checks = 0;
	private timer: ReturnType<typeof setTimeout> | undefined;
	private readonly lifetime = new AbortController();

	readonly problem: string | null = $derived(patternProblem(this.pattern));
	readonly items: readonly FileInfo[];
	readonly named: NamedItem[];
	readonly newNames: string[];
	readonly rows: PreviewRow[];
	readonly request: { path: string; name: string }[];
	readonly summary: ReturnType<typeof summary>;
	readonly tooMany: boolean;

	constructor(items: readonly FileInfo[], namesIn: (folder: string) => string[] | null) {
		this.items = items;
		this.tooMany = items.length > RENAME_LIMIT;
		this.named = $derived(
			items.map((item) => {
				const known = isCatalogItem(item) ? item : this.dates.get(item.path);
				return { ...item, ...(known ? { date: known.date, takenAt: known.takenAt } : {}) };
			})
		);
		this.newNames = $derived(
			this.problem
				? items.map((item) => item.name)
				: this.named.map((item, index) => renderName(this.pattern, item, index))
		);
		this.rows = $derived(
			previewRows(items, this.newNames, {
				siblings: namesIn,
				server: this.server,
				contents: this.contents
			})
		);
		this.request = $derived(renameRequest(this.rows));
		this.summary = $derived(summary(this.rows));
	}

	private get signal(): AbortSignal {
		return AbortSignal.any([this.lifetime.signal, browseRequests.sessionSignal]);
	}

	/** Reads what each file's contents are, once, for the extension check. */
	async readContents(): Promise<void> {
		try {
			await readContentTypes(this.items, this.signal, (found) => (this.contents = found));
		} catch {
			// Without it the preview cannot warn about extensions; renaming still works.
		}
	}

	private async readDates(): Promise<void> {
		if (this.datesAsked) return;
		this.datesAsked = true;
		const signal = this.signal;
		try {
			const found = await readCatalogDates(this.items, signal);
			if (!signal.aborted) this.dates = found;
		} catch {
			// Items the catalog does not know take their modified time.
		}
	}

	private changed(pattern: Part[], caret?: Caret): void {
		this.checks++;
		this.server = NO_RESULTS;
		this.pattern = pattern;
		if (caret) this.caret = caret;
		if (pattern.some((part) => part.kind === 'date' && part.source === 'taken'))
			void this.readDates();
		clearTimeout(this.timer);
		this.timer = setTimeout(() => void this.check(), CHECK_DELAY_MS);
	}

	insert(token: Token): void {
		const next = insertToken(this.pattern, this.caret, token);
		this.changed(next.pattern, next.caret);
	}

	remove(index: number): void {
		const next = removeToken(this.pattern, index);
		this.changed(next.pattern, next.caret);
	}

	type(index: number, text: string, offset: number): void {
		this.changed(setText(this.pattern, index, text), { part: index, offset });
	}

	edit(index: number, token: Token): void {
		this.changed(setToken(this.pattern, index, token));
	}

	moveCaret(caret: Caret): void {
		this.caret = caret;
	}

	/** Asks the server whether the names shown can be used; a later change wins. */
	private async check(): Promise<void> {
		if (this.tooMany || this.problem) return;
		const ticket = this.checks;
		const signal = this.signal;
		try {
			const answers = await dryRun(this.request, signal);
			if (ticket === this.checks && !signal.aborted) this.server = answers;
		} catch {
			// The rename itself checks again; the preview keeps what the browser can tell.
		}
	}

	/** Renames what the preview offers. Resolves with the new paths, or null when it did not. */
	async apply(): Promise<string[] | null> {
		const request = this.request;
		if (request.length === 0 || this.phase.kind === 'renaming') return null;
		this.phase = { kind: 'renaming' };
		clearTimeout(this.timer);
		this.checks++;
		try {
			const outcome = await renameMany(request, false, this.signal);
			if (outcome.kind === 'blocked') {
				// Keep every name in the preview until the conflict is resolved.
				this.server = byPath(outcome.items);
				this.phase = { kind: 'editing' };
				return null;
			}
			await Promise.all(foldersOf(this.items).map((folder) => browseRequests.changed(folder)));
			return outcome.items
				.filter((result) => result.status === 'renamed')
				.map((result) => result.newPath);
		} catch (error) {
			this.phase = { kind: 'failed', message: message(error, 'The items could not be renamed.') };
			return null;
		}
	}

	dispose(): void {
		clearTimeout(this.timer);
		this.lifetime.abort();
	}
}
