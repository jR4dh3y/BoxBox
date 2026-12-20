/**
 * The signed-in account's share links by path, for the Shared and Expiry columns. Each server
 * is read on its own, when a list confirms a folder on it and after a share dialog changes a
 * link there, so a link made in another window shows up on the next load.
 */
import { isLocalDesktop } from '#lib/api/desktop.js';
import { onRemoteServersChanged, parseRemotePath } from '#lib/api/remotePaths.js';
import { listSharesOn } from '#lib/api/shareManagement.js';
import type { ShareRecord } from '#lib/api/shares.js';
import {
	nextShareExpiry,
	shareCell as formatShareCell,
	shareStatuses,
	type ShareStatus
} from '#lib/browse/shareStatus.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';

/** Formats a Shared or Expiry table cell from the cached status for `path`. */
export function shareCell(
	path: string,
	column: 'shared' | 'expiry'
): { text: string; title: string } {
	const { dateFormat, listShowTime } = settingsStore.current;
	return formatShareCell(shareStatusStore.get(path), column, dateFormat, listShowTime);
}

/** Maximum signed 32-bit delay `setTimeout` accepts without overflowing to 1 ms. */
const MAX_TIMER_MS = 2_147_483_647;

/** This instance (`local`) or a saved server's ID. */
function serverOf(path: string): string {
	const source = parseRemotePath(path);
	return source.kind === 'remote' ? source.serverId : 'local';
}

/** A server's read in flight, and whether another was asked for while it ran. */
interface Read {
	again: boolean;
}

class ShareStatusStore {
	private statuses = $state.raw<ReadonlyMap<string, ReadonlyMap<string, ShareStatus>>>(new Map());
	// Reactive so rows drawn before the first read update when it arrives.
	private session = $state.raw<AbortSignal | null>(null);
	/** At most one read per server runs; asking during it queues one more. */
	private reads: Partial<Record<string, Read>> = {};
	/** Active expiry timers per server, recomputing statuses when the earliest link ends. */
	private timers = new Map<string, ReturnType<typeof setTimeout>>();
	/** Incremented when saved remote servers change so older remote reads and timers cannot apply. */
	private remoteGeneration = 0;

	constructor() {
		onRemoteServersChanged(() => this.clearRemote());
	}

	get(path: string): ShareStatus | undefined {
		// Nothing read for an account that has since signed out is shown.
		if (this.session !== settingsStore.sessionSignal) return undefined;
		return this.statuses.get(serverOf(path))?.get(path);
	}

	private clearTimer(server: string): void {
		const timer = this.timers.get(server);
		if (timer !== undefined) {
			clearTimeout(timer);
			this.timers.delete(server);
		}
	}

	private clearAllTimers(): void {
		for (const timer of this.timers.values()) clearTimeout(timer);
		this.timers.clear();
	}

	private clearRemote(): void {
		this.remoteGeneration++;
		for (const server of [...this.timers.keys()]) {
			if (server !== 'local') this.clearTimer(server);
		}
		for (const server of Object.keys(this.reads)) {
			if (server !== 'local') delete this.reads[server];
		}
		const local = this.statuses.get('local');
		if (this.statuses.size > (local ? 1 : 0)) {
			this.statuses = local ? new Map([['local', local]]) : new Map();
		}
	}

	private applyShares(
		server: string,
		shares: readonly ShareRecord[],
		signal: AbortSignal,
		generation: number
	): void {
		this.clearTimer(server);
		if (signal.aborted || this.session !== signal) return;
		if (server !== 'local' && this.remoteGeneration !== generation) return;
		const now = Date.now();
		this.statuses = new Map([...this.statuses, [server, shareStatuses(shares, now)]]);
		const earliest = nextShareExpiry(shares, now);
		if (earliest === null) return;
		const delay = Math.min(Math.max(1, earliest - now), MAX_TIMER_MS);
		this.timers.set(
			server,
			setTimeout(() => {
				this.applyShares(server, shares, signal, generation);
			}, delay)
		);
	}

	/** Clears cached statuses and timers; used by tests. */
	reset(): void {
		this.clearAllTimers();
		this.remoteGeneration++;
		this.session = null;
		this.statuses = new Map();
		this.reads = {};
	}

	/** Reads the links of the server `path` is on. */
	refresh(path: string): void {
		const signal = settingsStore.sessionSignal;
		if (this.session !== signal) {
			this.clearAllTimers();
			this.session = signal;
			this.statuses = new Map();
			this.reads = {};
			if (!signal.aborted) {
				signal.addEventListener(
					'abort',
					() => {
						if (this.session === signal) this.clearAllTimers();
					},
					{ once: true }
				);
			}
		}
		if (signal.aborted) return;
		const server = serverOf(path);
		// The local desktop server's own links cannot be opened from outside this computer.
		if (server === 'local' && isLocalDesktop()) return;
		const running = this.reads[server];
		if (running) {
			running.again = true;
			return;
		}
		const generation = server === 'local' ? 0 : this.remoteGeneration;
		const read: Read = { again: false };
		this.reads[server] = read;
		const settle = (shares: readonly ShareRecord[]) => {
			if (
				signal.aborted ||
				this.reads[server] !== read ||
				(server !== 'local' && this.remoteGeneration !== generation)
			)
				return;
			this.applyShares(server, shares, signal, generation);
			delete this.reads[server];
			if (read.again) this.refresh(path);
		};
		listSharesOn(path).then(
			(shares) => settle(shares),
			// Claiming links that may be gone is worse than showing none.
			() => settle([])
		);
	}
}

export const shareStatusStore = new ShareStatusStore();
