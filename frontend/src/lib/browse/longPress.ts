/** The long press that starts touch selection. Loaded only on touch screens. */

const HOLD_MS = 500;
/** A finger that moves further than this is scrolling, not holding. */
const SLOP_PX = 10;

/**
 * Swallows the click a lifted finger sends after a hold. It is caught on `target`, the window,
 * since the hold may have moved the page and put another item under the finger. The finger may
 * rest for any time, so the wait for that click starts when it lifts.
 */
export function swallowNextClick(target: EventTarget) {
	let timer: ReturnType<typeof setTimeout> | undefined;
	const swallow = (event: Event) => {
		event.preventDefault();
		event.stopImmediatePropagation();
		done();
	};
	// A click comes right after the finger lifts, or not at all.
	const lifted = () => {
		clearTimeout(timer);
		timer = setTimeout(done, 1000);
	};
	const listeners: [string, (event: Event) => void][] = [
		['click', swallow],
		['pointerup', lifted],
		['pointercancel', lifted],
		// A new touch, or a key's click, is not the lifted finger's.
		['pointerdown', done],
		['keydown', done]
	];
	function done() {
		clearTimeout(timer);
		for (const [type, listener] of listeners)
			target.removeEventListener(type, listener, { capture: true });
	}
	for (const [type, listener] of listeners)
		target.addEventListener(type, listener, { capture: true });
}

/**
 * `onHold` gets the path of the item, under `container`, that a finger rests on. Android's
 * `contextmenu` for the same press is caught before the item's own handler sees it.
 */
export function longPress(container: HTMLElement, onHold: (path: string) => void): () => void {
	let press: {
		id: number;
		x: number;
		y: number;
		path: string;
		timer: ReturnType<typeof setTimeout>;
	} | null = null;
	let held = false;

	const release = () => {
		if (press) clearTimeout(press.timer);
		press = null;
	};
	const fire = () => {
		const path = press?.path;
		release();
		if (held || path === undefined) return;
		held = true;
		swallowNextClick(window);
		navigator.vibrate?.(10);
		onHold(path);
	};
	const down = (event: PointerEvent) => {
		held = false;
		release();
		if (event.pointerType !== 'touch' || !event.isPrimary) return;
		const target = event.target instanceof Element ? event.target : null;
		const item = target?.closest('[data-file-path]');
		const path = item?.getAttribute('data-file-path');
		// A finger on ⋯ or in a rename field is using that control, not holding the item.
		if (!path || target?.closest('button, input, textarea')) return;
		press = {
			id: event.pointerId,
			x: event.clientX,
			y: event.clientY,
			path,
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

	const options = { capture: true };
	container.addEventListener('pointerdown', down, options);
	container.addEventListener('pointermove', move, options);
	container.addEventListener('pointerup', release, options);
	container.addEventListener('pointercancel', release, options);
	container.addEventListener('contextmenu', contextmenu, options);
	return () => {
		release();
		container.removeEventListener('pointerdown', down, options);
		container.removeEventListener('pointermove', move, options);
		container.removeEventListener('pointerup', release, options);
		container.removeEventListener('pointercancel', release, options);
		container.removeEventListener('contextmenu', contextmenu, options);
	};
}
