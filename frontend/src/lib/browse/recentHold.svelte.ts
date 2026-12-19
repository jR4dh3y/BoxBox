import { untrack } from 'svelte';
import { browseRequests } from './requests.svelte';

/**
 * Keeps Recent's order while `active` holds, as while Quick Look walks through it; what changed
 * meanwhile shows once it ends. Call during component setup.
 */
export function holdRecentWhile(active: () => boolean): void {
	// A derived flag, so moving to the next file keeps the hold instead of releasing it.
	const holding = $derived(active());
	$effect(() => {
		if (holding) return untrack(() => browseRequests.holdRecent());
	});
}
