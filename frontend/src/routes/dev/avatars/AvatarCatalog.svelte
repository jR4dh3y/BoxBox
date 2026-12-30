<script lang="ts">
	import PersonAvatar from '#lib/components/onboarding/PersonAvatar.svelte';
	import ChoiceStrip from '#lib/components/ui/ChoiceStrip.svelte';
	import { Select, Toggle } from '#lib/components/ui/index.js';
	import { avatarGroups, avatarPresets, type AvatarGroup } from '#lib/onboarding/avatar.js';

	type Filter = AvatarGroup | 'all';
	const filters: { value: Filter; label: string }[] = [
		{ value: 'all', label: `All (${avatarPresets.length})` },
		...avatarGroups.map(({ id, label }) => ({ value: id, label }))
	];
	const sizes = [36, 56, 84, 120].map((value) => ({ value, label: String(value) }));

	let filter = $state<Filter>('all');
	let selected = $state(avatarPresets[0]);
	let size = $state(56);
	let light = $state(false);
	let peek = $state(false);
	const visible = $derived(
		avatarPresets.filter((face) => filter === 'all' || filter === face.group)
	);

	function chooseGroup(group: Filter) {
		filter = group;
		if (group !== 'all' && selected.group !== group) selected = visible[0];
	}
</script>

<svelte:head><title>Avatars · BoxBox</title></svelte:head>

<main
	class="mx-auto max-w-6xl px-4 py-5 text-text-primary sm:px-8 sm:py-8"
	data-avatar-peek={peek}
	class:light
>
	<header class="mb-5 flex flex-wrap items-center justify-between gap-x-5 gap-y-2">
		<h1 class="text-2xl font-semibold tracking-tight">Avatars</h1>
		<div class="flex flex-wrap gap-x-5">
			<Toggle label="Password focus" bind:checked={peek} />
			<Toggle label="Light cards" bind:checked={light} />
		</div>
	</header>

	<div class="top-0 z-10 rounded-3xl bg-surface-primary [@media(min-height:580px)]:sticky">
		<section
			class="preview flex items-center justify-between gap-3 rounded-3xl px-4 py-3 max-sm:flex-col sm:px-8 sm:py-5"
			style:--tint={selected.dark}
			aria-label="Selected avatar"
			aria-live="polite"
		>
			<div class="flex items-center gap-4 sm:gap-7">
				<div class="spotlight">
					<PersonAvatar name={selected.label} avatar={selected.id} size={148} />
				</div>
				<div>
					<h2 class="text-xl font-semibold tracking-tight sm:text-3xl">{selected.label}</h2>
					<code class="text-sm opacity-70 select-text">{selected.id}</code>
					<ul class="mt-3 flex gap-1.5" aria-label="Palette">
						{#each [selected.light, selected.dark, selected.shade] as color (color)}
							<li
								class="size-6 rounded-full ring-1 ring-black/10 ring-inset sm:size-8"
								style:background-color={color}
								title={color}
							>
								<span class="sr-only">{color}</span>
							</li>
						{/each}
					</ul>
				</div>
			</div>
			<div
				class="sample flex w-full max-w-72 items-center gap-3 rounded-2xl px-4 py-2 sm:py-3"
				role="group"
				aria-label="Invite row"
			>
				<PersonAvatar name="Alex" avatar={selected.id} />
				<span class="flex-1 text-sm font-semibold">Alex</span>
				<span class="text-[13px] opacity-70">Member</span>
			</div>
		</section>
	</div>

	<div class="my-5 flex flex-wrap items-center justify-between gap-3">
		<div class="min-w-32 flex-1 min-[690px]:hidden">
			<Select
				label="Categories"
				options={filters}
				value={filter}
				onchange={(value) => {
					const option = filters.find((item) => item.value === value);
					if (option) chooseGroup(option.value);
				}}
			/>
		</div>
		<div class="hidden w-[618px] rounded-full bg-surface-secondary p-1 min-[690px]:block">
			<ChoiceStrip
				label="Categories"
				tabs
				options={filters}
				value={filter}
				onchange={chooseGroup}
			/>
		</div>
		<div class="w-44 rounded-full bg-surface-secondary p-1 sm:w-56">
			<ChoiceStrip
				label="Avatar size in pixels"
				options={sizes}
				value={size}
				onchange={(value) => (size = value)}
			/>
		</div>
	</div>
	<ul
		class="grid gap-2 sm:gap-3"
		style:grid-template-columns="repeat(auto-fill,minmax({Math.max(96, size + 24)}px,1fr))"
		aria-label="Avatar presets"
	>
		{#each visible as face (face.id)}
			<li>
				<button
					type="button"
					class="preview flex w-full cursor-pointer scroll-mt-56 flex-col items-center gap-2 rounded-2xl py-3 text-[13px] font-medium outline-offset-2 hover:ring-1 hover:ring-text-muted aria-pressed:ring-2 aria-pressed:ring-accent"
					aria-pressed={selected.id === face.id}
					onclick={() => (selected = face)}
				>
					<PersonAvatar name={face.label} avatar={face.id} {size} />
					{face.label}
				</button>
			</li>
		{/each}
	</ul>
</main>

<style>
	.preview {
		background-color: var(--color-surface-secondary);
	}
	.light .preview {
		background-color: #fff;
		color: #191c21;
	}
	section.preview {
		background-image: radial-gradient(
			ellipse 360px 210px at 10% 90%,
			color-mix(in srgb, var(--tint) 26%, transparent),
			transparent
		);
	}
	.sample {
		background: var(--color-surface-primary);
	}
	.light .sample {
		background: #f4f5f7;
	}
	@media (max-width: 639px) {
		.spotlight :global(svg) {
			width: 104px;
			height: 104px;
		}
	}
</style>
