<script lang="ts">
	let {
		label,
		value,
		fill,
		onchange,
		onwheel
	}: {
		label: string;
		/** Between 0 and 1. */
		value: number;
		fill: string;
		onchange: (share: number) => void;
		onwheel?: (event: WheelEvent) => void;
	} = $props();

	let dragging = false;

	function shareAt(event: PointerEvent): number {
		if (!(event.currentTarget instanceof HTMLElement)) return value;
		const box = event.currentTarget.getBoundingClientRect();
		return box.width > 0 ? (event.clientX - box.left) / box.width : 0;
	}

	function press(event: PointerEvent) {
		if (event.button !== 0 || !(event.currentTarget instanceof HTMLElement)) return;
		// A drag counts only when the press started on the slider.
		dragging = true;
		event.currentTarget.setPointerCapture(event.pointerId);
		onchange(shareAt(event));
	}

	function move(event: PointerEvent) {
		if (dragging) onchange(shareAt(event));
	}

	function key(event: KeyboardEvent) {
		// The ARIA slider keys; Up and Down would otherwise reach Quick Look and switch files.
		const step =
			event.key === 'ArrowRight' || event.key === 'ArrowUp'
				? 0.05
				: event.key === 'ArrowLeft' || event.key === 'ArrowDown'
					? -0.05
					: 0;
		if (step === 0) return;
		event.preventDefault();
		event.stopPropagation();
		onchange(value + step);
	}
</script>

<div
	role="slider"
	tabindex="0"
	aria-label={label}
	aria-valuemin={0}
	aria-valuemax={100}
	aria-valuenow={Math.round(value * 100)}
	class="relative flex h-5 w-full cursor-pointer touch-none items-center rounded-sm"
	onpointerdown={press}
	onpointermove={move}
	onpointerup={() => (dragging = false)}
	onpointercancel={() => (dragging = false)}
	onkeydown={key}
	onwheel={(event) => {
		if (!onwheel) return;
		event.preventDefault();
		event.stopPropagation();
		onwheel(event);
	}}
>
	<div class="relative h-1 w-full overflow-hidden rounded-full bg-white/25">
		<div
			class="absolute inset-y-0 left-0"
			style:width="{value * 100}%"
			style:background={fill}
		></div>
	</div>
	<div
		class="absolute top-1/2 h-3.5 w-1 -translate-x-1/2 -translate-y-1/2 rounded-sm bg-white shadow-md"
		style:left="{value * 100}%"
	></div>
</div>
