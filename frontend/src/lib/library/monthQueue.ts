/**
 * Which gallery months to read next: the ones on screen that hold fewer items than they show,
 * a few at a time, and none that failed a moment ago.
 */

export interface MonthHave {
	items: { length: number };
	complete: boolean;
}

export class MonthQueue {
	private wanted = new Map<string, number>();
	private reading = new Set<string>();
	private failed = new Map<string, number>();

	constructor(
		private readonly parallel: number,
		private readonly retryMs: number
	) {}

	/** The months on screen, most needed first, and how many of each one's items they show. */
	want(needed: ReadonlyMap<string, number>): void {
		this.wanted = new Map(needed);
	}

	/** The months on screen now, with how many items each shows. */
	get shown(): ReadonlyMap<string, number> {
		return this.wanted;
	}

	/** Months to start reading, given what each one holds; each is marked as being read. */
	take(have: (month: string) => MonthHave | undefined, now: number): string[] {
		const started: string[] = [];
		for (const [month, count] of this.wanted) {
			if (this.reading.size >= this.parallel) break;
			if (this.reading.has(month) || now - (this.failed.get(month) ?? -Infinity) < this.retryMs)
				continue;
			const held = have(month);
			if (held && (held.complete || held.items.length >= count)) continue;
			this.reading.add(month);
			started.push(month);
		}
		return started;
	}

	done(month: string, ok: boolean, now: number): void {
		this.reading.delete(month);
		if (ok) this.failed.delete(month);
		else this.failed.set(month, now);
	}

	/** Milliseconds until the earliest failed visible month is ready to retry, or null. */
	nextRetryIn(have: (month: string) => MonthHave | undefined, now: number): number | null {
		let soonest: number | null = null;
		for (const [month, count] of this.wanted) {
			if (this.reading.has(month)) continue;
			const held = have(month);
			if (held && (held.complete || held.items.length >= count)) continue;
			const failedAt = this.failed.get(month);
			if (failedAt === undefined) continue;
			const wait = Math.max(0, failedAt + this.retryMs - now);
			if (soonest === null || wait < soonest) soonest = wait;
		}
		return soonest;
	}

	/** Reads in flight belong to what came before; they no longer count. */
	reset(): void {
		this.reading.clear();
		this.failed.clear();
	}
}
