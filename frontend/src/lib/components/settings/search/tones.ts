import type { Tone } from '#lib/settings/search/words.js';

/** A state word's colour; the word itself says the state. */
export const TONES: Readonly<Record<Tone, string>> = {
	success: 'text-success',
	info: 'text-info',
	muted: 'text-text-muted',
	danger: 'text-danger',
	warning: 'text-warning'
};
