/** One volume for every file Quick Look plays, as in the desktop app. */
export const sound = $state({ volume: 1, muted: false });

/** A wheel notch over the volume slider steps it by this. */
const VOLUME_STEP = 0.05;

/**
 * The playback the band's controls read and set. It listens to its `<video>` or `<audio>`
 * rather than binding it, so Svelte's media bindings stay out of the page's first download.
 */
export class MediaPlayback {
	paused = $state(true);
	position = $state(0);
	duration = $state(0);
	failure = $state<string | null>(null);
	element: HTMLMediaElement | null = null;

	get share(): number {
		return this.duration > 0 ? Math.min(1, Math.max(0, this.position / this.duration)) : 0;
	}

	/** Reads the element after any of its media events. */
	sync(event: Event): void {
		const element = event.currentTarget;
		if (!(element instanceof HTMLMediaElement)) return;
		this.paused = element.paused;
		this.position = element.currentTime;
		this.duration = Number.isFinite(element.duration) ? element.duration : 0;
	}

	/** Gives the element the shared volume. */
	applySound(): void {
		if (!this.element) return;
		this.element.volume = sound.volume;
		this.element.muted = sound.muted;
	}

	toggle(): void {
		const element = this.element;
		if (!element) return;
		if (element.paused) void element.play().catch(() => undefined);
		else element.pause();
	}

	seek(share: number): void {
		if (!this.element || this.duration <= 0) return;
		this.position = Math.min(1, Math.max(0, share)) * this.duration;
		this.element.currentTime = this.position;
	}

	fail(error: MediaError | null, kind: 'video' | 'audio'): void {
		this.failure = mediaFailure(error, kind);
	}
}

export function setVolume(level: number): void {
	sound.volume = Math.min(1, Math.max(0, level));
	sound.muted = sound.volume === 0;
}

export function stepVolume(deltaY: number): void {
	setVolume((sound.muted ? 0 : sound.volume) + (deltaY < 0 ? VOLUME_STEP : -VOLUME_STEP));
}

export function toggleMuted(): void {
	if (sound.muted && sound.volume === 0) sound.volume = 1;
	sound.muted = !sound.muted;
}

export type SpeakerIcon = 'muted' | 'low' | 'high';

export function speaker(): SpeakerIcon {
	if (sound.muted || sound.volume === 0) return 'muted';
	return sound.volume < 0.5 ? 'low' : 'high';
}

function mediaFailure(error: MediaError | null, kind: 'video' | 'audio'): string {
	if (error?.code === MediaError.MEDIA_ERR_DECODE)
		return `This ${kind} uses a codec your browser cannot decode. Download it or play it in a native player.`;
	if (error?.code === MediaError.MEDIA_ERR_SRC_NOT_SUPPORTED)
		return `This ${kind} format is not supported by your browser. Download it or play it in a native player.`;
	return `The ${kind} could not be played. The file may be damaged or its codec unsupported.`;
}
