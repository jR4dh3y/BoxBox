import type { useBrowsePaste as createBrowsePaste } from './pasteRuntime.svelte';
import type { BrowseData } from './data.svelte';
import type { BrowseLocation } from './location.svelte';
import type { TransferOperation, TransferSource } from './transfers';
import { getBrowseClipboardPublication } from './clipboardPublication';
import { toastStore } from '#lib/stores/toast.svelte.js';

/** Load transfers and clipboard completion only when paste is requested. */
export function useBrowsePaste(location: BrowseLocation, data: BrowseData) {
	let controller = $state.raw<ReturnType<typeof createBrowsePaste> | null>(null);
	let loading = $state(false);

	async function run(action: (runtime: ReturnType<typeof createBrowsePaste>) => Promise<unknown>) {
		if (loading) return;
		loading = true;
		try {
			if (!controller) {
				const module = await import('./pasteRuntime.svelte');
				controller = module.useBrowsePaste(location, data);
			}
			await action(controller);
		} catch (error) {
			toastStore.error(error instanceof Error ? error.message : 'Unable to load transfers');
		} finally {
			loading = false;
		}
	}

	return {
		get busy() {
			return loading || (controller?.busy ?? false);
		},
		/** Pastes into the open folder, or into `into`, such as a path crumb or a sidebar place. */
		async paste(into?: string, approvedRevision?: number) {
			const here = into === undefined || into === location.path;
			const destination = into ?? location.path;
			// From Drives the open path is empty, but a drive or place chosen to paste into is not.
			if (!destination || (here && !data.canCreate)) return;
			const opened = approvedRevision === undefined ? location.path : destination;
			const revision = approvedRevision ?? getBrowseClipboardPublication().revision;
			return run(async (runtime) => {
				if (opened !== location.path || revision !== getBrowseClipboardPublication().revision) {
					toastStore.info(
						'The folder or clipboard changed. Paste again to use the current selection.'
					);
					return;
				}
				await runtime.paste(destination, approvedRevision !== undefined);
			});
		},
		transfer(operation: TransferOperation, items: TransferSource[], destination: string) {
			return run((runtime) => runtime.transfer(operation, items, destination));
		}
	};
}
