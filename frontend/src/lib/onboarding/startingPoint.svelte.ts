/**
 * First-run Welcome & Setup wizard state. Each account sees the full-screen wizard once
 * (picking options or skipping puts it away), and "+ -> Add location" opens it again on demand.
 */
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { storage } from '#lib/utils/storage.js';
import { currentUsername } from '#lib/utils/sessionUser.js';
import { startingPointRequest } from './request.svelte';

export type StartingPointView = 'hidden' | 'choices' | 'desktop';

export type WelcomeStep = 'welcome' | 'storage' | 'people' | 'desktop';

/** Ordered wizard steps based on role and how the person entered `/welcome`. */
export function welcomeStepsForRole(
	isOwner: boolean,
	fromSetup: boolean,
	addMode: boolean
): WelcomeStep[] {
	if (addMode) {
		return isOwner ? ['storage', 'desktop'] : ['desktop'];
	}
	if (!isOwner) {
		return ['welcome', 'desktop'];
	}
	return fromSetup ? ['storage', 'people', 'desktop'] : ['welcome', 'storage', 'people', 'desktop'];
}

/** Who has put the wizard away. */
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
			// The wizard shows again on the next visit.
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

	/** Whether a fresh sign-in should open the full-screen Welcome wizard automatically. */
	get shouldAutoOpen(): boolean {
		const { user, signal } = this.#session();
		if (this.#chosen?.signal === signal) return false;
		return !this.#dismissals.has(user);
	}

	/** Add location asked to open onboarding during this sign-in. */
	get requested(): boolean {
		return this.#request.session === this.#session().signal;
	}

	reopen = (): void => {
		this.#request.session = this.#session().signal;
	};

	/** Finish or skip onboarding for the current account. */
	dismiss = (): void => {
		this.#settle('hidden');
	};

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
