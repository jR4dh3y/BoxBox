<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { AlertTriangle, Check, ChevronLeft, Trash2 } from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import { accountStore } from '#lib/stores/account.svelte.js';
	import { authStore } from '#lib/stores/auth.svelte.js';
	import { jobsStore } from '#lib/stores/jobs.svelte.js';
	import { uploadQueue } from '#lib/stores/uploadQueue.svelte.js';
	import {
		currentOrigin,
		forgetRememberedIdentity,
		rememberedForCurrentServer,
		rememberIdentity,
		switchAccountTo,
		type RememberedIdentity
	} from '#lib/settings/accountSwitch.js';

	let {
		onback,
		onswitched
	}: {
		onback: () => void;
		onswitched: () => void;
	} = $props();

	let selectedUsername = $state('');
	let password = $state('');
	let switching = $state(false);
	let error = $state<string | null>(null);
	let showOtherForm = $state(false);
	let confirmActiveTransfers = $state(false);

	const currentUser = $derived(accountStore.me?.username ?? '');
	let remembered = $state<RememberedIdentity[]>(rememberedForCurrentServer());
	const activeTransfers = $derived(
		jobsStore.active.length + (uploadQueue.store?.hasUploads ? 1 : 0)
	);

	$effect(() => {
		const me = accountStore.me;
		if (me && !me.isDevelopment && me.username) {
			rememberIdentity({
				serverOrigin: currentOrigin(),
				serverName: me.serverName || 'Home server',
				username: me.username,
				displayName: me.displayName || me.username,
				role: me.role,
				lastUsedAt: new Date().toISOString()
			});
			remembered = rememberedForCurrentServer();
		}
	});

	function chooseIdentity(id: RememberedIdentity) {
		if (id.username === currentUser) return;
		selectedUsername = id.username;
		password = '';
		error = null;
		showOtherForm = false;
	}

	async function submitSwitch(event: SubmitEvent) {
		event.preventDefault();
		const targetUser = selectedUsername.trim();
		if (!targetUser || !password || switching) return;
		if (activeTransfers > 0 && !confirmActiveTransfers) {
			error =
				'Active transfers or uploads are running. Check the confirmation box to cancel them and switch accounts.';
			return;
		}
		switching = true;
		error = null;
		try {
			const result = await switchAccountTo(targetUser, password);
			if (result.ok) {
				authStore.adoptActiveSession();
				onswitched();
				await goto(resolve('browse'));
				return;
			}
			// On failure, leave no previous files rendered and guide to sign-in.
			authStore.handleSessionRevoked(result.message);
			error = result.message;
			await goto(resolve('login'));
		} finally {
			switching = false;
		}
	}
</script>

<div class="flex flex-col gap-3 py-1">
	<div class="flex items-center gap-2 border-b border-border-secondary pb-2">
		<button
			type="button"
			class="flex h-7 w-7 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
			aria-label="Back to Account"
			onclick={onback}
		>
			<ChevronLeft size={16} />
		</button>
		<h3 class="m-0 text-sm font-medium text-text-primary">Switch account</h3>
	</div>

	{#if activeTransfers > 0}
		<div
			class="flex items-start gap-2 rounded border border-border-primary bg-surface-secondary p-2.5 text-xs text-text-primary"
			role="alert"
		>
			<AlertTriangle size={15} class="mt-0.5 shrink-0 text-warning" />
			<div class="flex-1">
				<p class="m-0 font-medium">
					{activeTransfers} active {activeTransfers === 1 ? 'transfer is' : 'transfers are'} running.
				</p>
				<p class="m-0 mt-0.5 text-text-secondary">
					Switching accounts clears uploads, selection, previews, and the file shelf before opening
					the next profile.
				</p>
				<label class="mt-2 flex items-center gap-2 text-text-primary">
					<input type="checkbox" class="accent-accent" bind:checked={confirmActiveTransfers} />
					<span>Switch anyway and clear previous session state</span>
				</label>
			</div>
		</div>
	{/if}

	{#if remembered.length > 0}
		<div
			class="flex flex-col divide-y divide-border-secondary rounded border border-border-secondary"
		>
			{#each remembered as identity (identity.username)}
				{@const isCurrent = identity.username === currentUser}
				<div class="flex items-center justify-between gap-2 px-3 py-2">
					<button
						type="button"
						class="flex min-w-0 flex-1 cursor-pointer items-center gap-2 text-left focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
						disabled={isCurrent}
						onclick={() => chooseIdentity(identity)}
					>
						<span class="flex h-4 w-4 shrink-0 items-center justify-center text-accent">
							{#if isCurrent}
								<Check size={14} aria-label="Current account" />
							{/if}
						</span>
						<span class="min-w-0 flex-1">
							<span class="block truncate text-[13px] font-medium text-text-primary">
								{identity.displayName}
							</span>
							<span class="block truncate text-xs text-text-secondary">
								{identity.username} · {identity.serverName} · {identity.role === 'owner'
									? 'Owner'
									: 'Member'}
							</span>
						</span>
					</button>
					{#if !isCurrent}
						<button
							type="button"
							class="flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-danger focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
							aria-label={`Forget ${identity.username}`}
							title="Forget"
							onclick={() => {
								forgetRememberedIdentity(identity.username, identity.serverOrigin);
								remembered = rememberedForCurrentServer();
							}}
						>
							<Trash2 size={14} />
						</button>
					{/if}
				</div>
			{/each}
		</div>
	{/if}

	<div class="flex items-center justify-between">
		<Button
			variant="secondary"
			size="sm"
			onclick={() => {
				showOtherForm = true;
				selectedUsername = '';
				password = '';
				error = null;
			}}
		>
			Sign in to another account
		</Button>
	</div>

	{#if selectedUsername || showOtherForm}
		<form
			class="flex flex-col gap-2.5 rounded border border-border-secondary p-3"
			onsubmit={submitSwitch}
		>
			<label class="flex flex-col gap-1 text-xs text-text-secondary">
				<span>Username</span>
				<input
					type="text"
					autocomplete="username"
					required
					bind:value={selectedUsername}
					disabled={switching}
					class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
				/>
			</label>
			<label class="flex flex-col gap-1 text-xs text-text-secondary">
				<span>Password</span>
				<input
					type="password"
					autocomplete="current-password"
					required
					bind:value={password}
					disabled={switching}
					class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
				/>
			</label>
			{#if error}
				<p class="m-0 text-xs text-danger" role="alert">{error}</p>
			{/if}
			<div class="flex justify-end gap-2">
				<Button
					variant="secondary"
					size="sm"
					disabled={switching}
					onclick={() => {
						selectedUsername = '';
						showOtherForm = false;
						password = '';
						error = null;
					}}
				>
					Cancel
				</Button>
				<Button
					variant="primary"
					size="sm"
					type="submit"
					disabled={switching || !selectedUsername || !password}
				>
					{#if switching}<Spinner size="sm" />{/if}
					Switch account
				</Button>
			</div>
		</form>
	{/if}
</div>
