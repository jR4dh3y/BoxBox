/**
 * What the Shared and Expiry columns say about an item: its active share links, joined to the
 * listing by path so directory responses stay the same for every viewer.
 */
import { hasShareExpiry, type ShareRecord } from '#lib/api/shares.js';
import { fileDate, fullDate, type DateFormat } from '#lib/utils/dateFormat.js';

/** An item's active links. `expiresAt` is the last of their deadlines, or null when one never ends. */
export interface ShareStatus {
	links: number;
	expiresAt: string | null;
}

/** A link's deadline in epoch milliseconds, or null when it never expires. */
function deadlineMillis(expiresAt: string | undefined): number | null {
	if (!hasShareExpiry(expiresAt)) return null;
	const millis = Date.parse(expiresAt);
	return Number.isNaN(millis) ? null : millis;
}

/** Each shared path's links, without those that ended by `now`. */
export function shareStatuses(
	shares: readonly ShareRecord[],
	now: number
): ReadonlyMap<string, ShareStatus> {
	const statuses = new Map<string, ShareStatus>();
	for (const share of shares) {
		const deadlineMs = deadlineMillis(share.expiresAt);
		if (deadlineMs !== null && deadlineMs <= now) continue;
		const deadline = deadlineMs === null ? null : (share.expiresAt ?? null);
		const known = statuses.get(share.path);
		if (!known) {
			statuses.set(share.path, { links: 1, expiresAt: deadline });
			continue;
		}
		const later =
			known.expiresAt === null || deadline === null || deadlineMs === null
				? null
				: deadlineMs > Date.parse(known.expiresAt)
					? deadline
					: known.expiresAt;
		statuses.set(share.path, { links: known.links + 1, expiresAt: later });
	}
	return statuses;
}

/** The earliest active deadline after `now` in epoch milliseconds, or null if none expire. */
export function nextShareExpiry(shares: readonly ShareRecord[], now: number): number | null {
	let earliest: number | null = null;
	for (const share of shares) {
		const deadlineMs = deadlineMillis(share.expiresAt);
		if (deadlineMs === null || deadlineMs <= now) continue;
		if (earliest === null || deadlineMs < earliest) earliest = deadlineMs;
	}
	return earliest;
}

export function sharedLabel(status: ShareStatus | undefined): string {
	if (!status) return '';
	return status.links === 1 ? 'Yes' : `${status.links} links`;
}

export function expiryLabel(
	status: ShareStatus | undefined,
	format: DateFormat,
	withTime: boolean
): string {
	if (!status) return '';
	return status.expiresAt === null ? 'Never' : fileDate(status.expiresAt, format, withTime);
}

/** Text and tooltip for a Shared or Expiry table cell. */
export function shareCell(
	status: ShareStatus | undefined,
	column: 'shared' | 'expiry',
	format: DateFormat,
	withTime: boolean
): { text: string; title: string } {
	if (column === 'shared') {
		const text = sharedLabel(status);
		return { text, title: text };
	}
	const text = expiryLabel(status, format, withTime);
	return {
		text,
		title: status?.expiresAt ? fullDate(status.expiresAt, format) : text
	};
}
