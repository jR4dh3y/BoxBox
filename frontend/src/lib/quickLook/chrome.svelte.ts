/** The controls fade away after the pointer and keys rest this long. */
const IDLE_MS = 2500;

/** Whether Quick Look's band shows: on any activity, until it rests, and while it is hovered or focused. */
export class QuickLookChrome {
	shown = $state(true);
	private hovered = false;
	private focused = false;
	private timer: ReturnType<typeof setTimeout> | undefined;

	constructor() {
		this.arm();
	}

	activity(): void {
		this.shown = true;
		this.arm();
	}

	hover(hovered: boolean): void {
		this.hovered = hovered;
		this.activity();
	}

	focus(focused: boolean): void {
		this.focused = focused;
		this.activity();
	}

	dispose(): void {
		clearTimeout(this.timer);
	}

	private arm(): void {
		clearTimeout(this.timer);
		this.timer = setTimeout(() => {
			if (this.hovered || this.focused) this.arm();
			else this.shown = false;
		}, IDLE_MS);
	}
}
