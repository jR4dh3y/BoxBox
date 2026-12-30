<script lang="ts" generics="T extends string | number">
	let {
		label,
		tabs = false,
		disabled = false,
		options,
		value,
		onchange
	}: {
		label: string;
		tabs?: boolean;
		disabled?: boolean;
		options: readonly { value: T; label: string }[];
		value: T;
		onchange: (value: T) => void;
	} = $props();
	const index = $derived(options.findIndex((option) => option.value === value));
	function navigate(event: KeyboardEvent & { currentTarget: HTMLButtonElement }) {
		if (!tabs) return;
		const count = options.length;
		let next;
		switch (event.key) {
			case 'ArrowLeft':
				next = (index + count - 1) % count;
				break;
			case 'ArrowRight':
				next = (index + 1) % count;
				break;
			case 'Home':
				next = 0;
				break;
			case 'End':
				next = count - 1;
				break;
			default:
				return;
		}
		event.preventDefault();
		event.currentTarget.parentElement?.querySelectorAll('button')[next]?.focus();
		onchange(options[next].value);
	}
</script>

<div
	class="relative isolate grid auto-cols-fr grid-flow-col gap-0 rounded-full bg-surface-primary p-1"
	role={tabs ? 'tablist' : 'group'}
	aria-label={label}
>
	<div class="pointer-events-none absolute inset-1 -z-10" aria-hidden="true">
		<div
			class="h-full rounded-full bg-surface-elevated shadow-sm motion-safe:transition-transform motion-safe:duration-200"
			style:width={100 / options.length + '%'}
			style:transform={'translateX(' + index * 100 + '%)'}
		></div>
	</div>
	{#each options as option (option.value)}
		<button
			type="button"
			{disabled}
			class="min-h-8 cursor-pointer rounded-full px-2 text-[13px] font-medium text-text-secondary transition-colors hover:text-text-primary disabled:pointer-events-none disabled:opacity-50 aria-pressed:text-text-primary aria-selected:text-text-primary"
			role={tabs ? 'tab' : undefined}
			aria-pressed={tabs ? undefined : option.value === value}
			aria-selected={tabs ? option.value === value : undefined}
			tabindex={tabs && option.value !== value ? -1 : undefined}
			onkeydown={navigate}
			onclick={() => onchange(option.value)}
		>
			{option.label}
		</button>
	{/each}
</div>
