<script lang="ts">
	import { Check } from 'lucide-svelte';

	interface Props {
		checked?: boolean;
		disabled?: boolean;
		id?: string;
		label?: string;
		showLabel?: boolean;
		onchange?: (checked: boolean) => void;
	}

	let {
		checked = $bindable(false),
		disabled = false,
		id,
		label,
		showLabel = true,
		onchange
	}: Props = $props();

	function handleChange() {
		checked = !checked;
		onchange?.(checked);
	}
</script>

<label
	class="inline-flex items-center gap-2 {disabled
		? 'cursor-not-allowed opacity-50'
		: 'cursor-pointer'}"
>
	<button
		type="button"
		role="switch"
		aria-checked={checked}
		aria-label={label || 'Toggle'}
		{disabled}
		{id}
		onclick={handleChange}
		class="group flex h-9 w-[44px] shrink-0 cursor-pointer items-center rounded-full outline-accent focus-visible:outline-2 disabled:cursor-not-allowed"
	>
		<span
			class="flex h-6 w-full items-center rounded-full ring-inset motion-safe:transition-colors {checked
				? 'bg-accent-base'
				: 'bg-white/5 ring-[1.5px] ring-text-muted/70 group-hover:ring-text-primary'}"
		>
			<span
				class="grid size-[18px] place-items-center rounded-full shadow-sm motion-safe:transition-transform motion-safe:duration-200 motion-safe:ease-[cubic-bezier(.2,.8,.25,1.25)] motion-safe:group-active:scale-110 {checked
					? 'translate-x-[23px] bg-white text-accent-solid'
					: 'translate-x-1 scale-[.78] bg-text-secondary group-hover:scale-90'}"
			>
				{#if checked}<Check size={13} strokeWidth={3.2} class="motion-safe:animate-pop-in" />{/if}
			</span>
		</span>
	</button>
	{#if label && showLabel}
		<span class="text-sm text-text-primary">{label}</span>
	{/if}
</label>
