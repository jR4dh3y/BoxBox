/**
 * Lazy wrapper around RubberBand so initial /browse loads skip band geometry code
 * until the user actually presses inside the file viewport.
 */
import type { Action } from 'svelte/action';
import type { BandRect, RubberBand, RubberBandHost } from './rubberBand.svelte.js';

export class LazyRubberBand {
	private inner = $state.raw<RubberBand | null>(null);
	private loading: Promise<RubberBand> | null = null;
	private readonly host: () => RubberBandHost;

	constructor(host: () => RubberBandHost) {
		this.host = host;
	}

	get rect(): BandRect | null {
		return this.inner?.rect ?? null;
	}

	attach: Action<HTMLElement, string> = (viewport, viewKey) => {
		let currentKey = viewKey;
		let innerAction: ReturnType<Action<HTMLElement, string>> | undefined;
		let alive = true;

		const mountInner = (band: RubberBand) => {
			if (!alive || innerAction) return;
			innerAction = band.attach(viewport, currentKey);
		};

		const onPointerDown = (event: PointerEvent) => {
			if (this.inner) return;
			if (event.button !== 0 || event.pointerType === 'touch') return;
			const target = event.target instanceof Element ? event.target : null;
			if (target?.closest('[data-file-row], [data-file-item], [data-file-header], input, button'))
				return;
			let released = false;
			const onUp = () => (released = true);
			window.addEventListener('pointerup', onUp, { once: true });
			window.addEventListener('pointercancel', onUp, { once: true });
			this.loading ??= import('./rubberBand.svelte.js').then(({ RubberBand: Ctor }) => {
				const band = new Ctor(this.host);
				this.inner = band;
				return band;
			});
			void this.loading.then((band) => {
				window.removeEventListener('pointerup', onUp);
				window.removeEventListener('pointercancel', onUp);
				mountInner(band);
				if (alive && !released) band.press(event, viewport);
			});
		};

		viewport.addEventListener('pointerdown', onPointerDown);
		return {
			update: (nextViewKey) => {
				currentKey = nextViewKey;
				innerAction?.update?.(nextViewKey);
			},
			destroy: () => {
				alive = false;
				viewport.removeEventListener('pointerdown', onPointerDown);
				innerAction?.destroy?.();
			}
		};
	};
}
