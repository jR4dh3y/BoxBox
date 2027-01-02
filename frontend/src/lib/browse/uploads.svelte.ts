import { toastStore } from '#lib/stores/toast.svelte.js';
import { uploadQueue } from '#lib/stores/uploadQueue.svelte.js';
import type { BrowseData } from './data.svelte';
import type { BrowseLocation } from './location.svelte';
import { browseRequests } from './requests.svelte';

/** Picking files or folders to upload into the current folder. */
export function useBrowseUploads(location: BrowseLocation, data: BrowseData) {
	let fileInput = $state<HTMLInputElement>();
	let folderInput = $state<HTMLInputElement>();
	let refreshTimer: ReturnType<typeof setTimeout> | undefined;

	// The panel announces success even when closed; failures also need a visible toast.
	uploadQueue.onComplete = (_fileName, success, error) => {
		if (!success) toastStore.error(`Upload failed: ${error || 'Unknown error'}`);
	};
	// Uploads keep their destination while the user navigates, so refresh every folder.
	uploadQueue.onRefreshNeeded = () => {
		if (refreshTimer) clearTimeout(refreshTimer);
		refreshTimer = setTimeout(() => data.refreshAll(), 250);
	};

	return {
		get fileInput() {
			return fileInput;
		},
		set fileInput(element: HTMLInputElement | undefined) {
			fileInput = element;
		},
		get folderInput() {
			return folderInput;
		},
		set folderInput(element: HTMLInputElement | undefined) {
			folderInput = element;
		},
		openPicker: () => fileInput?.click(),
		openFolderPicker: () => folderInput?.click(),
		handleInputChange(event: Event & { currentTarget: HTMLInputElement }) {
			const input = event.currentTarget;
			if (input.files && input.files.length > 0) {
				const files = Array.from(input.files);
				const target = {
					destination: location.path,
					atRoot: data.isAtRoot,
					readOnly: data.isReadOnly,
					signal: browseRequests.sessionSignal
				};
				void import('./uploadPick.js').then(({ startPickedUpload }) =>
					startPickedUpload(files, target)
				);
			}
			// Reset so the same file can be picked again
			input.value = '';
		}
	};
}
