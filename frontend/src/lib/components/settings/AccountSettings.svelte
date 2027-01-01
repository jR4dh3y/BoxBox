<script lang="ts">
	import ConfirmDialog from '#lib/components/ui/ConfirmDialog.svelte';
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import {
		FolderKey,
		LogOut,
		MonitorSmartphone,
		HardDrive,
		AlertTriangle,
		ChevronRight,
		Plus,
		Users
	} from 'lucide-svelte';
	import { authStore } from '#lib/stores/auth.svelte.js';
	import type { ProfileArt } from '#lib/api/profile.js';
	import { profileArtStore } from '#lib/settings/profileArt.svelte.js';
	import ProfileEditorPane from './ProfileEditorPane.svelte';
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
	import ProfileCover from '../onboarding/ProfileCover.svelte';
	import PersonAvatar from '../onboarding/PersonAvatar.svelte';
	import SwitchAccountPane from './SwitchAccountPane.svelte';
	import MyAccessPane from './MyAccessPane.svelte';
	import SessionsPane from './SessionsPane.svelte';
	import PersonEditorPane from './PersonEditorPane.svelte';
	import ServerStoragePane from './ServerStoragePane.svelte';
	import MissingDrivePane from './MissingDrivePane.svelte';
	import SettingsHeader from './SettingsHeader.svelte';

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
		| { kind: 'profile'; art: ProfileArt }
		| { kind: 'my-access' }
		| { kind: 'sessions' }
		| { kind: 'add-person' }
		| { kind: 'edit-person'; person: PersonSummary }
		| { kind: 'storage' }
		| { kind: 'missing-drive' };

	let pane = $state<AccountPane>({ kind: 'root' });
	const art = $derived(profileArtStore.art);
	const loadingArt = $derived(profileArtStore.isLoading);
	let signingOut = $state(false);
	let hasUnsavedGrants = $state(false);
	let people = $state<PersonSummary[]>([]);
	let pendingInvites = $state<InviteSummary[]>([]);
	let loadingPeople = $state(false);
	let migrating = $state(false);
	let error = $state<string | null>(null);

	const actions = [
		{ id: 'my-access', icon: FolderKey, label: 'My access', shortLabel: 'My access' },
		{
			id: 'sessions',
			icon: MonitorSmartphone,
			label: 'Devices',
			shortLabel: 'Devices'
		},
		{ id: 'storage', icon: HardDrive, label: 'Server storage', shortLabel: 'Storage' }
	] as const;
	const shortcuts = $derived(
		actions.filter((item) =>
			item.id === 'storage'
				? accountStore.isOwner
				: item.id === 'my-access' || !authStore.isDevelopment
		)
	);

	const fallbackUsername = currentUsername();
	const displayName = $derived(
		accountStore.me?.displayName || accountStore.me?.username || fallbackUsername || 'Account'
	);
	const ownerMigration = $derived(accountStore.me?.ownerMigration);
	const otherPeople = $derived(
		people.filter((person) => person.username !== accountStore.me?.username)
	);

	function loadProfile() {
		void profileArtStore.load();
	}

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

	let confirmingDiscard = $state(false);

	function goBackToRoot() {
		if (hasUnsavedGrants) confirmingDiscard = true;
		else leavePane();
	}

	function leavePane() {
		confirmingDiscard = false;
		hasUnsavedGrants = false;
		pane = { kind: 'root' };
	}

	function handleKeydown(event: KeyboardEvent) {
		if (
			event.key !== 'Escape' ||
			(event.target instanceof Element && event.target.closest('dialog[open]')) ||
			pane.kind === 'root' ||
			event.defaultPrevented ||
			event.target instanceof HTMLOptionElement
		)
			return;
		event.preventDefault();
		event.stopPropagation();
		if (pane.kind === 'missing-drive') {
			pane = { kind: 'storage' };
			return;
		}
		goBackToRoot();
	}

	async function signOut() {
		if (signingOut) return;
		signingOut = true;
		if (await authStore.logout()) await goto(resolve('login'));
		else signingOut = false;
	}

	function folderCountLabel(person: PersonSummary): string {
		if (person.role === 'owner') return 'Owner';
		const n = person.grants.length;
		if (n === 0) return 'No folders';
		return `${n} ${n === 1 ? 'folder' : 'folders'}`;
	}

	onMount(() => {
		void loadProfile();
		if (!authStore.isDevelopment) {
			void loadAccountData();
		} else {
			void accountStore.load().then(() => loadPeople());
		}
	});
</script>

