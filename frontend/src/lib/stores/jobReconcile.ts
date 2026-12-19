import { isLocalDesktop } from '#lib/api/desktop.js';
import { CONFIG } from '#lib/config.js';
import { jobsStore } from './jobs.svelte.js';

/**
 * Re-reads the job list slowly until the returned function stops it. The socket
 * drops frames for a client that cannot keep up, and a waiting job sends nothing
 * more until it is answered. The desktop app's event stream needs none of this.
 */
export function reconcileJobs(): () => void {
	if (isLocalDesktop()) return () => {};
	const timer = setInterval(() => void jobsStore.loadJobs(), CONFIG.query.jobsReconcileIntervalMs);
	return () => clearInterval(timer);
}
