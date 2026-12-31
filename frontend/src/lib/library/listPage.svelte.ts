/**
 * A collection's or a smart folder's items, for its page. A smart folder lists its pages one
 * after another as they arrive; a refresh reads as many again and swaps them in at once.
 */
import type { CatalogItem } from '#lib/api/catalogItem.js';
import { ApiRequestError } from '#lib/api/client.js';
import { collectionItems, smartFolderItems } from '#lib/api/library.js';
import { browseRequests } from '#lib/browse/requests.svelte.js';

export type ListSource = { kind: 'collection'; id: string } | { kind: 'smart-folder'; id: string };

/** What an items page lists: a search's results in the folder shown, or a saved view's items. */
export type ItemsSource = ListSource | { kind: 'search' };

const PAGE = 500;
/** A smart folder lists at most this many; a narrower filter shows the rest. */
export const LIST_LIMIT = 10_000;

export type ListState =
	| { kind: 'loading' }
	| {
			kind: 'ready';
			title: string;
			items: CatalogItem[];
			/** A collection's items that are gone or can no longer be opened. */
			missing: string[];
			/** More pages are on their way. */
			more: boolean;
			/** The list stopped at `LIST_LIMIT` items. */
			limited: boolean;
	  }
	| { kind: 'failed'; message: string };

function failure(error: unknown, source: ListSource): string {
	if (error instanceof ApiRequestError && error.status === 404)
		return source.kind === 'collection'
			? 'This collection was deleted.'
			: 'This smart folder was deleted.';
	return error instanceof Error ? error.message : 'This page could not load';
}

export class LibraryList {
	state = $state.raw<ListState>({ kind: 'loading' });
	private generation = 0;
	private readonly lifetime = new AbortController();

	constructor(readonly source: ListSource) {}

	private get signal(): AbortSignal {
		return AbortSignal.any([this.lifetime.signal, browseRequests.sessionSignal]);
	}

	/** Reads the page again; the items shown stay until the new ones are in. */
	async refresh(): Promise<void> {
		const generation = ++this.generation;
		const signal = this.signal;
		const shown = this.state.kind === 'ready' ? this.state.items.length : 0;
		const current = () => generation === this.generation && !signal.aborted;
		try {
			if (this.source.kind === 'collection') {
				const contents = await collectionItems(this.source.id, signal);
				if (!current()) return;
				this.state = {
					kind: 'ready',
					title: contents.collection.name,
					items: contents.items,
					missing: contents.missing,
					more: false,
					limited: false
				};
				return;
			}
			let items: CatalogItem[] = [];
			let next: string | undefined;
			let title = '';
			do {
				const page = await smartFolderItems(this.source.id, next, PAGE, signal);
				if (!current()) return;
				items = items.concat(page.items);
				next = page.next;
				title = page.smartFolder.name;
				const limited = next !== undefined && items.length >= LIST_LIMIT;
				// The first load shows each page as it comes; a refresh waits to swap all at once.
				if (items.length >= shown || next === undefined || limited)
					this.state = {
						kind: 'ready',
						title,
						items,
						missing: [],
						more: next !== undefined && !limited,
						limited
					};
			} while (next && items.length < LIST_LIMIT);
		} catch (error) {
			if (!current()) return;
			// A stale list beats an error, unless the page itself is gone.
			const gone = error instanceof ApiRequestError && error.status === 404;
			if (gone || this.state.kind !== 'ready')
				this.state = { kind: 'failed', message: failure(error, this.source) };
		}
	}

	dispose(): void {
		this.lifetime.abort();
	}
}
