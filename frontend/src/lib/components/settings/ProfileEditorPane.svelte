<script lang="ts">
	import { untrack } from 'svelte';
	import { Camera, ImagePlus, Smile, RotateCcw, X } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/index.js';
	import type { ProfileArt } from '#lib/api/profile.js';
	import { photoTypes } from '#lib/settings/profilePhoto.js';
	import { ProfileDraft } from '#lib/settings/profileDraft.svelte.js';
	import { patternPresets } from '#lib/settings/emojiCover.js';
	import { avatarFor } from '#lib/onboarding/avatar.js';
	import AvatarPickerGrid from '../onboarding/AvatarPickerGrid.svelte';
	import EmojiPattern from '../onboarding/EmojiPattern.svelte';
	import PatternEditor from './PatternEditor.svelte';
	import ProfileCover from '../onboarding/ProfileCover.svelte';
	import PaneHeader from './PaneHeader.svelte';

	let {
		name,
		displayName,
		avatar,
		art,
		onback,
		onsaved
	}: {
		name: string;
		displayName: string;
		avatar?: string;
		art: ProfileArt;
		onback: () => void;
		onsaved: (value: { art: ProfileArt; displayName: string; avatar: string }) => void;
	} = $props();
	const draft = new ProfileDraft(
		untrack(() => art),
		untrack(() => displayName),
		untrack(() => avatar ?? '')
	);
	const currentAvatarId = $derived(avatarFor(name, draft.avatar || undefined).id);
	let profileInput: HTMLInputElement;
	let coverInput: HTMLInputElement;
</script>

