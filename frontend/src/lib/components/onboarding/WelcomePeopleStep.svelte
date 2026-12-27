<script lang="ts">
	import { onMount } from 'svelte';
	import PersonAvatar from './PersonAvatar.svelte';
	import { copyText } from '#lib/utils/clipboard.js';
	import { Check, Copy } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/index.js';
	import type { WelcomeInvites } from '#lib/onboarding/invites.svelte.js';

	let { invitations }: { invitations: WelcomeInvites } = $props();
	const directory = $derived(invitations.directory);
	let copied = $state('');
	let copyError = $state('');

	onMount(() => {
		const controller = new AbortController();
		void invitations.load(controller.signal);
		return () => controller.abort();
	});

	function revealLink(row: HTMLElement) {
		const list = row.parentElement;
		if (list) list.scrollTop = list.scrollHeight;
	}

	async function copy(id: string, url: string) {
		copyError = '';
		try {
			await copyText(url);
			copied = id;
		} catch {
			copyError = 'Select the link and copy it manually.';
		}
	}
</script>

{#snippet identity(username: string, displayName: string, mapped: boolean)}
	<PersonAvatar name={username} />
	<div class="flex min-w-0 flex-1 items-center gap-2">
		<span class="truncate text-sm font-medium" title={username}>{displayName}</span>
		{#if mapped}
			<span
				class="rounded bg-surface-tertiary px-1.5 py-0.5 text-[10px] font-medium tracking-wide text-text-muted"
			>
				NAS
			</span>
		{/if}
	</div>
{/snippet}

<h1 tabindex="-1">Invite people</h1>
{#if directory.kind === 'ready'}
	<ul class="mb-4 max-h-52 list-none divide-y divide-border-secondary overflow-y-auto p-0">
		{#each directory.overview.people as person (person.username)}
			<li class="flex min-h-[50px] items-center gap-3 px-0.5">
				{@render identity(person.username, person.displayName, person.nasMapped)}
				<span class="text-xs text-text-secondary">
					{person.role === 'owner' ? 'Owner' : 'Member'}
				</span>
			</li>
		{/each}
		{#each directory.overview.unprovisionedNas as mapping (mapping.username)}
			{@const pending = invitations.pending(mapping.username)}
			{@const hasLink = invitations.hasCreated(mapping.username)}
			<li class="flex min-h-[50px] items-center gap-3 px-0.5">
				{@render identity(mapping.username, mapping.username, true)}
				{#if mapping.role === 'owner'}<span class="text-xs text-text-secondary">Owner</span>{/if}
				{#if pending && !hasLink}
					<button
						type="button"
						class="h-7 cursor-pointer rounded-lg bg-accent/10 px-3 text-xs font-medium text-accent transition-colors hover:bg-accent/20 disabled:opacity-50"
						disabled={invitations.busy}
						onclick={() => invitations.invite(mapping)}
					>
						Replace
					</button>
				{:else if pending}
					<span class="inline-flex items-center gap-1 text-xs text-text-secondary">
						<Check size={14} /> Invited
					</span>
				{:else}
					<button
						type="button"
						class="h-7 cursor-pointer rounded-lg bg-accent/10 px-3 text-xs font-medium text-accent transition-colors hover:bg-accent/20 disabled:opacity-50"
						disabled={invitations.busy}
						onclick={() => invitations.invite(mapping)}
					>
						Invite
					</button>
				{/if}
			</li>
		{/each}
	</ul>
{:else if directory.kind === 'error'}
	<div class="mb-3 flex items-center justify-between gap-2">
		<p role="alert" class="text-sm text-danger">{directory.message}</p>
		<Button variant="secondary" size="sm" onclick={() => invitations.load()}>Retry</Button>
	</div>
{/if}

<form
	class="flex items-center gap-1.5 rounded-xl border border-border-primary bg-surface-primary p-1.5 focus-within:border-accent"
	onsubmit={(event) => {
		event.preventDefault();
		void invitations.invite();
	}}
>
	<input
		aria-label="Name"
		placeholder="Name"
		required
		bind:value={invitations.name}
		disabled={invitations.busy}
		class="h-8 min-w-0 flex-1 bg-transparent px-2 text-sm focus:outline-none"
	/>
	<select
		aria-label="Role"
		bind:value={invitations.role}
		disabled={invitations.busy}
		class="h-7 cursor-pointer border-l border-border-primary bg-surface-primary px-1.5 text-[13px] text-text-secondary"
	>
		<option value="member">Member</option>
		<option value="owner">Owner</option>
	</select>
	<button
		type="submit"
		class="h-8 cursor-pointer rounded-lg bg-accent-solid px-3 text-[13px] font-medium text-white hover:bg-accent-solid-hover disabled:cursor-default disabled:bg-surface-elevated disabled:text-text-muted"
		disabled={invitations.busy || !invitations.name.trim()}
	>
		Invite
	</button>
</form>
{#if invitations.error || copyError}
	<p class="mt-2 text-xs text-danger" role="alert">{invitations.error || copyError}</p>
{/if}

<div class="mt-3 grid max-h-[7.5rem] snap-y gap-2 overflow-y-auto empty:hidden" aria-live="polite">
	{#each invitations.created as { invite, path } (invite.id)}
		{@const url = new URL(path, window.location.origin).href}
		<div
			use:revealLink
			class="flex h-14 snap-start items-center gap-3 rounded-xl border border-border-primary px-2.5"
		>
			<PersonAvatar name={invite.username || invite.displayName} />
			<label class="min-w-0 flex-1">
				<span class="block truncate text-[13px] font-medium">{invite.displayName}</span>
				<input
					readonly
					value={url}
					onfocus={(event) => event.currentTarget.select()}
					aria-label="Invitation link for {invite.displayName}"
					class="block h-5 w-full min-w-0 bg-transparent text-xs text-text-muted"
				/>
			</label>
			<Button variant="secondary" size="sm" onclick={() => copy(invite.id, url)}>
				{#if copied === invite.id}<Check size={14} /> Copied{:else}<Copy size={14} /> Copy{/if}
			</Button>
		</div>
	{/each}
</div>
