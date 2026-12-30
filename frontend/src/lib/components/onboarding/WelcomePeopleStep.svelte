<script lang="ts">
	import { Check, Copy, UserPlus } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/index.js';
	import ChoiceStrip from '#lib/components/ui/ChoiceStrip.svelte';
	import PersonAvatar from './PersonAvatar.svelte';
	import { copyText } from '#lib/utils/clipboard.js';
	import { shakeElement } from '#lib/utils/shake.js';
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
	let inputBoxEl = $state<HTMLDivElement | null>(null);
	let inputEl = $state<HTMLInputElement | null>(null);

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

<div class="flex h-full flex-col">
	<div class="mb-[18px] flex items-baseline justify-between gap-2">
		<h1 tabindex="-1" class="mb-0!">Invite people</h1>
		{#if invitations.error || manual}
			<span class="truncate text-xs text-danger" role="alert">
				{invitations.error || 'Select the link and copy it manually.'}
			</span>
		{/if}
	</div>
	<form
		class="flex flex-col gap-3"
		onsubmit={async (event) => {
			event.preventDefault();
			await invitations.invite();
			if (invitations.error) {
				shakeElement(inputBoxEl);
				inputEl?.focus({ preventScroll: true });
			}
		}}
	>
		<div
			bind:this={inputBoxEl}
			class="flex items-center gap-2 rounded-xl border bg-surface-primary px-3 {invitations.error
				? 'border-danger focus-within:border-danger'
				: 'border-border-primary focus-within:border-accent'}"
		>
			<UserPlus size={16} class="shrink-0 text-text-muted" />
			<input
				bind:this={inputEl}
				aria-label="User ID"
				placeholder="User ID"
				required
				autocomplete="off"
				data-bwignore="true"
				data-1p-ignore="true"
				data-lpignore="true"
				autocapitalize="none"
				aria-invalid={invitations.error ? 'true' : undefined}
				bind:value={invitations.name}
				disabled={invitations.busy}
				oninput={() => {
					if (invitations.error) invitations.error = '';
				}}
				class="h-10 min-w-0 flex-1 bg-transparent text-sm text-text-primary focus:outline-none focus-visible:outline-none!"
			/>
		</div>
		<div class="flex flex-wrap items-center justify-between gap-2">
			<div class="max-w-48 min-w-40 flex-1">
				<ChoiceStrip
					label="Role"
					options={roles}
					value={invitations.role}
					onchange={(role) => (invitations.role = role)}
				/>
			</div>
			<Button size="lg" type="submit" disabled={invitations.busy || !invitations.name.trim()}>
				Invite
			</Button>
		</div>
	</form>
	{#if directory.kind === 'error'}
		<div class="mt-3 flex items-center justify-between gap-2">
			<p role="alert" class="text-sm text-danger">{directory.message}</p>
			<Button variant="ghost" size="sm" onclick={() => invitations.load()}>Retry</Button>
		</div>
	{/if}
	<ul
		class="mt-5 max-h-48 min-h-16 list-none divide-y divide-border-secondary overflow-y-auto rounded-2xl bg-surface-primary px-4 empty:hidden"
		aria-live="polite"
	>
		{#if directory.kind === 'ready'}
			{#each directory.overview.people as person (person.username)}
				<li class="flex min-h-16 items-center gap-3">
					<PersonAvatar
						name={person.username}
						avatar={person.avatar}
						photo={person.username === username ? photo : undefined}
					/>
					<div class="min-w-0 flex-1">
						<div class="truncate text-sm font-semibold">{person.displayName}</div>
						{#if person.displayName !== person.username || person.nasMapped}
							<div class="truncate text-xs text-text-muted">
								@{person.username}{person.nasMapped ? ' · NAS' : ''}
							</div>
						{/if}
					</div>
					<span class="text-[13px] text-text-secondary">
						{person.role === 'owner' ? 'Owner' : 'Member'}
					</span>
				</li>
			{/each}
		{/if}
		{#each invitations.created as { invite, path } (invite.id)}
			<li class="flex min-h-16 items-center gap-3" use:revealLink>
				<PersonAvatar name={invite.username || invite.displayName} />
				<div class="min-w-0 flex-1">
					<div class="truncate text-sm font-semibold">{invite.displayName}</div>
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
					<li class="flex min-h-16 items-center gap-3">
						<PersonAvatar name={mapping.username} />
						<div class="min-w-0 flex-1">
							<div class="truncate text-sm font-semibold">{mapping.username}</div>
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
		{/if}
	</ul>
</div>