{#snippet avatarSection()}
	<div class="mb-4">
		<div class="mb-2.5 flex items-center justify-between gap-2">
			<h4 class="m-0 text-sm font-medium">Avatar</h4>
			<Button
				variant="tonal"
				size="sm"
				disabled={!!draft.busy}
				onclick={() => profileInput.click()}
			>
				<Camera size={15} />
				{draft.photo ? 'Change photo' : 'Upload photo'}
			</Button>
		</div>
		<div class="rounded-2xl bg-surface-primary p-2.5">
			<AvatarPickerGrid
				selected={draft.photo ? '' : currentAvatarId}
				size={36}
				columns="grid-cols-6 sm:grid-cols-8"
				disabled={!!draft.busy}
				onselect={(id) => draft.chooseAvatar(id)}
			/>
		</div>
	</div>
{/snippet}

<div class="@container flex min-h-full flex-col">
	<PaneHeader title="Edit profile" {onback} />
	<div class="mt-2">
		<ProfileCover
			{name}
			avatar={draft.avatar || undefined}
			art={{ photo: draft.photo, cover: draft.cover }}
		>
			{#snippet photoAction()}
				<button
					type="button"
					disabled={!!draft.busy}
					title={draft.photo ? 'Change profile photo' : 'Upload profile photo'}
					aria-label={draft.photo ? 'Change profile photo' : 'Upload profile photo'}
					class="absolute -right-1 -bottom-1 grid size-8 cursor-pointer place-items-center rounded-full bg-accent-solid text-white ring-[3px] ring-surface-secondary hover:bg-accent-solid-hover motion-safe:transition-transform motion-safe:hover:scale-105"
					onclick={() => profileInput.click()}
				>
					<Camera size={16} />
				</button>
				{#if draft.photo}
					<button
						type="button"
						disabled={!!draft.busy}
						aria-label="Remove photo"
						title="Remove photo"
						class="absolute -top-1 -right-1 grid size-6 cursor-pointer place-items-center rounded-full bg-surface-elevated text-text-primary ring-2 ring-surface-secondary hover:bg-danger"
						onclick={() => (draft.photo = '')}
					>
						<X size={14} />
					</button>
				{/if}
			{/snippet}
		</ProfileCover>
	</div>
	<input
		class="hidden"
		type="file"
		accept={photoTypes}
		aria-label="Profile photo"
		bind:this={profileInput}
		onchange={() => draft.upload('photo', profileInput)}
	/>
	<input
		class="hidden"
		type="file"
		accept={photoTypes}
		aria-label="Cover photo"
		bind:this={coverInput}
		onchange={() => draft.upload('cover', coverInput)}
	/>

	<div
		class="-mt-8 mb-4 flex min-h-9 items-center justify-end gap-1 sm:gap-2"
		role="group"
		aria-label="Cover"
	>
		{#if draft.cover.kind !== 'emoji'}
			<Button
				variant="tonal"
				size="sm"
				label="Emoji pattern"
				disabled={!!draft.busy}
				onclick={() => (draft.cover = draft.pattern)}
			>
				<Smile size={16} /> <span>Emoji <span class="@max-[450px]:hidden">pattern</span></span>
			</Button>
		{/if}
		<Button
			variant="secondary"
			size="sm"
			disabled={!!draft.busy}
			onclick={() => coverInput.click()}
			title={draft.cover.kind === 'photo' ? 'Change cover photo' : 'Upload cover photo'}
		>
			<ImagePlus size={16} />
			<span class={draft.cover.kind === 'emoji' ? '@max-[315px]:sr-only' : '@max-[450px]:sr-only'}>
				{draft.cover.kind === 'photo' ? 'Change' : 'Upload'} cover photo
			</span>
		</Button>
		{#if draft.cover.kind !== 'default'}
			<Button
				variant="ghost"
				size="icon"
				title="Reset cover"
				disabled={!!draft.busy}
				onclick={() => (draft.cover = { kind: 'default' })}
			>
				<RotateCcw size={16} /><span class="sr-only">Reset cover</span>
			</Button>
		{/if}
	</div>

	<div
		class="mb-4 flex items-center gap-3 rounded-2xl bg-surface-primary px-3.5 py-2.5 focus-within:ring-2 focus-within:ring-accent"
	>
		<label for="profile-display-name" class="shrink-0 text-xs font-medium text-text-secondary">
			Name
		</label>
		<input
			id="profile-display-name"
			type="text"
			maxlength="80"
			autocomplete="name"
			placeholder="Your name"
			bind:value={draft.displayName}
			disabled={!!draft.busy}
			class="min-w-0 flex-1 bg-transparent text-sm text-text-primary outline-none placeholder:text-text-muted"
		/>
	</div>

	{#if draft.cover.kind === 'emoji'}
		<div class="mb-4"><PatternEditor {draft} /></div>
		{@render avatarSection()}
	{:else}
		{@render avatarSection()}
		<h4 class="mb-3 text-sm font-medium">Emoji covers</h4>
		<div class="mb-4 grid grid-cols-3 gap-3" role="group" aria-label="Emoji covers">
			{#each patternPresets as preset (preset.name)}
				<button
					type="button"
					class="grid min-w-0 cursor-pointer gap-2 text-xs text-text-secondary transition-colors hover:text-text-primary"
					disabled={!!draft.busy}
					onclick={() => draft.choosePattern(preset.cover)}
				>
					<span class="block h-16 overflow-hidden rounded-xl sm:h-24">
						<EmojiPattern cover={preset.cover} thumbnail />
					</span>
					{preset.name}
				</button>
			{/each}
		</div>
	{/if}

	{#if draft.busy === 'photo' || draft.busy === 'cover'}<p
			role="status"
			class="text-xs text-text-secondary"
		>
			Preparing photo…
		</p>{/if}
	{#if draft.error}
		<p class="mt-3 text-[13px] text-danger" role="alert">{draft.error}</p>
	{/if}
	<div class="sticky bottom-0 mt-auto flex justify-end gap-2 bg-surface-secondary pt-3 pb-5">
		<Button variant="ghost" disabled={draft.busy === 'saving'} onclick={onback}>Cancel</Button>
		<Button
			disabled={!!draft.busy || draft.invalidEmoji || draft.invalidName}
			onclick={() => draft.save(onsaved)}
		>
			{draft.busy === 'saving' ? 'Saving…' : 'Save changes'}
		</Button>
	</div>
</div>
