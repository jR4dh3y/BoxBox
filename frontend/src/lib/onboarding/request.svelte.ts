/**
 * Add location's request for "Choose a starting point". It lives apart from the card's code, which
 * loads only on the Overview, so the sidebar that asks stays small.
 */
import { settingsStore } from '#lib/stores/settings.svelte.js';

/** The sign-in that asked, so the next one in this tab starts afresh. */
export const startingPointRequest = $state<{ session: AbortSignal | null }>({ session: null });

export function requestStartingPoint(): void {
	startingPointRequest.session = settingsStore.sessionSignal;
}
