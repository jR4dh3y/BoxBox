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
	import AvatarPickerGrid from './onboarding/AvatarPickerGrid.svelte';
	import { avatarFor } from '#lib/onboarding/avatar.js';
	import { shakeElement } from '#lib/utils/shake.js';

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
	let submitError = $state<{
		field: 'displayName' | 'username' | 'password' | 'confirm' | 'form';
		message: string;
	} | null>(null);
	let nameEl = $state<HTMLInputElement | null>(null);
	let usernameEl = $state<HTMLInputElement | null>(null);
	let passwordEl = $state<HTMLInputElement | null>(null);
	let confirmEl = $state<HTMLInputElement | null>(null);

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
		if (password !== confirm) {
			confirm = '';
			submitError = { field: 'confirm', message: 'Passwords do not match' };
			shakeElement(confirmEl);
			confirmEl?.focus({ preventScroll: true });
			return;
		}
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
			const message = err instanceof Error ? err.message : 'Unable to complete invitation.';
			if (/match/i.test(message)) {
				confirm = '';
				submitError = { field: 'confirm', message };
				shakeElement(confirmEl);
				confirmEl?.focus({ preventScroll: true });
			} else if (/password/i.test(message)) {
				submitError = { field: 'password', message };
				shakeElement(passwordEl);
				passwordEl?.focus({ preventScroll: true });
			} else if (/username/i.test(message)) {
				submitError = { field: 'username', message };
				shakeElement(usernameEl);
				usernameEl?.focus({ preventScroll: true });
			} else if (/name/i.test(message)) {
				submitError = { field: 'displayName', message };
				shakeElement(nameEl);
				nameEl?.focus({ preventScroll: true });
			} else {
				submitError = { field: 'form', message };
			}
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
						<div class="max-h-28 overflow-y-auto py-0.5">
							<AvatarPickerGrid
								selected={avatar}
								size={34}
								columns="grid-cols-6 sm:grid-cols-8"
								onselect={(id) => (avatar = id)}
							/>
						</div>
					</div>
					<div class="grid gap-3 text-[13px] font-medium text-text-secondary">
						<label class="grid gap-1">
							<span class="flex items-baseline justify-between gap-2">
								<span>Name</span>
								{#if submitError?.field === 'displayName'}
									<span role="alert" class="truncate text-xs font-normal text-danger">
										{submitError.message}
									</span>
								{/if}
							</span>
							<input
								bind:this={nameEl}
								class="welcome-input"
								autocomplete="name"
								required
								maxlength="80"
								aria-invalid={submitError?.field === 'displayName' ? 'true' : undefined}
								bind:value={displayName}
								oninput={() => {
									if (submitError?.field === 'displayName') submitError = null;
								}}
							/>
						</label>
						{#if preview.username}
							<input type="hidden" name="username" autocomplete="username" value={username} />
						{:else}
							<label class="grid gap-1">
								<span class="flex items-baseline justify-between gap-2">
									<span>Username</span>
									{#if submitError?.field === 'username'}
										<span role="alert" class="truncate text-xs font-normal text-danger">
											{submitError.message}
										</span>
									{/if}
								</span>
								<input
									bind:this={usernameEl}
									class="welcome-input"
									name="username"
									type="text"
									required
									autocomplete="username"
									autocapitalize="none"
									aria-invalid={submitError?.field === 'username' ? 'true' : undefined}
									bind:value={username}
									oninput={() => {
										if (submitError?.field === 'username') submitError = null;
									}}
								/>
							</label>
						{/if}
						<div class="grid gap-3 min-[460px]:grid-cols-2">
							<label class="grid min-w-0 gap-1">
								<span class="flex items-baseline justify-between gap-2">
									<span>Password</span>
									{#if submitError?.field === 'password'}
										<span role="alert" class="truncate text-xs font-normal text-danger">
											{submitError.message}
										</span>
									{/if}
								</span>
								<input
									bind:this={passwordEl}
									class="welcome-input min-w-0"
									name="password"
									type="password"
									autocomplete="new-password"
									required
									minlength="8"
									placeholder="At least 8 characters"
									aria-invalid={submitError?.field === 'password' ? 'true' : undefined}
									bind:value={password}
									oninput={() => {
										if (submitError?.field === 'password') submitError = null;
									}}
								/>
							</label>
							<label class="grid min-w-0 gap-1">
								<span class="flex items-baseline justify-between gap-2">
									<span>Confirm password</span>
									{#if submitError?.field === 'confirm'}
										<span role="alert" class="truncate text-xs font-normal text-danger">
											{submitError.message}
										</span>
									{/if}
								</span>
								<input
									bind:this={confirmEl}
									class="welcome-input min-w-0"
									name="confirm"
									type="password"
									autocomplete="new-password"
									required
									minlength="8"
									aria-invalid={submitError?.field === 'confirm' ? 'true' : undefined}
									bind:value={confirm}
									oninput={() => {
										if (submitError?.field === 'confirm') submitError = null;
									}}
								/>
							</label>
						</div>
					</div>
					{#if submitError?.field === 'form'}
						<p role="alert" class="mt-3 text-sm text-danger">{submitError.message}</p>
					{/if}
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
