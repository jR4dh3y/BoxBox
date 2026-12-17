/**
 * Touch screens select as phone file managers do: a tap opens an item, a long press starts
 * selecting, and while anything is selected a tap picks or unpicks.
 */
const query = typeof matchMedia === 'function' ? matchMedia('(pointer: coarse)') : null;
let coarse = $state(query?.matches ?? false);
query?.addEventListener('change', (event) => (coarse = event.matches));
let lastPointer = $state<string | null>(null);
if (typeof window !== 'undefined')
	window.addEventListener('pointerdown', (event) => (lastPointer = event.pointerType), {
		capture: true,
		passive: true
	});

/** The main pointer is a finger. A mouse plugged into a tablet does not change it. */
export const touchScreen = {
	get current() {
		return coarse;
	}
};

/**
 * A finger drives clicks, double-clicks and drags: the main pointer is one, and no mouse was
 * the last to press. The layout follows `touchScreen`; a mouse on a tablet still clicks as one.
 */
export const fingerInput = {
	get current() {
		return coarse && lastPointer !== 'mouse';
	}
};

/**
 * Attachment for a list or grid: a finger resting on an item, found by its `data-file-path`,
 * holds it. The gesture code loads only on touch screens.
 */
export function holdItems(onHold: (path: string) => void) {
	return (node: HTMLElement) => {
		if (!coarse) return;
		let detach: (() => void) | null = null;
		let live = true;
		void import('./longPress.js').then(({ longPress }) => {
			if (live) detach = longPress(node, onHold);
		});
		return () => {
			live = false;
			detach?.();
		};
	};
}
