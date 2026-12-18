import {
	FITTED,
	MAX_SCALE,
	STEP,
	follow,
	pan,
	pans,
	placement,
	scaleOf,
	toggle,
	turned,
	wheelFactor,
	zoomBy,
	zoomTo,
	type Point,
	type Rect,
	type Size,
	type Zoom
} from './zoom.js';

export type ZoomChange = 'in' | 'out' | 'fit' | 'actual';

/** A picture's zoom, turn and drag in a room; the room follows the window. */
export class PictureView {
	natural = $state<Size | null>(null);
	/** The picture did not load: missing, refused, or a format the browser cannot draw. */
	failed = $state(false);
	zoom = $state.raw<Zoom>(FITTED);
	/** Quarter turns clockwise, for viewing; the file is unchanged. */
	quarters = $state(0);
	private dragFrom: Point | null = null;
	dragging = $state(false);
	private readonly room: () => Rect;

	constructor(room: () => Rect) {
		this.room = room;
	}

	/** The picture's size as it is turned now. */
	get shown(): Size | null {
		const natural = this.natural;
		if (!natural) return null;
		return this.quarters % 2 === 0 ? natural : { width: natural.height, height: natural.width };
	}

	get rect(): Rect | null {
		const shown = this.shown;
		return shown ? placement(this.zoom, shown, this.room()) : null;
	}

	get scale(): number {
		const shown = this.shown;
		return shown ? scaleOf(this.zoom, shown, this.room()) : 1;
	}

	get fitted(): boolean {
		return this.zoom.kind === 'fitted';
	}

	get canZoomIn(): boolean {
		return this.scale < MAX_SCALE;
	}

	get pannable(): boolean {
		const shown = this.shown;
		return shown ? pans(this.zoom, shown, this.room()) : false;
	}

	loaded(width: number, height: number): void {
		this.natural = { width, height };
	}

	/** The room changed size: a zoomed picture stays inside it. */
	follow(): void {
		const shown = this.shown;
		if (shown) this.zoom = follow(this.zoom, shown, this.room());
	}

	/**
	 * The wheel zooms about the pointer. Browsers report mice and touchpads alike in pixels, so
	 * unlike the desktop app a touchpad swipe zooms too; a drag moves a zoomed picture.
	 */
	wheel(event: WheelEvent): void {
		const shown = this.shown;
		if (!shown) return;
		const factor = wheelFactor(event.deltaY, event.deltaMode);
		const anchor = { x: event.clientX, y: event.clientY };
		this.zoom = zoomBy(this.zoom, factor, anchor, shown, this.room());
	}

	change(change: ZoomChange): void {
		const shown = this.shown;
		if (!shown) return;
		const room = this.room();
		const center = { x: room.x + room.width / 2, y: room.y + room.height / 2 };
		switch (change) {
			case 'in':
				this.zoom = zoomBy(this.zoom, STEP, center, shown, room);
				break;
			case 'out':
				this.zoom = zoomBy(this.zoom, 1 / STEP, center, shown, room);
				break;
			case 'fit':
				this.zoom = FITTED;
				break;
			case 'actual':
				this.zoom = zoomTo(this.zoom, 1, center, shown, room);
				break;
		}
	}

	rotate(clockwise: boolean): void {
		this.quarters += clockwise ? 1 : -1;
		this.zoom = turned(this.zoom, clockwise);
		this.follow();
	}

	/** A double click zooms in at the pointer or back; a press on a zoomed picture starts a drag. */
	press(event: MouseEvent): void {
		const shown = this.shown;
		if (!shown) return;
		if (event.detail === 2) {
			this.zoom = toggle(this.zoom, { x: event.clientX, y: event.clientY }, shown, this.room());
			this.dragFrom = null;
			this.dragging = false;
		} else this.grab(event);
	}

	/** A press on a zoomed picture starts a drag; touch and pens start one here, before any click. */
	grab(event: MouseEvent): void {
		if (!this.shown || !this.pannable) return;
		this.dragFrom = { x: event.clientX, y: event.clientY };
		this.dragging = true;
	}

	move(event: PointerEvent): void {
		const shown = this.shown;
		if (!this.dragFrom || !shown) return;
		if ((event.buttons & 1) === 0) {
			this.release();
			return;
		}
		const delta = { x: event.clientX - this.dragFrom.x, y: event.clientY - this.dragFrom.y };
		this.zoom = pan(this.zoom, delta, shown, this.room());
		this.dragFrom = { x: event.clientX, y: event.clientY };
	}

	release(): void {
		this.dragFrom = null;
		this.dragging = false;
	}
}
