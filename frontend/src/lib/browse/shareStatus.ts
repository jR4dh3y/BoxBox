/**
 * What the Shared and Expiry columns say about an item: its active share links, joined to the
 * listing by path so directory responses stay the same for every viewer.
 */
import { hasShareExpiry, type ShareRecord } from '#lib/api/shares.js';
import { formatFileDate } from '#lib/utils/format.js';

/** An item's active links. `expiresAt` is the last of their deadlines, or null when one never ends. */
export interface ShareStatus {
	links: number;
	expiresAt: string | null;
}

/** Each shared path's links, without those that ended by `now`. */
export function shareStatuses(
	shares: readonly ShareRecord[],
	now: number
): ReadonlyMap<string, ShareStatus> {
	const statuses = new Map<string, ShareStatus>();
	for (const share of shares) {
		const deadline = hasShareExpiry(share.expiresAt) ? share.expiresAt : null;
		if (deadline !== null && Date.parse(deadline) <= now) continue;
		const known = statuses.get(share.path);
		if (!known) {
			statuses.set(share.path, { links: 1, expiresAt: deadline });
			continue;
		}
		const later =
			known.expiresAt === null || deadline === null
				? null
				: Date.parse(deadline) > Date.parse(known.expiresAt)
					? deadline
					: known.expiresAt;
		statuses.set(share.path, { links: known.links + 1, expiresAt: later });
	}
	return statuses;
}

export function sharedLabel(status: ShareStatus | undefined): string {
	if (!status) return '';
	return status.links === 1 ? 'Yes' : `${status.links} links`;
}

export function expiryLabel(status: ShareStatus | undefined): string {
	if (!status) return '';
	return status.expiresAt === null ? 'Never' : formatFileDate(status.expiresAt);
}
