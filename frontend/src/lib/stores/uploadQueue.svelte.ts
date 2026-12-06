import type { UploadEntry } from '#lib/utils/uploadEntries.js';
import type { uploadStore } from './upload.svelte';

export const uploadQueue: {
	store: typeof uploadStore | null;
	onComplete?: (fileName: string, success: boolean, error?: string) => void;
	onRefreshNeeded?: () => void;
} = $state({ store: null });

export async function queueUploads(entries: UploadEntry[], destination: string): Promise<void> {
	if (entries.length === 0) return;
	const { uploadStore } = await import('./upload.svelte');
	uploadQueue.store = uploadStore;
	uploadStore.addFiles(entries, destination);
}
