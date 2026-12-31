/**
 * The account's smart folders and collections, for menus, the palette and page titles. The
 * server keeps them; this reads them again whenever files change and after each edit here.
 */
import {
	listCollections,
	listSmartFolders,
	type Collection,
	type SmartFolder
} from '#lib/api/library.js';
import { browseRequests } from '#lib/browse/requests.svelte.js';

type Loaded =
	{ kind: 'idle' } | { kind: 'loading' } | { kind: 'ready' } | { kind: 'failed'; message: string };

class SavedViews {
	collections = $state.raw<Collection[]>([]);
	smartFolders = $state.raw<SmartFolder[]>([]);
	loaded = $state.raw<Loaded>({ kind: 'idle' });
	private generation = 0;

	constructor() {
		browseRequests.onChange((event) => {
			if (event === 'reset') this.clear();
			else if (this.loaded.kind !== 'idle') return this.refresh();
		});
	}

	/** Reads the lists once; later reads come from edits and file changes. */
	ensure(): void {
		if (this.loaded.kind === 'idle') void this.refresh();
	}

	refresh(): Promise<void> {
		// The latest read wins, so a read started before an edit never shows over it.
		const generation = ++this.generation;
		if (this.loaded.kind !== 'ready') this.loaded = { kind: 'loading' };
		const signal = browseRequests.sessionSignal;
		return Promise.all([listCollections(signal), listSmartFolders(signal)])
			.then(([collections, smartFolders]) => {
				if (generation !== this.generation) return;
				this.collections = collections;
				this.smartFolders = smartFolders;
				this.loaded = { kind: 'ready' };
			})
			.catch((error: unknown) => {
				if (generation !== this.generation || signal.aborted) return;
				// Lists already shown stay; menus still offer a new collection.
				if (this.loaded.kind !== 'ready')
					this.loaded = {
						kind: 'failed',
						message: error instanceof Error ? error.message : 'Saved views could not load'
					};
			});
	}

	collection(id: string): Collection | undefined {
		return this.collections.find((collection) => collection.id === id);
	}

	/** Changes with every edit made here, so open pages read themselves again. */
	revision = $state(0);

	/** After a smart folder or collection changed: the lists and the open page read again. */
	edited(): void {
		this.revision++;
		void this.refresh();
	}

	smartFolder(id: string): SmartFolder | undefined {
		return this.smartFolders.find((folder) => folder.id === id);
	}

	private clear(): void {
		this.generation++;
		this.collections = [];
		this.smartFolders = [];
		this.loaded = { kind: 'idle' };
	}
}

export const savedViews = new SavedViews();
