/**
 * The catalog's WebSocket messages as counters an effect can follow. Neither message says
 * what changed, so a page that shows catalog data reads it again on each.
 */
import { websocketStore } from '#lib/stores/websocket.svelte.js';

class CatalogLive {
	/** Indexed files changed: galleries, smart folders and collections read again. */
	files = $state(0);
	/** Indexing or processing progress changed: the owner's Settings read again. */
	status = $state(0);

	constructor() {
		websocketStore.catalog.addEventListener('catalog_changed', () => this.files++);
		websocketStore.catalog.addEventListener('catalog_status', () => this.status++);
	}
}

export const catalogLive = new CatalogLive();
