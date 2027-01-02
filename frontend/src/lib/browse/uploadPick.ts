import { browseRequests } from './requests.svelte';
import { toastStore } from '#lib/stores/toast.svelte.js';
import { queueUploads } from '#lib/stores/uploadQueue.svelte.js';
import { entriesFromFiles } from '#lib/utils/uploadEntries.js';
import type { BrowseData } from './data.svelte';
import type { BrowseLocation } from './location.svelte';

/** Validates the current folder and queues files picked from an `<input type="file">`. */
export function startPickedUpload(files: File[], location: BrowseLocation, data: BrowseData): void {
	if (data.isAtRoot) {
		toastStore.warning('Navigate to a folder first to upload files');
		return;
	}
	if (data.isReadOnly) {
		toastStore.error('Cannot upload to read-only location');
		return;
	}
	const destination = location.path;
	if (browseRequests.sessionSignal.aborted) return;
	void queueUploads(entriesFromFiles(files), destination).catch(() =>
		toastStore.error('Unable to start uploads')
	);
}
