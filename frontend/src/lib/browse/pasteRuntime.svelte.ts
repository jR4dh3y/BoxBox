import { getJob, type Job } from '#lib/api/jobs.js';
import { SvelteSet } from 'svelte/reactivity';
import { isNativePath } from '#lib/api/desktop.js';
import {
	clearDesktopCutClipboard,
	getDesktopClipboard,
	type DesktopClipboardContents
} from '#lib/api/desktopClipboard.js';
import { clipboardStore } from '#lib/stores/clipboard.svelte.js';
import {
	clearBrowseClipboardPublication,
	getBrowseClipboardPublication,
	isCurrentBrowseClipboardSelection,
	shouldReadNativeBrowseClipboard
} from './clipboardPublication';
import { jobsStore } from '#lib/stores/jobs.svelte.js';
import { toastStore } from '#lib/stores/toast.svelte.js';
import { submitTransfers, type TransferOperation, type TransferSource } from './transfers';
import { transferQuestions } from './transferQuestions.svelte';
import type { BrowseData } from './data.svelte';
import type { BrowseLocation } from './location.svelte';

/** A pasted cut clears its clipboard once every move completed without leaving an item behind. */
async function finishCut(
	jobs: readonly Job[],
	clipboard: DesktopClipboardContents | null,
	sourcePaths: string[],
	selectionId: number | null
) {
	const pending = new SvelteSet(jobs.map((job) => job.id));
	try {
		while (pending.size) {
			for (const id of pending) {
				// The store follows live updates; a polled snapshot may be older.
				const job = await getJob(id);
				if (job.state === 'failed' || job.state === 'cancelled' || job.skipped) return;
				if (job.state === 'completed') pending.delete(id);
			}
			if (pending.size) await new Promise((resolve) => setTimeout(resolve, 1500));
		}
		if (
			clipboard?.operation === 'cut' &&
			(selectionId === null || isCurrentBrowseClipboardSelection(selectionId))
		) {
			await clearDesktopCutClipboard(clipboard.items.map((item) => item.path));
		}
		if (
			selectionId !== null &&
			isCurrentBrowseClipboardSelection(selectionId) &&
			clipboardStore.operation === 'cut' &&
			clipboardStore.items.length === sourcePaths.length &&
			clipboardStore.items.every((item) => sourcePaths.includes(item.path))
		) {
			clipboardStore.clear();
			clearBrowseClipboardPublication(selectionId);
		}
	} catch {
		/* Keep the cut selection when completion cannot be confirmed. */
	}
}

interface PasteSource {
	/** Native clipboard contents, or null when pasting the in-app selection. */
	clipboard: DesktopClipboardContents | null;
	selectionId: number | null;
	items: DesktopClipboardContents['items'];
	operation: DesktopClipboardContents['operation'] | null;
}

function inAppPasteSource(): PasteSource {
	const publication = getBrowseClipboardPublication();
	return {
		clipboard: null,
		selectionId: publication.kind === 'external' ? null : publication.revision,
		items: clipboardStore.items.map(({ path, name, isDir }) => ({ path, name, isDir })),
		operation: clipboardStore.operation
	};
}

/** Native contents win unless an in-app copy or cut started while they were being read. */
async function readPasteSource(destination: string): Promise<PasteSource> {
	if (!isNativePath(destination) || !shouldReadNativeBrowseClipboard()) return inAppPasteSource();
	const started = getBrowseClipboardPublication();
	const unchanged = () => {
		const current = getBrowseClipboardPublication();
		return current.revision === started.revision && current.kind === started.kind;
	};
	try {
		const clipboard = await getDesktopClipboard();
		if (!unchanged()) return inAppPasteSource();
		return {
			clipboard,
			selectionId: started.kind === 'external' ? null : started.revision,
			items: clipboard?.items ?? [],
			operation: clipboard?.operation ?? null
		};
	} catch (error) {
		const fallback = inAppPasteSource();
		if (unchanged() && fallback.items.length === 0) throw error;
		return fallback;
	}
}

export function useBrowsePaste(location: BrowseLocation, data: BrowseData) {
	let busy = $state(false);

	/** Starts one asking job per item; taken names are asked about as each job reaches them. */
	async function submit(
		operation: TransferOperation,
		items: TransferSource[],
		destination: string,
		clipboard: DesktopClipboardContents | null,
		selectionId: number | null
	) {
		const batch = transferQuestions.startBatch();
		try {
			const result = await submitTransfers(operation, items, destination, {
				stopped: () => batch.cancelled,
				onJobCreated: (job) => {
					jobsStore.upsertJob(job);
					transferQuestions.track(batch, job);
				}
			});
			if (result.state === 'failed') throw result.error;
			// The transfer panel shows submitted jobs, so success needs no toast.
			// Only a pasted cut has a clipboard to clear once the moves finish.
			if (
				result.state === 'submitted' &&
				result.jobs.length &&
				result.jobs.length === items.length &&
				operation === 'move' &&
				(clipboard !== null || selectionId !== null)
			)
				void finishCut(
					result.jobs,
					clipboard,
					items.map((item) => item.path),
					selectionId
				);
		} finally {
			batch.finish();
			data.refreshAll();
		}
	}

	async function run(fallback: string, start: () => Promise<void>) {
		if (busy) return;
		busy = true;
		try {
			await start();
		} catch (error) {
			toastStore.error(error instanceof Error ? error.message : fallback);
		} finally {
			busy = false;
		}
	}

	return {
		get busy() {
			return busy;
		},
		async paste(destination: string = location.path, reviewed = false) {
			const here = destination === location.path;
			if (!destination || (here && !data.canCreate)) return;
			await run('Paste failed', async () => {
				const { clipboard, selectionId, items, operation } = reviewed
					? inAppPasteSource()
					: await readPasteSource(destination);
				if (!items.length || !operation) {
					toastStore.info('The clipboard has no files to paste');
					return;
				}
				await submit(
					operation === 'cut' ? 'move' : 'copy',
					items,
					destination,
					clipboard,
					selectionId
				);
			});
		},
		/** Copies or moves dropped items; conflicts ask the same questions as paste. */
		async transfer(operation: TransferOperation, items: TransferSource[], destination: string) {
			if (items.length === 0) return;
			await run(`${operation === 'move' ? 'Move' : 'Copy'} failed`, () =>
				submit(operation, items, destination, null, null)
			);
		}
	};
}
