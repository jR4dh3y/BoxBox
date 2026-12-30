<script lang="ts">
	import { onMount } from 'svelte';
	import { Check, Copy, UserPlus } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/index.js';
	import ChoiceStrip from '#lib/components/ui/ChoiceStrip.svelte';
	import PersonAvatar from './PersonAvatar.svelte';
	import { copyText } from '#lib/utils/clipboard.js';
	import type { WelcomeInvites } from '#lib/onboarding/invites.svelte.js';

	let {
		invitations,
		username,
		photo
	}: { invitations: WelcomeInvites; username: string; photo?: string } = $props();
	const directory = $derived(invitations.directory);
	const roles = [
		{ value: 'member', label: 'Member' },
		{ value: 'owner', label: 'Owner' }
	] as const;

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
	class="mb-4 flex flex-col gap-2.5 rounded-2xl bg-surface-primary p-3"
	onsubmit={async (event) => {
		event.preventDefault();
		await invitations.invite();
	}}
>
	<div
		class="flex items-center gap-2 rounded-lg border border-border-primary bg-surface-secondary px-3 focus-within:border-accent"
	>
		<UserPlus size={16} class="shrink-0 text-text-muted" />
		<input
			aria-label="User ID"
			placeholder="User ID"
			required
			autocomplete="off"
			autocapitalize="none"
			bind:value={invitations.name}
			disabled={invitations.busy}
			class="h-10 min-w-0 flex-1 bg-transparent text-sm text-text-primary focus:outline-none"
		/>
	</div>
	<div class="flex flex-wrap items-center justify-between gap-2">
		<div class="min-w-40 flex-1 sm:max-w-48">
			<ChoiceStrip
				label="Role"
				options={roles}
				value={invitations.role}
				onchange={(role) => (invitations.role = role)}
			/>
		</div>
		<Button type="submit" disabled={invitations.busy || !invitations.name.trim()}>Invite</Button>
	</div>
</form>
{#if invitations.error || manual}
	<p class="mt-2 text-xs text-danger" role="alert">
		{invitations.error || 'Select the link and copy it manually.'}
	</p>
{/if}
{#if directory.kind === 'error'}
	<div class="mb-3 flex items-center justify-between gap-2">
		<p role="alert" class="text-sm text-danger">{directory.message}</p>
		<Button variant="ghost" size="sm" onclick={() => invitations.load()}>Retry</Button>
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
			<Button variant="tonal" size="sm" onclick={() => copy(invite.id, path)}>
				{#if copied === invite.id}<Check size={14} /> Copied{:else}<Copy size={14} /> Copy link{/if}
			</Button>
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
					<Button
						variant="secondary"
						size="sm"
						disabled={invitations.busy}
						onclick={() => invitations.invite(mapping)}
					>
						{invitations.pending(mapping.username) ? 'Replace' : 'Invite'}
					</Button>
				</li>
			{/if}
		{/each}
		{#each directory.overview.people as person (person.username)}
			<li class="flex min-h-[60px] items-center gap-3">
				<PersonAvatar
					name={person.username}
					avatar={person.avatar}
					photo={person.username === username ? photo : undefined}
					size={44}
				/>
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
