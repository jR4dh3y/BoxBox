import { untrack } from 'svelte';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { browseRequests } from './requests.svelte';
import { templatesIn } from './templates';

/**
 * The templates for a menu, read again each time a menu that offers them opens. Call during
 * the menu's setup; none until the folder is read, none when no folder is set, and none while
 * `offered` is false, as in Recent, which takes no new items.
 */
export function useTemplates(offered: () => boolean = () => true) {
	const folder = $derived(offered() ? settingsStore.current.templatesFolder : null);
	const listing = $derived(folder ? browseRequests.folder(folder) : null);
	$effect(() => {
		const path = folder;
		if (!path) return;
		return untrack(() => browseRequests.observe(path));
	});
	const templates = $derived(templatesIn(listing?.value?.items ?? []));
	return {
		get current() {
			return templates;
		}
	};
}
