<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { Folder } from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import PicoLogo from '#lib/components/PicoLogo.svelte';
	import { inspectInvite, redeemInvite, type InvitePreview } from '#lib/api/people.js';
	import { authStore } from '#lib/stores/auth.svelte.js';
	import { accountStore } from '#lib/stores/account.svelte.js';

	let { token }: { token: string } = $props();

	let view = $state<
		| { kind: 'loading' }
		| { kind: 'error'; message: string }
		| { kind: 'ready'; preview: InvitePreview }
	>({ kind: 'loading' });

	let step = $state<'preview' | 'credentials'>('preview');
	let username = $state('');
	let password = $state('');
	let confirm = $state('');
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
			if (preview.username) {
				username = preview.username;
			} else if (preview.displayName) {
				username = preview.displayName
					.trim()
					.toLowerCase()
					.replace(/[^a-z0-9._-]+/g, '.');
			}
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
				confirm
			});
			accountStore.teardownClientState();
			authStore.adoptActiveSession();
			await accountStore.load();
			await goto(resolve('browse'));
		} catch (err) {
			submitError = err instanceof Error ? err.message : 'Unable to complete invitation.';
		} finally {
			submitting = false;
		}
	}
</script>

<div class="flex min-h-dvh items-center justify-center bg-surface-primary p-4">
	<div
		class="w-full max-w-md rounded-lg border border-border-secondary bg-surface-secondary p-6 shadow-sm"
	>
		<div class="mb-4 flex items-center gap-2.5">
			<PicoLogo size="sm" />
			<div>
				<h1 class="m-0 text-base font-semibold text-text-primary">BoxBox invitation</h1>
				{#if view.kind === 'ready'}
					<p class="m-0 text-xs text-text-secondary">{view.preview.serverName}</p>
				{/if}
			</div>
		</div>

		{#if view.kind === 'loading'}
			<div class="flex justify-center py-8"><Spinner /></div>
		{:else if view.kind === 'error'}
			<p class="m-0 text-sm text-danger" role="alert">{view.message}</p>
		{:else if !view.preview.usable}
			<div class="flex flex-col gap-3">
				<p class="m-0 text-sm text-text-primary">
					{view.preview.message || 'This invitation is no longer available.'}
				</p>
				<div class="flex justify-end">
					<Button variant="secondary" size="sm" onclick={() => goto(resolve('login'))}>
						Go to sign in
					</Button>
				</div>
			</div>
		{:else if step === 'preview'}
			<div class="flex flex-col gap-4">
				<div class="text-sm text-text-primary">
					You were invited to <span class="font-medium">{view.preview.serverName}</span>
					{#if view.preview.displayName}
						as <span class="font-medium">{view.preview.displayName}</span>
					{/if}.
				</div>

				{#if view.preview.role === 'owner'}
					<div
						class="rounded border border-border-secondary bg-surface-primary p-3 text-xs text-text-secondary"
					>
						Role: <span class="font-medium text-text-primary">Owner</span> (full access to server storage
						and people)
					</div>
				{:else if view.preview.grants && view.preview.grants.length > 0}
					<div class="rounded border border-border-secondary bg-surface-primary p-3">
						<div class="mb-2 text-xs font-medium text-text-secondary">Folders included</div>
						<ul class="m-0 list-none space-y-1.5 p-0 text-xs">
							{#each view.preview.grants as grant (grant.path)}
								<li class="flex items-center justify-between gap-2 text-text-primary">
									<span class="flex min-w-0 items-center gap-1.5">
										<Folder size={13} class="shrink-0 text-text-secondary" />
										<span class="truncate">{grant.path}</span>
									</span>
									<span class="shrink-0 text-text-secondary">
										{grant.level === 'edit' ? 'Can edit' : 'View only'}
									</span>
								</li>
							{/each}
						</ul>
					</div>
				{/if}

				{#if view.preview.expiresAt}
					<p class="m-0 text-xs text-text-muted">
						Single-use invitation · Expires {new Date(view.preview.expiresAt).toLocaleString()}
					</p>
				{/if}

				<div class="flex justify-end">
					<Button variant="primary" onclick={() => (step = 'credentials')}>Finish profile</Button>
				</div>
			</div>
		{:else}
			<form class="flex flex-col gap-3" onsubmit={handleRedeem}>
				<label class="flex flex-col gap-1 text-xs text-text-secondary">
					<span>Username</span>
					<input
						type="text"
						autocomplete="username"
						required
						readonly={Boolean(view.preview.username)}
						bind:value={username}
						class="h-9 rounded border border-border-primary bg-surface-primary px-3 text-sm text-text-primary focus:border-accent focus:outline-none"
					/>
				</label>
				<label class="flex flex-col gap-1 text-xs text-text-secondary">
					<span>Choose password (min 8 characters)</span>
					<input
						type="password"
						autocomplete="new-password"
						required
						minlength={8}
						bind:value={password}
						class="h-9 rounded border border-border-primary bg-surface-primary px-3 text-sm text-text-primary focus:border-accent focus:outline-none"
					/>
				</label>
				<label class="flex flex-col gap-1 text-xs text-text-secondary">
					<span>Confirm password</span>
					<input
						type="password"
						autocomplete="new-password"
						required
						minlength={8}
						bind:value={confirm}
						class="h-9 rounded border border-border-primary bg-surface-primary px-3 text-sm text-text-primary focus:border-accent focus:outline-none"
					/>
				</label>
				{#if submitError}
					<p class="m-0 text-xs text-danger" role="alert">{submitError}</p>
				{/if}
				<div class="mt-1 flex items-center justify-between">
					<Button variant="secondary" size="sm" onclick={() => (step = 'preview')}>Back</Button>
					<Button
						variant="primary"
						type="submit"
						disabled={submitting || !username || !password || !confirm}
					>
						{#if submitting}<Spinner size="sm" />{/if}
						Create profile
					</Button>
				</div>
			</form>
		{/if}
	</div>
</div>
