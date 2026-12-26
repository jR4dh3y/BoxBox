<script lang="ts">
	import { onMount } from 'svelte';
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

	async function copy(id: string, url: string) {
		copyError = '';
		try {
			await navigator.clipboard.writeText(url);
			copied = id;
		} catch {
			copyError = 'Select the link and copy it manually.';
		}
	}
</script>

<h1 tabindex="-1">Invite people</h1>
{#if directory.kind === 'ready'}
	<ul
		class="mb-4 max-h-52 list-none divide-y divide-border-secondary overflow-y-auto rounded-lg border border-border-primary p-0 text-[13px]"
	>
		{#each directory.overview.people as person (person.username)}
			<li class="flex min-h-11 items-center gap-2 px-3">
				<span class="flex-1 truncate font-medium" title={person.username}>
					{person.displayName}
				</span>
				{#if person.nasMapped}<span class="text-xs text-text-muted">NAS</span>{/if}
				<span class="text-xs text-text-secondary">
					{person.role === 'owner' ? 'Owner' : 'Member'}
				</span>
			</li>
		{/each}
		{#each directory.overview.unprovisionedNas as mapping (mapping.username)}
			{@const pending =
				directory.overview.invites.some(
					(i) => i.username === mapping.username && i.status === 'pending'
				) || invitations.created.some((i) => i.invite.username === mapping.username)}
			<li class="flex min-h-11 items-center gap-2 px-3">
				<span class="flex-1 truncate font-medium" title={mapping.username}>{mapping.username}</span>
				<span class="text-xs text-text-muted">NAS{mapping.role === 'owner' ? ' · Owner' : ''}</span>
				{#if pending}
					<span class="text-xs text-text-secondary">Invited</span>
				{:else}
					<Button
						size="sm"
						variant="secondary"
						disabled={invitations.busy}
						onclick={() => invitations.invite(mapping)}
					>
						Invite
					</Button>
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
	class="flex items-center gap-2"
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
		class="h-8 min-w-0 flex-1 rounded border border-border-primary bg-surface-primary px-2.5 text-[13px] focus:border-accent focus:outline-none"
	/>
	<select
		aria-label="Role"
		bind:value={invitations.role}
		disabled={invitations.busy}
		class="h-8 rounded border border-border-primary bg-surface-primary px-2 text-[13px]"
	>
		<option value="member">Member</option>
		<option value="owner">Owner</option>
	</select>
	<Button type="submit" disabled={invitations.busy || !invitations.name.trim()}>Invite</Button>
</form>
{#if invitations.error || copyError}
	<p class="mt-2 text-xs text-danger" role="alert">{invitations.error || copyError}</p>
{/if}

<div aria-live="polite">
	{#each invitations.created as { invite, path } (invite.id)}
		{@const url = new URL(path, window.location.origin).href}
		<div class="mt-3 flex items-center gap-2 rounded-lg border border-border-primary px-3 py-2">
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
