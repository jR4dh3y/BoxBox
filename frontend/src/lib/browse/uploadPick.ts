import { toastStore } from '#lib/stores/toast.svelte.js';
import { queueUploads } from '#lib/stores/uploadQueue.svelte.js';
import { entriesFromFiles } from '#lib/utils/uploadEntries.js';

export interface PickedUploadTarget {
	destination: string;
	atRoot: boolean;
	readOnly: boolean;
	signal: AbortSignal;
}

/** Validates the captured folder and queues files picked from an `<input type="file">`. */
export function startPickedUpload(files: File[], target: PickedUploadTarget): void {
	if (target.atRoot) {
		toastStore.warning('Navigate to a folder first to upload files');
		return;
	}
	if (target.readOnly) {
		toastStore.error('Cannot upload to read-only location');
		return;
	}
	if (target.signal.aborted) return;
	void queueUploads(entriesFromFiles(files), target.destination).catch(() =>
		toastStore.error('Unable to start uploads')
	);
}
