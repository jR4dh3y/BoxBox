/**
 * The indexed folders the account can see, by the paths it reaches them by: the gallery's
 * folder choice, and what tells an empty gallery from one still being indexed.
 */
import { listLibraryFolders, type LibraryFolder } from '#lib/api/library.js';
import { browseRequests } from '#lib/browse/requests.svelte.js';

export class GalleryScopes {
	/** Null until read, or when they could not be read. */
	folders = $state.raw<LibraryFolder[] | null>(null);
	private generation = 0;

	async refresh(): Promise<void> {
		const generation = ++this.generation;
		try {
			const folders = await listLibraryFolders(browseRequests.sessionSignal);
			if (generation === this.generation) this.folders = folders;
		} catch {
			// Without the list the gallery still shows every indexed folder it can.
		}
	}
}
