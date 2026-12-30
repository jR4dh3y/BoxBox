<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { AlertTriangle, ChevronLeft, ChevronRight, Plus } from 'lucide-svelte';
	import { authStore } from '#lib/stores/auth.svelte.js';
	import { accountStore } from '#lib/stores/account.svelte.js';
	import { currentOrigin, rememberIdentity } from '#lib/settings/accountSwitch.js';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import { currentUsername } from '#lib/utils/sessionUser.js';
	import {
		listPeople,
		migrateLegacyOwner,
		revokeInvite,
		type InviteSummary,
		type PersonSummary
	} from '#lib/api/people.js';
	import PairingCodeSettings from './PairingCodeSettings.svelte';
	import SwitchAccountPane from './SwitchAccountPane.svelte';
	import MyAccessPane from './MyAccessPane.svelte';
	import SessionsPane from './SessionsPane.svelte';
	import PersonEditorPane from './PersonEditorPane.svelte';
	import ServerStoragePane from './ServerStoragePane.svelte';
	import MissingDrivePane from './MissingDrivePane.svelte';

	let {
		onclose,
		onopenpath
	}: {
		onclose?: () => void;
		onopenpath?: (path: string) => void;
	} = $props();

	type AccountPane =
		| { kind: 'root' }
		| { kind: 'switch' }
		| { kind: 'my-access' }
		| { kind: 'sessions' }
		| { kind: 'pair' }
		| { kind: 'add-person' }
		| { kind: 'edit-person'; person: PersonSummary }
		| { kind: 'storage' }
		| { kind: 'missing-drive' };

	let pane = $state<AccountPane>({ kind: 'root' });
	let hasUnsavedGrants = $state(false);
	let people = $state<PersonSummary[]>([]);
	let pendingInvites = $state<InviteSummary[]>([]);
	let loadingPeople = $state(false);
	let migrating = $state(false);
	let error = $state<string | null>(null);

	const fallbackUsername = currentUsername();
	const displayName = $derived(
		accountStore.me?.displayName || accountStore.me?.username || fallbackUsername || 'Account'
	);
	const serverName = $derived(accountStore.me?.serverName || 'Home server');
	const roleLabel = $derived(accountStore.isOwner ? 'Owner' : 'Member');
	const ownerMigration = $derived(accountStore.me?.ownerMigration);

	async function loadAccountData() {
		error = null;
		const me = await accountStore.load();
		if (me && !me.isDevelopment && me.username) {
			rememberIdentity({
				serverOrigin: currentOrigin(),
				serverName: me.serverName || 'Home server',
				username: me.username,
				displayName: me.displayName || me.username,
				role: me.role,
				lastUsedAt: new Date().toISOString()
			});
		}
		if (me && (me.role === 'owner' || me.isDevelopment)) {
			await loadPeople();
		} else {
			people = [];
			pendingInvites = [];
		}
	}

	async function loadPeople() {
		loadingPeople = true;
		try {
			const res = await listPeople();
			people = res.people;
			pendingInvites = res.invites.filter((inv) => inv.status === 'pending');
		} catch (err) {
			error = err instanceof Error ? err.message : 'Unable to load people.';
		} finally {
			loadingPeople = false;
		}
	}

	async function confirmOwnerMigration() {
		if (migrating) return;
		migrating = true;
		error = null;
		try {
			await migrateLegacyOwner(ownerMigration?.verifiedOwner);
			await loadAccountData();
		} catch (err) {
			error = err instanceof Error ? err.message : 'Unable to complete owner migration.';
		} finally {
			migrating = false;
		}
	}

	async function handleRevokePendingInvite(id: string) {
		try {
			await revokeInvite(id);
			await loadPeople();
		} catch (err) {
			error = err instanceof Error ? err.message : 'Unable to revoke invitation.';
		}
	}

	function goBackToRoot() {
		if (hasUnsavedGrants && !window.confirm('Discard unsaved folder access changes?')) {
			return;
		}
		hasUnsavedGrants = false;
		pane = { kind: 'root' };
	}

	function handleKeydown(event: KeyboardEvent) {
		if (event.key !== 'Escape' || pane.kind === 'root') return;
		event.preventDefault();
		event.stopPropagation();
		if (pane.kind === 'missing-drive') {
			pane = { kind: 'storage' };
			return;
		}
		goBackToRoot();
	}

	async function signOut() {
		accountStore.teardownClientState();
		if (await authStore.logout()) goto(resolve('login'));
	}

	function folderCountLabel(person: PersonSummary): string {
		if (person.role === 'owner') return 'Owner';
		const n = person.grants.length;
		if (n === 0) return 'No folders';
		return `${n} ${n === 1 ? 'folder' : 'folders'}`;
	}

	onMount(() => {
		if (!authStore.isDevelopment) {
			void loadAccountData();
		} else {
			void accountStore.load().then(() => loadPeople());
		}
	});
