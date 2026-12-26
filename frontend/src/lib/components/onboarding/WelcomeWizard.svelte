<script lang="ts">
	/**
	 * Full-screen Welcome & Setup wizard for first-run onboarding and "+ -> Add location".
	 * Replaces the old Drives-page starting-point card with a focused multi-step flow.
	 */
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { Folder, HardDrive, Sparkles } from 'lucide-svelte';
	import PicoLogo from '#lib/components/PicoLogo.svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import { accountStore } from '#lib/stores/account.svelte.js';
	import { listMyAccess, type EffectiveAccessEntry } from '#lib/api/people.js';
	import {
		startingPoint,
		welcomeStepsForRole,
		type WelcomeStep
	} from '#lib/onboarding/startingPoint.svelte.js';
	import WelcomeStorageStep from './WelcomeStorageStep.svelte';
	import WelcomePeopleStep from './WelcomePeopleStep.svelte';
	import WelcomeDesktopStep from './WelcomeDesktopStep.svelte';

	let {
		fromSetup = false,
		addMode = false
	}: {
		fromSetup?: boolean;
		addMode?: boolean;
	} = $props();

	const me = $derived(accountStore.me);
	const isOwner = $derived(accountStore.isOwner);
	const steps = $derived<WelcomeStep[]>(welcomeStepsForRole(isOwner, fromSetup, addMode));

	let stepIndex = $state(0);
	const safeIndex = $derived(Math.min(stepIndex, Math.max(0, steps.length - 1)));
	const currentStep = $derived<WelcomeStep>(steps[safeIndex] ?? 'desktop');
	const isLastStep = $derived(safeIndex >= steps.length - 1);

	// For invited members, show the folders they were granted on the Welcome step.
	let memberAccess = $state<EffectiveAccessEntry[] | null>(null);
	$effect(() => {
		if (me && !isOwner && currentStep === 'welcome' && memberAccess === null) {
			void listMyAccess().then(
				(res) => (memberAccess = res.entries),
				() => (memberAccess = [])
			);
		}
	});

	async function finish() {
		startingPoint.dismiss();
		await goto(resolve('browse'), { replaceState: true });
	}

	function goNext() {
		if (isLastStep) {
			void finish();
			return;
		}
		stepIndex = Math.min(steps.length - 1, safeIndex + 1);
	}

	function goBack() {
		if (safeIndex > 0) {
			stepIndex = safeIndex - 1;
		} else if (addMode) {
			void finish();
		}
	}

	function stepName(step: WelcomeStep): string {
		switch (step) {
			case 'welcome':
				return 'Welcome';
			case 'storage':
				return 'Storage';
			case 'people':
				return 'People';
			case 'desktop':
				return 'Desktop app';
		}
	}

	// Account setup on setup.html counted as step 1 of 4 for fresh owners.
	const displayTotal = $derived(fromSetup && isOwner ? steps.length + 1 : steps.length);
	const displayStep = $derived(fromSetup && isOwner ? safeIndex + 2 : safeIndex + 1);
	const stepDots = $derived(Array.from({ length: displayTotal }, (_v, idx) => idx));
</script>

<div class="flex min-h-dvh items-center justify-center bg-surface-primary px-4 py-8">
	<main
		class="flex w-full max-w-lg flex-col gap-6 rounded-xl border border-border-primary bg-surface-secondary p-6 shadow-xl sm:p-7"
	>
		{#if !me}
			<div class="flex justify-center py-12"><Spinner /></div>
		{:else}
			<header class="flex flex-col gap-3">
				<div class="flex items-center justify-between gap-3">
					<div class="flex items-center gap-2.5">
						<PicoLogo size="sm" />
						<span class="text-xs font-medium text-text-secondary">
							{me.serverName || 'BoxBox'}
						</span>
					</div>
					{#if steps.length > 1}
						<span class="text-xs text-text-muted">
							Step {displayStep} of {displayTotal} · {stepName(currentStep)}
						</span>
					{/if}
				</div>

				{#if displayTotal > 1}
					<div class="flex gap-1.5" aria-hidden="true">
						{#each stepDots as idx (idx)}
							<span
								class="h-1 flex-1 rounded-full transition-colors {idx < displayStep
									? 'bg-accent-solid'
									: 'bg-border-primary'}"
							></span>
						{/each}
					</div>
				{/if}
			</header>

			<section class="min-h-40">
				{#if currentStep === 'welcome'}
					<div class="flex flex-col gap-4">
						<div>
							<h1 class="m-0 text-xl font-semibold text-text-primary">
								Welcome to BoxBox{me.displayName ? `, ${me.displayName}` : ''}
							</h1>
							<p class="mt-1.5 mb-0 text-[13px] text-text-secondary">
								{#if isOwner}
									Check your server storage, invite people if needed, or grab the desktop app.
								{:else}
									Your account is ready on {me.serverName || 'this server'}.
								{/if}
							</p>
						</div>

						{#if isOwner}
							<ul
								class="m-0 list-none space-y-2 rounded-lg border border-border-secondary bg-surface-primary p-3.5 text-[13px] text-text-secondary"
							>
								<li class="flex items-center gap-2.5">
									<HardDrive size={15} class="shrink-0 text-text-muted" />
									<span>Confirm or add server storage folders</span>
								</li>
								<li class="flex items-center gap-2.5">
									<Sparkles size={15} class="shrink-0 text-text-muted" />
									<span>Optionally invite people and grab the desktop app</span>
								</li>
							</ul>
						{:else if memberAccess && memberAccess.length > 0}
							<div class="rounded-lg border border-border-secondary bg-surface-primary p-3">
								<div class="mb-2 text-xs font-medium text-text-secondary">Your folders</div>
								<ul class="m-0 list-none space-y-1.5 p-0 text-xs">
									{#each memberAccess.slice(0, 6) as entry (entry.path)}
										<li class="flex items-center justify-between gap-2 text-text-primary">
											<span class="flex min-w-0 items-center gap-1.5">
												<Folder size={13} class="shrink-0 text-text-secondary" />
												<span class="truncate">{entry.path}</span>
											</span>
											<span class="shrink-0 text-text-muted">
												{entry.level === 'edit' ? 'Can edit' : 'View only'}
											</span>
										</li>
									{/each}
								</ul>
							</div>
						{/if}
					</div>
				{:else if currentStep === 'storage'}
					<WelcomeStorageStep />
				{:else if currentStep === 'people'}
					<WelcomePeopleStep />
				{:else}
					<WelcomeDesktopStep />
				{/if}
			</section>

			<footer class="flex items-center justify-between gap-3 border-t border-border-secondary pt-4">
				<div>
					{#if safeIndex > 0}
						<Button variant="secondary" onclick={goBack}>Back</Button>
					{:else}
						<Button variant="ghost" size="sm" onclick={finish}>
							{addMode ? 'Back to files' : 'Skip setup'}
						</Button>
					{/if}
				</div>
				<div class="flex items-center gap-2">
					{#if !isLastStep && safeIndex > 0 && !addMode}
						<Button variant="ghost" size="sm" onclick={finish}>Skip</Button>
					{/if}
					<Button onclick={goNext}>
						{#if isLastStep}
							{addMode ? 'Done' : 'Open BoxBox'}
						{:else}
							Next
						{/if}
					</Button>
				</div>
			</footer>
		{/if}
	</main>
</div>
