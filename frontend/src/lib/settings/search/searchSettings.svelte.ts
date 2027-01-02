/**
 * Settings → Search: the indexed folders and the processor, read from the server and read again
 * as indexing moves on. Every change goes to the server, then the page reads what it holds.
 */
import {
	addExclusion,
	addIndexedFolder,
	forgetProcessed,
	getCatalog,
	pauseIndexing,
	rebuildCatalog,
	removeExclusion,
	removeIndexedFolder,
	rescanCatalog,
	updateIndexedFolder,
	type CatalogStatus,
	type DataKind,
	type Exclusion
} from '#lib/api/catalog.js';
import {
	getProcessing,
	pauseProcessing,
	setProcessing,
	testProcessing,
	type ProcessingCheck,
	type ProcessingChoice,
	type ProcessingStatus
} from '#lib/api/processing.js';

export type Loaded<T> =
	{ kind: 'loading' } | { kind: 'ready'; value: T } | { kind: 'failed'; message: string };

const message = (error: unknown, fallback: string) =>
	error instanceof Error ? error.message : fallback;

/** Progress arrives often while indexing; the page reads it at most this often. */
const LIVE_MS = 1000;

export class SearchSettings {
	catalog = $state.raw<Loaded<CatalogStatus>>({ kind: 'loading' });
	processing = $state.raw<Loaded<ProcessingStatus>>({ kind: 'loading' });
	/** Why the last change failed; cleared by the next one. */
	problem = $state<string | null>(null);
	busy = $state(false);
	private reads = 0;
	private timer: ReturnType<typeof setTimeout> | undefined;
	private readonly lifetime = new AbortController();

	async refresh(): Promise<void> {
		const read = ++this.reads;
		const signal = this.lifetime.signal;
		const [catalog, processing] = await Promise.allSettled([
			getCatalog(signal),
			getProcessing(signal)
		]);
		if (read !== this.reads || signal.aborted) return;
		// A failed read keeps what is shown; only a first read shows the failure.
		if (catalog.status === 'fulfilled') this.catalog = { kind: 'ready', value: catalog.value };
		else if (this.catalog.kind !== 'ready')
			this.catalog = {
				kind: 'failed',
				message: message(catalog.reason, 'Search settings could not load')
			};
		if (processing.status === 'fulfilled')
			this.processing = { kind: 'ready', value: processing.value };
		else if (this.processing.kind !== 'ready')
			this.processing = {
				kind: 'failed',
				message: message(processing.reason, 'Processing settings could not load')
			};
	}

	/** Indexing or processing moved on: read again soon, once for a burst of messages. */
	live(): void {
		if (this.timer) return;
		this.timer = setTimeout(() => {
			this.timer = undefined;
			void this.refresh();
		}, LIVE_MS);
	}

	private async change(work: () => Promise<unknown>, fallback: string): Promise<boolean> {
		this.busy = true;
		this.problem = null;
		try {
			await work();
			await this.refresh();
			return true;
		} catch (error) {
			this.problem = message(error, fallback);
			return false;
		} finally {
			this.busy = false;
		}
	}

	addFolder(path: string): Promise<boolean> {
		return this.change(() => addIndexedFolder(path), 'The folder could not be added.');
	}

	setReadContents(folder: number, readContents: boolean): Promise<boolean> {
		return this.change(
			() => updateIndexedFolder(folder, { readContents }),
			'The folder could not be changed.'
		);
	}

	setConsent(folder: number, consent: DataKind[]): Promise<boolean> {
		return this.change(
			() => updateIndexedFolder(folder, { consent }),
			'What the folder sends could not be changed.'
		);
	}

	removeFolder(folder: number): Promise<boolean> {
		return this.change(() => removeIndexedFolder(folder), 'The folder could not be removed.');
	}

	rescan(folder?: number): Promise<boolean> {
		return this.change(() => rescanCatalog(folder), 'The folders could not be read again.');
	}

	pause(paused: boolean): Promise<boolean> {
		return this.change(() => pauseIndexing(paused), 'Indexing could not be paused.');
	}

	addExclusion(kind: Exclusion['kind'], value: string): Promise<boolean> {
		return this.change(() => addExclusion(kind, value), 'The exclusion could not be added.');
	}

	removeExclusion(exclusion: number): Promise<boolean> {
		return this.change(() => removeExclusion(exclusion), 'The exclusion could not be removed.');
	}

	rebuild(): Promise<boolean> {
		return this.change(() => rebuildCatalog(), 'The catalog could not be rebuilt.');
	}

	/** One folder's processed data, or every folder's. */
	forget(folder?: number): Promise<boolean> {
		return this.change(() => forgetProcessed(folder), 'What was processed could not be deleted.');
	}

	saveProcessing(choice: ProcessingChoice): Promise<boolean> {
		return this.change(() => setProcessing(choice), 'The processor could not be saved.');
	}

	pauseProcessing(paused: boolean): Promise<boolean> {
		return this.change(() => pauseProcessing(paused), 'Processing could not be paused.');
	}

	/** Checks the models without saving them; the answer or why it failed. */
	async test(
		choice: ProcessingChoice
	): Promise<{ kind: 'checked'; check: ProcessingCheck } | { kind: 'failed'; message: string }> {
		try {
			return { kind: 'checked', check: await testProcessing(choice) };
		} catch (error) {
			return { kind: 'failed', message: message(error, 'The processor did not answer.') };
		}
	}

	dispose(): void {
		clearTimeout(this.timer);
		this.lifetime.abort();
	}
}
