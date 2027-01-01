<script lang="ts">
	interface Option {
		value: string;
		label: string;
	}

	interface Props {
		value?: string;
		options: Option[];
		disabled?: boolean;
		id?: string;
		name?: string;
		label?: string;
		swatch?: string;
		onchange?: (value: string) => void;
	}

	let {
		value = $bindable(''),
		options,
		disabled = false,
		id,
		name,
		label,
		swatch,
		onchange
	}: Props = $props();

	function handleChange(event: Event & { currentTarget: HTMLSelectElement }) {
		value = event.currentTarget.value;
		onchange?.(value);
	}
</script>

<div class="relative w-full">
	{#if swatch}
		<span
			class="pointer-events-none absolute top-1/2 left-3 z-10 h-3 w-3 -translate-y-1/2 rounded-full"
			style:background-color={swatch}
			aria-hidden="true"
		></span>
	{/if}
	<select
		{value}
		{disabled}
		{id}
		{name}
		aria-label={label}
		onchange={handleChange}
		data-swatch={!!swatch}
		class="h-9 w-full text-[13px]"
	>
		{#each options as option (option.value)}
			<option value={option.value}>{option.label}</option>
		{/each}
	</select>
</div>
