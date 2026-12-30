/**
 * The "Choose a starting point" card on the Overview. Each person sees it once: picking an option
 * or skipping it puts it away for good, and Add location brings it back.
 */
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { storage } from '#lib/utils/storage.js';
import { currentUsername } from '#lib/utils/sessionUser.js';
import { startingPointRequest } from './request.svelte';

export type StartingPointView = 'hidden' | 'choices' | 'desktop';

/** Who has put the card away. */
export interface Dismissals {
	has(user: string): boolean;
	add(user: string): void;
}

const key = (user: string) => `boxbox_starting_point:${user}`;

/** Kept beside the person's settings, as their last location is, so a reload keeps it. */
export const savedDismissals: Dismissals = {
	has(user) {
		try {
			return storage.getString(key(user)) === 'dismissed';
		} catch {
			return false;
		}
	},
	add(user) {
		try {
			storage.setString(key(user), 'dismissed');
		} catch {
			// The card shows again on the next visit.
		}
	}
};

/** The signed-in account and its sign-in; development mode signs in without an account. */
export interface Session {
	user: string;
	signal: AbortSignal;
}

const currentSession = (): Session => ({
	user: currentUsername() ?? 'dev',
	signal: settingsStore.sessionSignal
});

export class StartingPoint {
	/** What the person chose during this sign-in. */
	#chosen = $state<{ signal: AbortSignal; view: StartingPointView } | null>(null);
	readonly #dismissals: Dismissals;
	readonly #request: { session: AbortSignal | null };
	readonly #session: () => Session;

	constructor(
		dismissals: Dismissals = savedDismissals,
		request: { session: AbortSignal | null } = startingPointRequest,
		session: () => Session = currentSession
	) {
		this.#dismissals = dismissals;
		this.#request = request;
		this.#session = session;
	}

	get view(): StartingPointView {
		const { user, signal } = this.#session();
		if (this.requested) return 'choices';
		if (this.#chosen?.signal === signal) return this.#chosen.view;
		return this.#dismissals.has(user) ? 'hidden' : 'choices';
	}

	/** Add location or Back to choices asked for the choices during this sign-in. */
	get requested(): boolean {
		return this.#request.session === this.#session().signal;
	}

	/** Back to choices on the desktop screen; Add location asks the same way. */
	reopen = (): void => {
		this.#request.session = this.#session().signal;
	};

	/** Browse server files, Skip for now, or Done. */
	dismiss = (): void => {
		this.#settle('hidden');
	};

	/** Connect Google Drive on your computer. Choosing it counts as having seen the card. */
	connectOnComputer = (): void => {
		this.#settle('desktop');
	};

	#settle(view: StartingPointView): void {
		const { user, signal } = this.#session();
		this.#dismissals.add(user);
		this.#request.session = null;
		this.#chosen = { signal, view };
	}
}

export const startingPoint = new StartingPoint();
