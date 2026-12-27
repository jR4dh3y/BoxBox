<script lang="ts">
	import { ArrowLeft, ArrowRight, Check, Folder } from 'lucide-svelte';
	import { listMyAccess, type AccountMe } from '#lib/api/people.js';
	import { startingPoint, welcomeStepsForRole } from '#lib/onboarding/startingPoint.svelte.js';
	import { WelcomeInvites } from '#lib/onboarding/invites.svelte.js';
	import WelcomeStorageStep from './WelcomeStorageStep.svelte';
	import WelcomePeopleStep from './WelcomePeopleStep.svelte';
	import WelcomeDesktopStep from './WelcomeDesktopStep.svelte';
	import ProfileCover from './ProfileCover.svelte';

	let { me, fromSetup }: { me: AccountMe; fromSetup: boolean } = $props();
	const owner = $derived(me.role === 'owner');
	const steps = $derived(welcomeStepsForRole(owner));
	const offset = $derived(owner && fromSetup ? 1 : 0);
	const total = $derived(steps.length + offset);
	const invitations = new WelcomeInvites();
	let index = $state(0);
	let backward = $state(false);
	const step = $derived(steps[index]);
	const access = $derived(!owner ? listMyAccess() : null);

	function move(delta: number) {
		backward = delta < 0;
		index += delta;
	}

	function focusHeading(section: HTMLElement) {
		section.querySelector('h1')?.focus({ preventScroll: true });
	}
</script>

<main class="welcome-card">
	<div
		class="welcome-progress"
		role="progressbar"
		aria-label="Setup"
		aria-valuenow={index + offset + 1}
		aria-valuemin="0"
		aria-valuemax={total}
	>
		{#each Array(total).keys() as i (i)}
			<span class:active={i <= index + offset} class:current={i === index + offset && !backward}
			></span>
		{/each}
	</div>

	{#key step}
		<section class="welcome-slide" style:--direction={backward ? '-18px' : '18px'} use:focusHeading>
			{#if step === 'welcome'}
				<div class="flex flex-col items-center gap-1 text-center">
					<div class="w-full"><ProfileCover centered name={me.username} avatar={me.avatar} /></div>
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
				<WelcomePeopleStep {invitations} />
			{:else}
				<WelcomeDesktopStep />
			{/if}
		</section>
	{/key}

	<footer>
		{#if index > 0}
			<button
				type="button"
				class="welcome-back"
				disabled={invitations.busy}
				onclick={() => move(-1)}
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
				Finish <Check size={16} />
			</button>
		{:else}
			<button
				type="button"
				class="welcome-next"
				disabled={invitations.busy}
				onclick={() => move(1)}
			>
				{step === 'people' && !invitations.created.length ? 'Skip' : 'Next'}
				<ArrowRight size={16} />
			</button>
		{/if}
	</footer>
</main>
