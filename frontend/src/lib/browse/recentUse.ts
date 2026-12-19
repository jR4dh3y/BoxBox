import { isNativePath } from '#lib/api/desktop.js';
import { isRemotePath } from '#lib/api/remotePaths.js';
import { browseRequests } from './requests.svelte';

/** Recent keeps this many files, and the server refuses a longer batch. */
const RECENT_LIMIT = 200;

/** Only this server's own files have a Recent list here. */
function recordable(path: string): boolean {
	return !isRemotePath(path) && !isNativePath(path);
}

/** The newest paths one request may record; the last is the newest. */
export function recentBatch(paths: readonly string[]): string[] {
	return paths.filter(recordable).slice(-RECENT_LIMIT);
}

/**
 * Adds files the user opened, saved or uploaded to Recent; the last is the newest. `session` is
 * the sign-in the use belongs to: once it ends the use is dropped, so it never reaches another
 * account's list.
 * Recent is not read again here, so a list on screen keeps its order under the preview; it
 * catches up when it opens or the window regains focus.
 * Recent is a convenience, so a failure, as on a server without it, stays silent.
 */
export function rememberUse(
	paths: readonly string[],
	session: AbortSignal = browseRequests.sessionSignal
): void {
	const batch = recentBatch(paths);
	if (batch.length === 0 || session.aborted) return;
	// Recording is never awaited, so its code loads with the first use.
	void import('#lib/api/recent.js')
		.then(({ recordRecentFiles }) => recordRecentFiles(batch, session))
		.catch(() => {});
}
