import { getProfileArt, type ProfileArt } from '#lib/api/profile.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';

export type ProfileArtState =
	{ kind: 'idle' } | { kind: 'loading' } | { kind: 'ready'; art: ProfileArt } | { kind: 'failed' };

class ProfileArtStore {
	private state = $state.raw<ProfileArtState>({ kind: 'idle' });
	private ownerSignal: AbortSignal | null = null;
	private inFlight: Promise<ProfileArt | null> | null = null;
	private version = 0;

	private ensureSession(): AbortSignal {
		const signal = settingsStore.sessionSignal;
		if (this.ownerSignal !== signal) {
			this.ownerSignal = signal;
			this.inFlight = null;
			this.version += 1;
			this.state = { kind: 'idle' };
			signal.addEventListener(
				'abort',
				() => {
					if (this.ownerSignal === signal) {
						this.ownerSignal = null;
						this.inFlight = null;
						this.version += 1;
						this.state = { kind: 'idle' };
					}
				},
				{ once: true }
			);
		}
		return signal;
	}

	get current(): ProfileArtState {
		return this.ownerSignal === settingsStore.sessionSignal ? this.state : { kind: 'idle' };
	}

	get art(): ProfileArt | undefined {
		const current = this.current;
		return current.kind === 'ready' ? current.art : undefined;
	}

	get isLoading(): boolean {
		const current = this.current;
		return current.kind === 'idle' || current.kind === 'loading';
	}

	/**
	 * Load or revalidate profile art for the active session.
	 * Keeps cached art visible while the server confirms it; clears automatically on session abort.
	 */
	load(): Promise<ProfileArt | null> {
		const signal = this.ensureSession();
		if (this.inFlight) return this.inFlight;
		if (this.state.kind !== 'ready') {
			this.state = { kind: 'loading' };
		}
		const requestVersion = this.version;
		const request = getProfileArt(signal)
			.then((art) => {
				if (this.ownerSignal === signal && !signal.aborted && this.version === requestVersion) {
					this.state = { kind: 'ready', art };
				}
				return art;
			})
			.catch(() => {
				if (
					this.ownerSignal === signal &&
					!signal.aborted &&
					this.version === requestVersion &&
					this.state.kind !== 'ready'
				) {
					this.state = { kind: 'failed' };
				}
				return null;
			})
			.finally(() => {
				if (this.inFlight === request) this.inFlight = null;
			});
		this.inFlight = request;
		return request;
	}

	set(art: ProfileArt): void {
		const signal = this.ensureSession();
		if (!signal.aborted) {
			this.version += 1;
			this.inFlight = null;
			this.state = { kind: 'ready', art };
		}
	}
}

export const profileArtStore = new ProfileArtStore();