</script>

<svelte:window onkeydown={handleKeydown} />

{#if pane.kind === 'switch'}
	<SwitchAccountPane
		onback={goBackToRoot}
		onswitched={() => {
			pane = { kind: 'root' };
			onclose?.();
		}}
	/>
{:else if pane.kind === 'my-access'}
	<MyAccessPane
		onback={goBackToRoot}
		onopenpath={(path) => {
			onclose?.();
			onopenpath?.(path);
		}}
	/>
{:else if pane.kind === 'sessions'}
	<SessionsPane onback={goBackToRoot} />
{:else if pane.kind === 'pair'}
	<div class="flex flex-col gap-2 py-1">
		<div class="flex items-center gap-2 border-b border-border-secondary pb-2">
			<button
				type="button"
				class="flex h-7 w-7 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
				aria-label="Back to Account"
				onclick={goBackToRoot}
			>
				<ChevronLeft size={16} />
			</button>
			<h3 class="m-0 text-sm font-medium text-text-primary">Pair a device</h3>
		</div>
		<PairingCodeSettings />
	</div>
{:else if pane.kind === 'add-person'}
	<PersonEditorPane
		mode="add"
		onback={goBackToRoot}
		onsaved={() => void loadPeople()}
		ondirtychange={(dirty) => (hasUnsavedGrants = dirty)}
	/>
{:else if pane.kind === 'edit-person'}
	<PersonEditorPane
		mode="edit"
		person={pane.person}
		onback={goBackToRoot}
		onsaved={() => {
			hasUnsavedGrants = false;
			void loadPeople();
			pane = { kind: 'root' };
		}}
		ondirtychange={(dirty) => (hasUnsavedGrants = dirty)}
	/>
{:else if pane.kind === 'storage'}
	<ServerStoragePane
		onback={goBackToRoot}
		onmissingdrive={() => (pane = { kind: 'missing-drive' })}
	/>
{:else if pane.kind === 'missing-drive'}
	<MissingDrivePane onback={() => (pane = { kind: 'storage' })} />
{:else}
	<div class="flex flex-col gap-3 py-1">
		<!-- Identity header -->
		<div class="flex items-center justify-between gap-3 border-b border-border-secondary pb-3">
			<div class="min-w-0">
				<div class="truncate text-sm font-medium text-text-primary">{displayName}</div>
				<div class="text-xs text-text-secondary">{serverName} · {roleLabel}</div>
			</div>
			{#if !authStore.isDevelopment}
				<Button variant="secondary" size="sm" onclick={() => (pane = { kind: 'switch' })}>
					Switch account
				</Button>
			{/if}
		</div>

		{#if ownerMigration?.required}
			<div
				class="flex flex-col gap-2 rounded border border-warning/40 bg-surface-secondary p-3 text-xs"
				role="alert"
			>
				<div class="flex items-center gap-1.5 font-medium text-text-primary">
					<AlertTriangle size={14} class="text-warning" />
					Owner setup required
				</div>
				<p class="m-0 text-text-secondary">{ownerMigration.reason}</p>
				{#if !ownerMigration.ambiguous && ownerMigration.verifiedOwner === accountStore.me?.username}
					<div>
						<Button
							variant="primary"
							size="sm"
							disabled={migrating}
							onclick={() => void confirmOwnerMigration()}
						>
							{#if migrating}<Spinner size="sm" />{/if}
							Confirm {ownerMigration.verifiedOwner} as owner
						</Button>
					</div>
				{/if}
			</div>
		{/if}

		{#if error}
			<p class="m-0 text-xs text-danger" role="alert">{error}</p>
		{/if}

		<!-- Account navigation rows -->
		<div
			class="flex flex-col divide-y divide-border-secondary rounded border border-border-secondary"
		>
			<button
				type="button"
				class="flex cursor-pointer items-center justify-between px-3 py-2 text-left text-[13px] text-text-primary hover:bg-surface-elevated focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
				onclick={() => (pane = { kind: 'my-access' })}
			>
				<span>My access</span>
				<ChevronRight size={15} class="text-text-secondary" />
			</button>
			{#if !authStore.isDevelopment}
				<button
					type="button"
					class="flex cursor-pointer items-center justify-between px-3 py-2 text-left text-[13px] text-text-primary hover:bg-surface-elevated focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
					onclick={() => (pane = { kind: 'sessions' })}
				>
					<span>Sessions and paired devices</span>
					<ChevronRight size={15} class="text-text-secondary" />
				</button>
				<button
					type="button"
					class="flex cursor-pointer items-center justify-between px-3 py-2 text-left text-[13px] text-text-primary hover:bg-surface-elevated focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
					onclick={() => (pane = { kind: 'pair' })}
				>
					<span>Pair a device</span>
					<ChevronRight size={15} class="text-text-secondary" />
				</button>
			{/if}
		</div>

		<!-- Owner-only People & Server storage section -->
		{#if accountStore.isOwner}
			<div class="flex flex-col gap-2 pt-1">
				<div class="flex items-center justify-between gap-2">
					<h4 class="m-0 text-xs font-medium tracking-wide text-text-secondary uppercase">
						People
					</h4>
					<Button variant="secondary" size="sm" onclick={() => (pane = { kind: 'add-person' })}>
						<Plus size={13} />
						Add person
					</Button>
				</div>

				{#if loadingPeople}
					<div class="flex justify-center py-3"><Spinner /></div>
				{:else}
					<div
						class="flex flex-col divide-y divide-border-secondary rounded border border-border-secondary"
					>
						{#each people as person (person.username)}
							<button
								type="button"
								class="flex cursor-pointer items-center justify-between gap-2 px-3 py-2 text-left hover:bg-surface-elevated focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
								onclick={() => (pane = { kind: 'edit-person', person })}
							>
								<span class="min-w-0 truncate text-[13px] text-text-primary">
									{person.displayName}
									{#if person.displayName !== person.username}
										<span class="ml-1 text-xs text-text-muted">({person.username})</span>
									{/if}
								</span>
								<span class="flex shrink-0 items-center gap-1.5 text-xs text-text-secondary">
									<span>{folderCountLabel(person)}</span>
									<ChevronRight size={14} />
								</span>
							</button>
						{/each}
						{#each pendingInvites as inv (inv.id)}
							<div class="flex items-center justify-between gap-2 px-3 py-2 text-[13px]">
								<span class="min-w-0 truncate text-text-primary">{inv.displayName}</span>
								<span class="flex shrink-0 items-center gap-2 text-xs text-text-secondary">
									<span>Invite pending</span>
									<button
										type="button"
										class="cursor-pointer rounded px-1.5 py-0.5 text-xs text-danger hover:bg-surface-elevated"
										onclick={() => void handleRevokePendingInvite(inv.id)}
									>
										Revoke
									</button>
								</span>
							</div>
						{/each}
					</div>
				{/if}

				<button
					type="button"
					class="flex cursor-pointer items-center justify-between rounded border border-border-secondary px-3 py-2 text-left text-[13px] text-text-primary hover:bg-surface-elevated focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
					onclick={() => (pane = { kind: 'storage' })}
				>
					<span>Server storage</span>
					<ChevronRight size={15} class="text-text-secondary" />
				</button>
			</div>
		{/if}

		{#if !authStore.isDevelopment}
			<div class="flex justify-end pt-1">
				<Button variant="secondary" size="sm" onclick={signOut}>Sign out</Button>
			</div>
		{/if}
	</div>
{/if}
