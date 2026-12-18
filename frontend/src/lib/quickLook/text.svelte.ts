import type { ZoomChange } from './picture.svelte.js';

/** Text sizes, in pixels. */
export const TEXT_SIZE = 13;
const SMALLEST = 9;
const LARGEST = 32;

/** The text's size and wrap; they stay as set while Quick Look moves between files. */
export class TextView {
	size = $state(TEXT_SIZE);
	wrap = $state(false);

	get scale(): number {
		return this.size / TEXT_SIZE;
	}

	get canShrink(): boolean {
		return this.size > SMALLEST;
	}

	get canGrow(): boolean {
		return this.size < LARGEST;
	}

	change(change: ZoomChange): void {
		const next = change === 'in' ? this.size + 1 : change === 'out' ? this.size - 1 : TEXT_SIZE;
		this.size = Math.min(LARGEST, Math.max(SMALLEST, next));
	}
}
