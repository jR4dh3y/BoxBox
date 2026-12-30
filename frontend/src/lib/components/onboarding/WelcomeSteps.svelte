<script lang="ts">
	import { onMount } from 'svelte';
	import { profileArtStore } from '#lib/settings/profileArt.svelte.js';
	import { ArrowLeft, ArrowRight, Folder } from 'lucide-svelte';
	import { listMyAccess, type AccountMe } from '#lib/api/people.js';
	import {
		startingPoint,
		welcomeStepsForRole,
		type WelcomeEntry
	} from '#lib/onboarding/startingPoint.svelte.js';
	import { WelcomeInvites } from '#lib/onboarding/invites.svelte.js';
	import WelcomeProgress from './WelcomeProgress.svelte';
	import WelcomeStorageStep from './WelcomeStorageStep.svelte';
	import WelcomePeopleStep from './WelcomePeopleStep.svelte';
	import WelcomeDesktopStep from './WelcomeDesktopStep.svelte';
	import ProfileCover from './ProfileCover.svelte';

	let { me, entry }: { me: AccountMe; entry: WelcomeEntry } = $props();
	const art = $derived(entry === 'automatic' ? profileArtStore.art : undefined);
	const loadingArt = $derived(entry === 'automatic' && profileArtStore.isLoading);
	onMount(() => {
		// A returning account on a new browser may already have a custom cover.
		if (entry === 'automatic') {
			void profileArtStore.load();
		}
	});
	const owner = $derived(me.role === 'owner');
	const steps = $derived(welcomeStepsForRole(owner));
	const offset = $derived(owner && entry === 'setup' ? 1 : 0);
	const total = $derived(steps.length + offset);
	const invitations = new WelcomeInvites();
	let index = $state(0);
	let section: HTMLElement;
	const step = $derived(steps[index]);
	const access = $derived(!owner ? listMyAccess() : null);

	$effect(() => {
		void step;
		section.scrollTop = 0;
		section.querySelector('h1')?.focus({ preventScroll: true });
	});
</script>

<main class="welcome-card">
	<WelcomeProgress current={index + offset + 1} {total} />
	<section bind:this={section}>
		{#if step === 'welcome'}
			<div class="flex flex-col items-center gap-1 text-center">
				<div class="w-full">
					<ProfileCover centered {art} loading={loadingArt} name={me.username} avatar={me.avatar} />
				</div>
				<h1 tabindex="-1" class="welcome-title">Welcome, {me.displayName || me.username}</h1>
			</div>
			{#await access then result}
				{#if result?.entries.length}
					<ul class="m-0 max-h-64 list-none divide-y divide-border-secondary overflow-auto p-0">
						{#each result.entries as entry (`${entry.source}:${entry.path}`)}
							<li class="flex items-center gap-2 py-3 text-[13px]">
								<Folder size={16} class="shrink-0 text-text-secondary" />
								<span class="flex-1 truncate">{entry.path}</span>
								<span class="text-xs text-text-muted">
									{entry.level === 'edit' ? 'Can edit' : 'View only'}
								</span>
							</li>
						{/each}
					</ul>
				{/if}
			{:catch}
				<p role="alert" class="text-sm text-danger">Couldn’t load your folders.</p>
			{/await}
		{:else if step === 'storage'}
			<WelcomeStorageStep />
		{:else if step === 'people'}
			<WelcomePeopleStep {invitations} username={me.username} photo={art?.photo} />
		{:else}
			<WelcomeDesktopStep />
		{/if}
	</section>

	<footer>
		{#if index > 0}
			<button
				type="button"
				class="welcome-back"
				disabled={invitations.busy}
				onclick={() => index--}
			>
				<ArrowLeft size={16} /> Back
			</button>
		{:else}
			<button type="button" class="welcome-back" onclick={() => startingPoint.dismiss(me.username)}>
				Skip setup
			</button>
		{/if}
		{#if step === 'desktop'}
			<button type="button" class="welcome-next" onclick={() => startingPoint.dismiss(me.username)}>
				Continue in browser
			</button>
		{:else}
			<button
				type="button"
				class="welcome-next"
				disabled={invitations.busy}
				onclick={() => index++}
			>
				{step === 'people' && !invitations.created.length ? 'Skip' : 'Next'}
				<ArrowRight size={16} />
			</button>
		{/if}
	</footer>
</main>
