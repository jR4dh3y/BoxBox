<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { Folder, ArrowRight } from 'lucide-svelte';
	import { Spinner } from '#lib/components/ui/index.js';
	import { inspectInvite, redeemInvite, type InvitePreview } from '#lib/api/people.js';
	import { authStore } from '#lib/stores/auth.svelte.js';
	import { accountStore } from '#lib/stores/account.svelte.js';
	import ProfileCover from './onboarding/ProfileCover.svelte';
	import PersonAvatar from './onboarding/PersonAvatar.svelte';
	import { avatarFor, avatarPresets } from '#lib/onboarding/avatar.js';

	let { token }: { token: string } = $props();

	let view = $state<
		| { kind: 'loading' }
		| { kind: 'error'; message: string }
		| { kind: 'ready'; preview: InvitePreview }
	>({ kind: 'loading' });

	let username = $state('');
	let password = $state('');
	let confirm = $state('');
	let displayName = $state('');
	let avatar = $state('');
	let submitting = $state(false);
	let submitError = $state<string | null>(null);

	onMount(() => {
		void loadInvite();
	});

	async function loadInvite() {
		view = { kind: 'loading' };
		try {
			const preview = await inspectInvite(token);
			view = { kind: 'ready', preview };
			displayName = preview.displayName === preview.username ? '' : (preview.displayName ?? '');
			avatar = avatarFor(preview.username || displayName).id;
			username = preview.username ?? displayName.trim().toLowerCase().replace(/\s+/g, '.');
		} catch (err) {
			view = {
				kind: 'error',
				message: err instanceof Error ? err.message : 'Unable to load invitation.'
			};
		}
	}

	async function handleRedeem(event: SubmitEvent) {
		event.preventDefault();
		if (submitting) return;
		submitting = true;
		submitError = null;
		try {
			await redeemInvite(token, {
				username: username.trim(),
				password,
				confirm,
				displayName: displayName.trim(),
				avatar
			});
			accountStore.teardownClientState();
			authStore.adoptActiveSession();
			await goto(resolve('welcome') + '?from=invite', { replace: true });
		} catch (err) {
			submitError = err instanceof Error ? err.message : 'Unable to complete invitation.';
		} finally {
			submitting = false;
		}
	}
</script>

<svelte:head><link rel="stylesheet" href="/welcome.css" /></svelte:head>

<div class="welcome">
	<main class="welcome-card">
		{#if view.kind === 'loading'}
			<div class="flex justify-center py-6"><Spinner /></div>
		{:else if view.kind === 'error' || !view.preview.usable}
			<h1>BoxBox invitation</h1>
			<p class="text-sm text-text-secondary" role="alert">
				{view.kind === 'error'
					? view.message
					: view.preview.message || 'This invitation is no longer available.'}
			</p>
			<a class="mt-4 block text-accent" href={resolve('login')}>Go to sign in</a>
		{:else}
			{@const preview = view.preview}
			<section>
				<div class="mb-5 flex items-center gap-3">
					<img src="/logo-boxbox-3d.svg" width="52" height="38" alt="BoxBox" />
					<div class="min-w-0">
						<h1 class="welcome-title">Join {preview.serverName}</h1>
						<div class="truncate text-[13px] text-text-secondary">
							{preview.role === 'owner' ? 'Owner' : 'Member'}
							{#if preview.username}
								· @{preview.username}{/if}
						</div>
					</div>
				</div>
				{#if preview.grants?.length}
					<ul class="mb-4 max-h-24 overflow-auto">
						{#each preview.grants as grant (grant.path)}
							<li class="flex items-center gap-2 py-1 text-[13px]">
								<Folder size={15} /><span class="flex-1 truncate">{grant.path}</span>
								<span class="text-text-secondary">
									{grant.level === 'edit' ? 'Can edit' : 'View only'}
								</span>
							</li>
						{/each}
					</ul>
				{/if}
				<form onsubmit={handleRedeem}>
					<ProfileCover name={username} {avatar} centered />
					<div class="pb-4">
						<div
							class="flex max-w-full flex-wrap justify-center gap-1.5 max-[370px]:gap-0"
							role="group"
							aria-label="Avatar"
						>
							{#each avatarPresets as preset (preset.id)}
								<button
									type="button"
									class="cursor-pointer rounded-full border-2 border-transparent p-0.5 hover:bg-surface-tertiary aria-pressed:border-accent"
									aria-label={`Use ${preset.id} avatar`}
									aria-pressed={avatar === preset.id}
									onclick={() => (avatar = preset.id)}
								>
									<PersonAvatar name={preset.id} avatar={preset.id} size={34} />
								</button>
							{/each}
						</div>
					</div>
					<div class="grid gap-3 text-[13px] font-medium text-text-secondary">
						<label class="grid gap-1">
							Name<input
								class="welcome-input"
								autocomplete="name"
								required
								maxlength="80"
								bind:value={displayName}
							/>
						</label>
						{#if preview.username}
							<input type="hidden" name="username" autocomplete="username" value={username} />
						{:else}
							<label class="grid gap-1">
								Username<input
									class="welcome-input"
									name="username"
									type="text"
									required
									autocomplete="username"
									autocapitalize="none"
									bind:value={username}
								/>
							</label>
						{/if}
						<div class="grid gap-3 min-[460px]:grid-cols-2">
							<label class="grid min-w-0 gap-1">
								Password<input
									class="welcome-input min-w-0"
									name="password"
									type="password"
									autocomplete="new-password"
									required
									minlength="8"
									placeholder="At least 8 characters"
									bind:value={password}
								/>
							</label>
							<label class="grid min-w-0 gap-1">
								Confirm password<input
									class="welcome-input min-w-0"
									name="confirm"
									type="password"
									autocomplete="new-password"
									required
									minlength="8"
									bind:value={confirm}
								/>
							</label>
						</div>
					</div>
					{#if submitError}<p role="alert" class="mt-3 text-sm text-danger">{submitError}</p>{/if}
					<button
						class="welcome-next mt-5 w-full"
						type="submit"
						disabled={submitting ||
							!displayName.trim() ||
							!username.trim() ||
							!password ||
							!confirm}
					>
						Create profile <ArrowRight size={16} />
					</button>
				</form>
			</section>
		{/if}
	</main>
</div>
