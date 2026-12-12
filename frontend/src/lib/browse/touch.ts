/**
 * Touch screens select as phone file managers do: a tap opens an item, a long press starts
 * selecting, and while anything is selected a tap picks or unpicks.
 */
import { MediaQuery } from 'svelte/reactivity';

/** The main pointer is a finger. A mouse plugged into a tablet does not change it. */
export const touchScreen = new MediaQuery('(pointer: coarse)', false);

const HOLD_MS = 500;
/** A finger that moves further than this is scrolling, not holding. */
const SLOP_PX = 10;

/**
 * Swallows the click a lifted finger sends after a hold. It is caught on the window, since the
 * hold may have moved the page and put another item under the finger.
 */
function swallowNextClick() {
	const swallow = (event: MouseEvent) => {
		event.preventDefault();
		event.stopImmediatePropagation();
		done();
	};
	const done = () => {
		clearTimeout(timer);
		window.removeEventListener('click', swallow, { capture: true });
		window.removeEventListener('pointerdown', done, { capture: true });
	};
	// A click comes right after the finger lifts, or not at all.
	const timer = setTimeout(done, 1000);
	window.addEventListener('click', swallow, { capture: true });
	window.addEventListener('pointerdown', done, { capture: true });
}

/**
 * Svelte action: `onHold` runs once a finger rests on `node`. The click that follows the
 * release is swallowed, and so is the `contextmenu` Android sends for the same press.
 */
export function longPress(node: HTMLElement, onHold: () => void) {
	let hold = onHold;
	let press: { id: number; x: number; y: number; timer: ReturnType<typeof setTimeout> } | null =
		null;
	let held = false;

	const release = () => {
		if (press) clearTimeout(press.timer);
		press = null;
	};
	const fire = () => {
		release();
		if (held) return;
		held = true;
		swallowNextClick();
		navigator.vibrate?.(10);
		hold();
	};
	const down = (event: PointerEvent) => {
		held = false;
		if (event.pointerType !== 'touch' || !event.isPrimary) return;
		release();
		press = {
			id: event.pointerId,
			x: event.clientX,
			y: event.clientY,
			timer: setTimeout(fire, HOLD_MS)
		};
	};
	const move = (event: PointerEvent) => {
		if (!press || event.pointerId !== press.id) return;
		if (Math.hypot(event.clientX - press.x, event.clientY - press.y) > SLOP_PX) release();
	};
	const contextmenu = (event: MouseEvent) => {
		// Only Android's long press arrives while a finger is down; a mouse's right-click passes.
		if (!press && !held) return;
		event.preventDefault();
		event.stopPropagation();
		fire();
	};
	node.addEventListener('pointerdown', down);
	node.addEventListener('pointermove', move);
	node.addEventListener('pointerup', release);
	node.addEventListener('pointercancel', release);
	node.addEventListener('contextmenu', contextmenu);
	return {
		update(next: () => void) {
			hold = next;
		},
		destroy() {
			release();
			node.removeEventListener('pointerdown', down);
			node.removeEventListener('pointermove', move);
			node.removeEventListener('pointerup', release);
			node.removeEventListener('pointercancel', release);
			node.removeEventListener('contextmenu', contextmenu);
		}
	};
}
