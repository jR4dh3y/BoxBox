/**
 * The gallery's data: the month counts, and each month's items, read as its rows come into
 * view. A refresh reads the counts and the months on screen again and swaps them in at once.
 */
import type { CatalogItem } from '#lib/api/catalogItem.js';
import {
	libraryTimeline,
	queryLibrary,
	type LibraryQuery,
	type MonthCount
} from '#lib/api/library.js';
import { browseRequests } from '#lib/browse/requests.svelte.js';
import type { GalleryShow } from './galleryQuery.js';
import { MonthQueue } from './monthQueue.js';
import { monthRange } from './months.js';

const PAGE = 500;
/** Months read at once while scrolling. */
const PARALLEL = 3;
/** How long a month that failed to load waits before it is asked for again. */
const RETRY_MS = 5000;

interface MonthItems {
	items: CatalogItem[];
	next?: string;
	complete: boolean;
}

export type Timeline =
	| { kind: 'loading' }
	| { kind: 'ready'; months: MonthCount[] }
	| { kind: 'failed'; message: string };

const message = (error: unknown) =>
	error instanceof Error ? error.message : 'The gallery could not load';

export class Gallery {
	readonly key: string;
	timeline = $state.raw<Timeline>({ kind: 'loading' });
	/** Each month read so far, by `YYYY-MM`; replaced whole, never changed in place. */
	private loaded = $state.raw<Readonly<Record<string, MonthItems>>>({});
	/** The months as drawn: a month read in full counts what it holds. */
	readonly months: MonthCount[] = $derived.by(() =>
		this.timeline.kind === 'ready'
			? this.timeline.months.map(({ month, count }) => {
					const loaded = this.loaded[month];
					return { month, count: loaded?.complete ? loaded.items.length : count };
				})
			: []
	);
	/** Every item read so far, in the gallery's order. */
	readonly items: CatalogItem[] = $derived.by(() =>
		this.months.flatMap(({ month }) => this.loaded[month]?.items ?? [])
	);
	readonly total: number = $derived(this.months.reduce((sum, month) => sum + month.count, 0));
	/** Where the grid was scrolled, so Back returns there. */
	scrollTop = 0;

	private readonly queue = new MonthQueue(PARALLEL, RETRY_MS);
	private retryTimer: ReturnType<typeof setTimeout> | null = null;
	private generation = 0;
	private readonly lifetime = new AbortController();

	constructor(readonly query: LibraryQuery) {
		this.key = JSON.stringify(query);
	}

	private get signal(): AbortSignal {
		return AbortSignal.any([this.lifetime.signal, browseRequests.sessionSignal]);
	}

	itemsOf(month: string): readonly CatalogItem[] {
		return this.loaded[month]?.items ?? [];
	}

	/**
	 * The months on screen and how many of each one's items they show, most needed first.
	 * Months that leave the screen are read again when they come back after a refresh.
	 */
	show(needed: ReadonlyMap<string, number>): void {
		this.queue.want(needed);
		this.pump();
	}

	private clearRetry(): void {
		if (this.retryTimer !== null) {
			clearTimeout(this.retryTimer);
			this.retryTimer = null;
		}
	}

	private pump(): void {
		this.clearRetry();
		const now = Date.now();
		for (const month of this.queue.take((month) => this.loaded[month], now))
			void this.readPage(month, this.loaded[month]);
		if (this.lifetime.signal.aborted) return;
		const wait = this.queue.nextRetryIn((month) => this.loaded[month], now);
		if (wait !== null) {
			this.retryTimer = setTimeout(
				() => {
					this.retryTimer = null;
					if (!this.lifetime.signal.aborted) this.pump();
				},
				Math.max(1, wait)
			);
		}
	}

	private async readPage(month: string, have: MonthItems | undefined): Promise<void> {
		const generation = this.generation;
		const signal = this.signal;
		let ok = false;
		try {
			const page = await queryLibrary(
				{ ...this.query, date: monthRange(month) },
				have?.next,
				PAGE,
				signal
			);
			if (generation !== this.generation || signal.aborted) return;
			this.loaded = {
				...this.loaded,
				[month]: {
					items: have ? [...have.items, ...page.items] : page.items,
					next: page.next,
					complete: page.next === undefined
				}
			};
			ok = true;
		} catch {
			// The month is asked for again after a moment, while it is still on screen.
		} finally {
			if (generation === this.generation) this.queue.done(month, ok, Date.now());
		}
		if (generation === this.generation && !signal.aborted) this.pump();
	}

	/** Every page of `month` up to `depth` items, or the whole month. */
	private async readMonth(month: string, depth: number, signal: AbortSignal): Promise<MonthItems> {
		let items: CatalogItem[] = [];
		let next: string | undefined;
		do {
			const page = await queryLibrary(
				{ ...this.query, date: monthRange(month) },
				next,
				PAGE,
				signal
			);
			items = items.concat(page.items);
			next = page.next;
		} while (next && items.length < depth);
		return { items, next, complete: next === undefined };
	}

	/**
	 * Reads the counts and the months on screen again, then shows them together, so nothing
	 * moves twice. A failed refresh keeps what is shown.
	 */
	async refresh(): Promise<void> {
		const generation = ++this.generation;
		this.clearRetry();
		this.queue.reset();
		const signal = this.signal;
		try {
			const months = await libraryTimeline(this.query, signal);
			const shown = [...this.queue.shown].filter(([month]) =>
				months.some((entry) => entry.month === month)
			);
			const read = await Promise.all(
				shown.map(async ([month, count]): Promise<[string, MonthItems]> => {
					const depth = Math.max(count, this.loaded[month]?.items.length ?? 0);
					return [month, await this.readMonth(month, depth, signal)];
				})
			);
			if (generation !== this.generation || signal.aborted) return;
			this.timeline = { kind: 'ready', months };
			this.loaded = Object.fromEntries(read);
		} catch (error) {
			if (generation !== this.generation || signal.aborted) return;
			if (this.timeline.kind !== 'ready')
				this.timeline = { kind: 'failed', message: message(error) };
		}
		this.pump();
	}

	dispose(): void {
		this.clearRetry();
		this.lifetime.abort();
	}
}

let current: Gallery | null = null;
/** The strip and folder picked last, so the gallery opens as it was left. */
export const galleryChoice: { show: GalleryShow; scope: string | null } = {
	show: 'all',
	scope: null
};
browseRequests.onChange((event) => {
	if (event !== 'reset') return;
	current?.dispose();
	current = null;
	galleryChoice.show = 'all';
	galleryChoice.scope = null;
});

/** The gallery for `query`, kept while it stays the one shown, so Back finds it as it was. */
export function galleryFor(query: LibraryQuery): Gallery {
	const key = JSON.stringify(query);
	if (current?.key === key) return current;
	current?.dispose();
	current = new Gallery(query);
	return current;
}
