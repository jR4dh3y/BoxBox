<script lang="ts">
	import { onMount } from 'svelte';
	import { Check, Copy, UserPlus } from 'lucide-svelte';
	import PersonAvatar from './PersonAvatar.svelte';
	import { copyText } from '#lib/utils/clipboard.js';
	import type { WelcomeInvites } from '#lib/onboarding/invites.svelte.js';

	let { invitations }: { invitations: WelcomeInvites } = $props();
	const directory = $derived(invitations.directory);

	let copied = $state('');
	let manual = $state('');

	onMount(() => {
		const controller = new AbortController();
		void invitations.load(controller.signal);
		return () => controller.abort();
	});

	async function copy(id: string, path: string) {
		const url = new URL(path, window.location.origin).href;
		manual = '';
		try {
			await copyText(url);
			copied = id;
		} catch {
			copied = '';
			manual = id;
		}
	}
	function revealLink(row: HTMLElement) {
		row.scrollIntoView({ block: 'nearest' });
	}
</script>

<h1 tabindex="-1">Invite people</h1>
<form
	class="invite-bar mb-4 flex items-center gap-1 rounded-xl border border-border-primary bg-surface-primary p-1 focus-within:border-accent focus-within:ring-2 focus-within:ring-accent/15"
	onsubmit={async (event) => {
		event.preventDefault();
		await invitations.invite();
	}}
>
	<UserPlus size={17} class="ml-2 shrink-0 text-text-muted max-[370px]:hidden" /><input
		aria-label="User ID"
		placeholder="User ID"
		required
		autocomplete="off"
		autocapitalize="none"
		bind:value={invitations.name}
		disabled={invitations.busy}
		class="h-9 min-w-0 flex-1 bg-transparent px-2 text-sm focus:outline-none"
	/>
	<select
		aria-label="Role"
		bind:value={invitations.role}
		disabled={invitations.busy}
		class="h-7 cursor-pointer border-l border-border-primary bg-surface-primary px-1 text-[13px] text-text-secondary"
	>
		<option value="member">Member</option><option value="owner">Owner</option>
	</select>
	<button
		type="submit"
		class="h-9 cursor-pointer rounded-lg bg-accent-solid px-3 text-[13px] font-medium text-white hover:bg-accent-solid-hover disabled:bg-surface-tertiary disabled:text-text-secondary"
		disabled={invitations.busy || !invitations.name.trim()}
	>
		Invite
	</button>
</form>
{#if invitations.error || manual}
	<p class="mt-2 text-xs text-danger" role="alert">
		{invitations.error || 'Select the link and copy it manually.'}
	</p>
{/if}
{#if directory.kind === 'error'}
	<div class="mb-3 flex items-center justify-between gap-2">
		<p role="alert" class="text-sm text-danger">{directory.message}</p>
		<button class="cursor-pointer text-accent" onclick={() => invitations.load()}>Retry</button>
	</div>
{/if}
<ul
	class="m-0 max-h-[300px] list-none divide-y divide-border-secondary overflow-y-auto p-0"
	aria-live="polite"
>
	{#each invitations.created as { invite, path } (invite.id)}
		<li class="flex min-h-[60px] items-center gap-3" use:revealLink>
			<PersonAvatar name={invite.username || invite.displayName} size={44} />
			<div class="min-w-0 flex-1">
				<div class="truncate font-semibold">{invite.displayName}</div>
				{#if manual === invite.id}
					<input
						readonly
						value={new URL(path, window.location.origin).href}
						onfocus={(event) => event.currentTarget.select()}
						aria-label="Invitation link for {invite.displayName}"
						class="block w-full min-w-0 bg-transparent text-xs text-text-secondary"
					/>
				{:else}
					<div class="text-xs text-text-muted">
						{invite.role === 'owner' ? 'Owner' : 'Member'} · Invited
					</div>
				{/if}
			</div>
			<button
				type="button"
				onclick={() => copy(invite.id, path)}
				class="inline-flex cursor-pointer items-center gap-1.5 rounded-full bg-accent/10 px-2.5 py-1.5 text-[13px] font-medium text-accent hover:bg-accent/20"
			>
				{#if copied === invite.id}<Check size={14} /> Copied{:else}<Copy size={14} /> Copy link{/if}
			</button>
		</li>
	{/each}
	{#if directory.kind === 'ready'}
		{#each directory.overview.unprovisionedNas as mapping (mapping.username)}
			{#if !invitations.hasCreated(mapping.username)}
				<li class="flex min-h-[60px] items-center gap-3">
					<PersonAvatar name={mapping.username} size={44} />
					<div class="min-w-0 flex-1">
						<div class="truncate font-semibold">{mapping.username}</div>
						<div class="text-xs text-text-muted">
							NAS{(invitations.pending(mapping.username)?.role ?? mapping.role) === 'owner'
								? ' · Owner'
								: ''}
						</div>
					</div>
					<button
						type="button"
						class="cursor-pointer rounded-full border border-border-primary bg-surface-tertiary px-4 py-1.5 text-[13px] font-medium transition-colors hover:bg-surface-elevated disabled:opacity-50"
						disabled={invitations.busy}
						onclick={() => invitations.invite(mapping)}
					>
						{invitations.pending(mapping.username) ? 'Replace' : 'Invite'}
					</button>
				</li>
			{/if}
		{/each}
		{#each directory.overview.people as person (person.username)}
			<li class="flex min-h-[60px] items-center gap-3">
				<PersonAvatar name={person.username} avatar={person.avatar} size={44} />
				<div class="min-w-0 flex-1">
					<div class="truncate font-semibold">{person.displayName}</div>
					{#if person.displayName !== person.username || person.nasMapped}
						<div class="truncate text-xs text-text-muted">
							@{person.username}{person.nasMapped ? ' · NAS' : ''}
						</div>
					{/if}
				</div>
				<span class="pr-3 text-[13px] text-text-secondary">
					{person.role === 'owner' ? 'Owner' : 'Member'}
				</span>
			</li>
		{/each}
	{/if}
</ul>

<style>
	:global(.welcome) .invite-bar input:focus-visible {
		outline: none;
	}
</style>