<svelte:window onkeydowncapture={handleKeydown} />
{#if confirmingDiscard}
	<ConfirmDialog
		question="Discard unsaved folder access changes?"
		action="Discard"
		oncancel={() => (confirmingDiscard = false)}
		onconfirm={leavePane}
	/>
{/if}

{#key pane.kind}
	{#if pane.kind === 'root'}
		<div class="flex h-full flex-col">
			<SettingsHeader title="Account" />
			<div
				class="min-h-0 flex-1 overflow-y-auto px-4 pt-4 motion-safe:animate-fade-in sm:px-8 sm:pt-1 lg:px-11"
			>
				{@render paneContent()}
			</div>
		</div>
	{:else}
		<div
			class="h-full overflow-y-auto px-4 motion-safe:animate-fade-in sm:px-8 lg:px-11 {pane.kind ===
			'profile'
				? ''
				: 'pb-6'}"
		>
			{@render paneContent()}
		</div>
	{/if}
{/key}

{#snippet paneContent()}
	{#if pane.kind === 'profile'}
		<ProfileEditorPane
			name={accountStore.me?.username || displayName}
			{displayName}
			avatar={accountStore.me?.avatar}
			art={pane.art}
			onback={goBackToRoot}
			onsaved={({ art: nextArt, displayName: nextName, avatar: nextAvatar }) => {
				profileArtStore.set(nextArt);
				const me = accountStore.me;
				if (me && (me.displayName !== nextName || (me.avatar ?? '') !== nextAvatar)) {
					accountStore.me = { ...me, displayName: nextName, avatar: nextAvatar || undefined };
					if (!me.isDevelopment && me.username) {
						rememberIdentity({
							serverOrigin: currentOrigin(),
							serverName: me.serverName || 'Home server',
							username: me.username,
							displayName: nextName,
							role: me.role,
							lastUsedAt: new Date().toISOString()
						});
					}
					if (accountStore.isOwner) void loadPeople();
				}
				if (pane.kind === 'profile') goBackToRoot();
			}}
		/>
	{:else if pane.kind === 'switch'}
		<SwitchAccountPane
			photo={art?.photo}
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
		<div class="flex min-h-full flex-col gap-3">
			<div>
				<ProfileCover
					name={accountStore.me?.username || displayName}
					avatar={accountStore.me?.avatar}
					{art}
					loading={loadingArt}
					onedit={() => {
						if (art) pane = { kind: 'profile', art };
					}}
				/>
				{#if profileArtStore.current.kind === 'failed'}
					<div class="mb-2 flex items-center gap-2 text-xs text-text-secondary" role="alert">
						Couldn’t load profile photos.
						<Button variant="secondary" size="sm" onclick={loadProfile}>Retry</Button>
					</div>
				{/if}
				<div class="flex items-center justify-between gap-3 px-1">
					<div
						class="min-w-0 flex-1 truncate text-xl font-semibold tracking-tight text-text-primary"
					>
						{displayName}
					</div>
					{#if !authStore.isDevelopment}
						<Button variant="secondary" size="sm" onclick={() => (pane = { kind: 'switch' })}>
							Switch account
						</Button>
					{/if}
				</div>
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

			<div class="grid auto-cols-fr grid-flow-col gap-2">
				{#each shortcuts as shortcut (shortcut.id)}
					{@const Icon = shortcut.icon}
					<button
						type="button"
						aria-label={shortcut.label}
						title={shortcut.label}
						class="flex min-h-11 cursor-pointer flex-col items-center justify-center gap-2 rounded-xl bg-surface-primary py-3 text-xs font-medium transition-colors hover:bg-surface-elevated sm:h-[72px] sm:text-[13px]"
						onclick={() => (pane = { kind: shortcut.id })}
					>
						<Icon size={20} class="text-accent" />{shortcut.shortLabel}
					</button>
				{/each}
			</div>
			{#if accountStore.isOwner}
				{#if loadingPeople}
					<div class="flex justify-center py-3"><Spinner /></div>
				{:else if otherPeople.length === 0 && pendingInvites.length === 0}
					<div
						class="flex items-center justify-between gap-3 rounded-xl bg-surface-primary px-4 py-3"
					>
						<span class="flex items-center gap-2.5 text-sm font-medium text-text-primary">
							<Users size={18} class="shrink-0 text-accent" />
							People
						</span>
						<Button variant="secondary" size="sm" onclick={() => (pane = { kind: 'add-person' })}>
							<Plus size={13} />
							Add person
						</Button>
					</div>
				{:else}
					<div class="flex flex-col gap-2 pt-1">
						<div class="flex items-center justify-between gap-2">
							<h4 class="m-0 text-[15px] font-semibold text-text-primary">People</h4>
							<Button variant="secondary" size="sm" onclick={() => (pane = { kind: 'add-person' })}>
								<Plus size={13} />
								Add person
							</Button>
						</div>
						<div
							class="flex flex-col divide-y divide-border-secondary overflow-hidden rounded-xl bg-surface-primary"
						>
							{#each people as person (person.username)}
								<button
									type="button"
									class="flex cursor-pointer items-center justify-between gap-2 px-3 py-2.5 text-left hover:bg-surface-elevated focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
									onclick={() => (pane = { kind: 'edit-person', person })}
								>
									<PersonAvatar
										size={32}
										name={person.username}
										avatar={person.avatar}
										photo={person.username === accountStore.me?.username ? art?.photo : undefined}
									/>
									<span class="min-w-0 flex-1 truncate text-[13px] text-text-primary">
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
								<div class="flex items-center justify-between gap-2 px-3 py-2.5 text-[13px]">
									<PersonAvatar size={32} name={inv.username || inv.displayName} />
									<span class="min-w-0 flex-1 truncate text-text-primary">{inv.displayName}</span>
									<span class="flex shrink-0 items-center gap-2 text-xs text-text-secondary">
										<span>Pending</span>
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
					</div>
				{/if}
			{/if}

			{#if !authStore.isDevelopment}
				<div
					class="sticky bottom-0 mt-auto flex justify-end bg-surface-secondary pt-3 pb-4 sm:pb-5"
				>
					<button
						type="button"
						class="inline-flex h-10 cursor-pointer items-center gap-2 rounded-md bg-red-400/10 px-5 text-sm font-medium text-red-300 transition-colors hover:bg-red-400/20 disabled:opacity-60"
						disabled={signingOut}
						onclick={signOut}
					>
						<LogOut size={16} />{signingOut ? 'Signing out…' : 'Sign out'}
					</button>
				</div>
			{/if}
		</div>
	{/if}
{/snippet}
