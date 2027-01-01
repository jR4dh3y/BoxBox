/** Replays a brief horizontal shake on a control without unmounting or disturbing focus. */
export function shakeElement(el: HTMLElement | null | undefined): void {
	if (!el || typeof window === 'undefined') return;
	if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
	el.animate(
		[
			{ transform: 'translate3d(0, 0, 0)' },
			{ transform: 'translate3d(-6px, 0, 0)', offset: 0.18 },
			{ transform: 'translate3d(6px, 0, 0)', offset: 0.36 },
			{ transform: 'translate3d(-4px, 0, 0)', offset: 0.54 },
			{ transform: 'translate3d(4px, 0, 0)', offset: 0.72 },
			{ transform: 'translate3d(-2px, 0, 0)', offset: 0.88 },
			{ transform: 'translate3d(0, 0, 0)' }
		],
		{ duration: 340, easing: 'ease-out' }
	);
}
