<script lang="ts">
	/** Step: optionally invite someone to this BoxBox server during first-run setup. */
	import { onMount } from 'svelte';
	import { Check, Copy, UserPlus } from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import {
		createInvite,
		listPeople,
		type CreatedInvite,
		type PeopleOverviewResponse,
		type UserRole
	} from '#lib/api/people.js';

	let overview = $state<PeopleOverviewResponse | null>(null);
	let loading = $state(true);
	let loadError = $state<string | null>(null);

	let displayName = $state('');
	let role = $state<UserRole>('member');
	let submitting = $state(false);
	let formError = $state<string | null>(null);
	let created = $state<CreatedInvite | null>(null);
	let copied = $state(false);

	async function load() {
		loading = true;
		loadError = null;
		try {
			overview = await listPeople();
		} catch (err) {
			loadError = err instanceof Error ? err.message : 'Unable to load people.';
		} finally {
			loading = false;
		}
	}

	async function handleInvite(event: SubmitEvent) {
		event.preventDefault();
		if (submitting) return;
		formError = null;
		const cleanName = displayName.trim();
		if (!cleanName) {
			formError = 'Enter a name for the person you want to invite.';
			return;
		}
		submitting = true;
		try {
			created = await createInvite({
				displayName: cleanName,
				role,
				grants: [],
				expiresInHours: 72
			});
			displayName = '';
			copied = false;
			await load();
		} catch (err) {
			formError = err instanceof Error ? err.message : 'Unable to create invitation.';
		} finally {
			submitting = false;
		}
	}

	function inviteUrl(invite: CreatedInvite): string {
		if (typeof window === 'undefined') return invite.path;
		return new URL(invite.path, window.location.origin).toString();
	}

	async function copyLink() {
		if (!created) return;
		try {
			await navigator.clipboard.writeText(inviteUrl(created));
			copied = true;
		} catch {
			copied = false;
		}
	}

	onMount(() => {
		void load();
	});
</script>

<div class="flex flex-col gap-4">
	<div>
		<h2 class="m-0 text-lg font-semibold text-text-primary">Invite people</h2>
		<p class="mt-1 mb-0 text-[13px] text-text-secondary">
			Create a single-use invite link, or skip this step if only you use this server.
		</p>
	</div>

	{#if loading}
		<div class="flex justify-center py-6"><Spinner /></div>
	{:else if loadError}
		<p
			class="m-0 rounded border border-danger/30 bg-danger/10 p-3 text-xs text-danger"
			role="alert"
		>
			{loadError}
		</p>
	{:else}
		<form
			onsubmit={handleInvite}
			class="flex flex-col gap-3 rounded-lg border border-border-primary bg-surface-primary p-3.5"
		>
			<div class="grid gap-2.5 sm:grid-cols-2">
				<label class="flex flex-col gap-1 text-xs text-text-secondary">
					<span>Name</span>
					<input
						type="text"
						bind:value={displayName}
						placeholder="Sam Patel"
						class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
					/>
				</label>
				<label class="flex flex-col gap-1 text-xs text-text-secondary">
					<span>Role</span>
					<select
						bind:value={role}
						class="h-8 rounded border border-border-primary bg-surface-secondary px-2 text-[13px] text-text-primary focus:border-accent focus:outline-none"
					>
						<option value="member">Member</option>
						<option value="owner">Owner</option>
					</select>
				</label>
			</div>
			<div class="flex items-center justify-between gap-2">
				<span class="text-xs text-text-muted">
					{#if overview}
						{overview.people.length}
						{overview.people.length === 1 ? 'account' : 'accounts'} on this server
					{/if}
				</span>
				<Button type="submit" size="sm" disabled={submitting}>
					<UserPlus size={14} />
					{submitting ? 'Creating…' : 'Create invite'}
				</Button>
			</div>
			{#if formError}
				<p class="m-0 text-xs text-danger" role="alert">{formError}</p>
			{/if}
		</form>

		{#if created}
			<div
				class="flex flex-col gap-2 rounded-lg border border-border-primary bg-surface-primary p-3"
			>
				<div class="text-xs font-medium text-text-primary">
					Invite link for {created.invite.displayName} (expires in 72 hours)
				</div>
				<div class="flex items-center gap-2">
					<input
						type="text"
						readonly
						value={inviteUrl(created)}
						aria-label="Invitation link"
						class="h-8 min-w-0 flex-1 rounded border border-border-secondary bg-surface-secondary px-2 text-xs text-text-secondary"
					/>
					<Button variant="secondary" size="sm" onclick={copyLink}>
						{#if copied}
							<Check size={14} />
							Copied
						{:else}
							<Copy size={14} />
							Copy
						{/if}
					</Button>
				</div>
			</div>
		{/if}
	{/if}

	<p class="m-0 text-xs text-text-muted">
		Folder-level permissions and accounts can be configured anytime in Settings → Account → People.
	</p>
</div>
