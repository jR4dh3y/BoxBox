/**
 * How a picture sits in its room: fitted, as it opens, or zoomed about a point and moved by
 * dragging, as the desktop app's Quick Look does. Scales are of the picture's own pixels, so
 * 1 is 100 %.
 */

/** The closest a picture zooms in, 1600 %. */
export const MAX_SCALE = 16;
/** A button or key zooms by this. */
export const STEP = 1.25;

export interface Size {
	width: number;
	height: number;
}

export interface Rect extends Size {
	x: number;
	y: number;
}

export interface Point {
	x: number;
	y: number;
}

/** `fitted` while it follows the room; `zoomed` at a scale, offset from the room's centre. */
export type Zoom = { kind: 'fitted' } | { kind: 'zoomed'; scale: number; offset: Point };

export const FITTED: Zoom = { kind: 'fitted' };

/** The scale that fits `natural` in `room`; smaller pictures keep their size. */
export function fittedScale(natural: Size, room: Size): number {
	return Math.min(
		room.width / Math.max(1, natural.width),
		room.height / Math.max(1, natural.height),
		1
	);
}

export function scaleOf(zoom: Zoom, natural: Size, room: Size): number {
	return zoom.kind === 'zoomed' ? zoom.scale : fittedScale(natural, room);
}

function offsetOf(zoom: Zoom): Point {
	return zoom.kind === 'zoomed' ? zoom.offset : { x: 0, y: 0 };
}

/** Whether the picture is larger than its room, so a drag moves it. */
export function pans(zoom: Zoom, natural: Size, room: Size): boolean {
	const scale = scaleOf(zoom, natural, room);
	return natural.width * scale > room.width + 0.5 || natural.height * scale > room.height + 0.5;
}

/** Where the picture is drawn, in the room's coordinates. */
export function placement(zoom: Zoom, natural: Size, room: Rect): Rect {
	const scale = scaleOf(zoom, natural, room);
	const offset = offsetOf(zoom);
	const width = natural.width * scale;
	const height = natural.height * scale;
	return {
		x: room.x + room.width / 2 + offset.x - width / 2,
		y: room.y + room.height / 2 + offset.y - height / 2,
		width,
		height
	};
}

function clamped(scale: number, offset: Point, natural: Size, room: Size): Zoom {
	const spare = (length: number, space: number) => Math.max(0, (length * scale - space) / 2);
	const x = spare(natural.width, room.width);
	const y = spare(natural.height, room.height);
	return {
		kind: 'zoomed',
		scale,
		offset: { x: Math.min(x, Math.max(-x, offset.x)), y: Math.min(y, Math.max(-y, offset.y)) }
	};
}

/** Zooms to `scale`, keeping the point under `anchor` where it is. */
export function zoomTo(zoom: Zoom, scale: number, anchor: Point, natural: Size, room: Rect): Zoom {
	const fit = fittedScale(natural, room);
	const from = scaleOf(zoom, natural, room);
	const to = Math.min(Math.max(scale, Math.min(fit, 1)), Math.max(MAX_SCALE, fit));
	// Back at the fitted size, it stays fitted as the room changes.
	if (Math.abs(to - fit) <= fit * 0.01) return FITTED;
	const offset = offsetOf(zoom);
	const ax = anchor.x - (room.x + room.width / 2);
	const ay = anchor.y - (room.y + room.height / 2);
	const ratio = to / from;
	return clamped(
		to,
		{ x: ax - (ax - offset.x) * ratio, y: ay - (ay - offset.y) * ratio },
		natural,
		room
	);
}

export function zoomBy(zoom: Zoom, factor: number, anchor: Point, natural: Size, room: Rect): Zoom {
	return zoomTo(zoom, scaleOf(zoom, natural, room) * factor, anchor, natural, room);
}

/** Moves the picture by a drag or a two-finger swipe, never past its edges. */
export function pan(zoom: Zoom, delta: Point, natural: Size, room: Size): Zoom {
	if (zoom.kind === 'fitted') return zoom;
	const offset = { x: zoom.offset.x + delta.x, y: zoom.offset.y + delta.y };
	return clamped(zoom.scale, offset, natural, room);
}

/** Double click: from fitted to 100 % (twice the fitted size for a small picture), and back. */
export function toggle(zoom: Zoom, anchor: Point, natural: Size, room: Rect): Zoom {
	if (zoom.kind === 'zoomed') return FITTED;
	const fit = fittedScale(natural, room);
	return zoomTo(zoom, fit < 0.99 ? 1 : fit * 2, anchor, natural, room);
}

/** The same zoom on the picture turned a quarter: the part shown stays in the middle. */
export function turned(zoom: Zoom, clockwise: boolean): Zoom {
	if (zoom.kind === 'fitted') return zoom;
	const { x, y } = zoom.offset;
	return { ...zoom, offset: clockwise ? { x: -y, y: x } : { x: y, y: -x } };
}

/** Keeps the picture inside a room that changed size. */
export function follow(zoom: Zoom, natural: Size, room: Size): Zoom {
	return zoom.kind === 'zoomed' ? clamped(zoom.scale, zoom.offset, natural, room) : zoom;
}

/** The wheel's zoom: a notch is a step, and a touchpad's pixels zoom smoothly. */
export function wheelFactor(deltaY: number, deltaMode: number): number {
	return deltaMode === 0 ? Math.exp(-deltaY / 240) : Math.pow(1.2, -deltaY);
}
