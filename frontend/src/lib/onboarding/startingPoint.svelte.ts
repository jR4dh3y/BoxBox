import { settingsStore } from '#lib/stores/settings.svelte.js';
import { storage } from '#lib/utils/storage.js';
export type WelcomeEntry = 'automatic' | 'setup' | 'invite';
export type WelcomeStep = 'welcome' | 'storage' | 'people' | 'desktop';

export function welcomeStepsForRole(isOwner: boolean): WelcomeStep[] {
	return isOwner ? ['storage', 'people', 'desktop'] : ['welcome', 'desktop'];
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

export class StartingPoint {
	#dismissed = $state<AbortSignal | null>(null);

	constructor(
		private dismissals: Dismissals = savedDismissals,
		private session: () => AbortSignal = () => settingsStore.sessionSignal
	) {}

	shouldShow(user: string, entry: WelcomeEntry = 'automatic'): boolean {
		// Fresh accounts can reuse a username dismissed on a previous installation.
		return (
			this.#dismissed !== this.session() && (entry !== 'automatic' || !this.dismissals.has(user))
		);
	}

	dismiss(user: string): void {
		this.dismissals.add(user);
		this.#dismissed = this.session();
	}
}

export const startingPoint = new StartingPoint();
