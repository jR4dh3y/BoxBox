<script lang="ts">
	/**
	 * ShareModal - separate People (direct user sharing) and Link (anonymous share links) tabs.
	 */
	import { Button, Modal, Select, Spinner } from '#lib/components/ui/index.js';
	import ShareLinkList from '#lib/components/ShareLinkList.svelte';
	import { type FileInfo, type SharePermissionInput, type ShareRecord } from '#lib/api/index.js';
	import { createShare, listShares } from '#lib/api/shareManagement.js';
	import {
		listDirectSharesForPath,
		listShareRecipients,
		revokeDirectShare,
		shareWithPerson,
		updateDirectShare,
		type DirectShareRecord,
		type GrantLevel,
		type ShareRecipientOption
	} from '#lib/api/people.js';
	import { offersDeleteOnExpiry } from '#lib/utils/shareAccess.js';
	import { shareStatusStore } from '#lib/stores/shareStatus.svelte.js';

	interface Props {
		open?: boolean;
		item?: FileInfo | null;
		/** The item's mount is read-only, so writes and delete-on-expiry are disabled. */
		readOnly: boolean;
		onclose?: () => void;
	}

	let { open = false, item = null, readOnly, onclose }: Props = $props();

	type ShareTab = 'people' | 'link';
	type FolderAccess = 'view' | 'upload' | 'upload-delete' | 'full';

	const ACCESS_OPTIONS: Array<{ value: FolderAccess; label: string }> = [
		{ value: 'view', label: 'View only' },
		{ value: 'upload', label: 'Upload only' },
		{ value: 'upload-delete', label: 'Upload + delete' },
		{ value: 'full', label: 'Full access' }
	];
	const EXPIRY_OPTIONS = [
		{ value: '0', label: 'Never' },
		{ value: '3600', label: '1 hour' },
		{ value: '86400', label: '1 day' },
		{ value: '604800', label: '7 days' },
		{ value: '2592000', label: '30 days' }
	];
	const labelClass = 'mb-1.5 block text-[13px] text-text-secondary';

	let tab = $state<ShareTab>('people');

	// Link state
	let shares = $state<ShareRecord[]>([]);
	let loadingLinks = $state(false);
	let creatingLink = $state(false);
	let linkError = $state<string | null>(null);
	let access = $state<FolderAccess>('view');
	let expiry = $state('0');
	let maxUploadMB = $state<number | undefined>(undefined);
	let deleteOnExpiry = $state(false);
	let createdId = $state<string | null>(null);

	// People state
	let recipients = $state<ShareRecipientOption[]>([]);
	let directShares = $state<DirectShareRecord[]>([]);
	let loadingPeople = $state(false);
	let savingPerson = $state(false);
	let peopleError = $state<string | null>(null);
	let selectedPerson = $state('');
	let personLevel = $state<GrantLevel>('view');

	const itemShares = $derived(item ? shares.filter((share) => share.path === item.path) : []);
	const allowsUpload = $derived(item?.isDir === true && access !== 'view');
	const expiresInSeconds = $derived(expiry === '0' ? undefined : Number(expiry));
	const canDeleteOnExpiry = $derived(
		item !== null && offersDeleteOnExpiry({ isDir: item.isDir, readOnly, expiresInSeconds })
	);
	const availableRecipients = $derived(
		recipients.filter((r) => !directShares.some((ds) => ds.recipient === r.username))
	);

	$effect(() => {
		if (open && item) {
			tab = 'people';
			access = 'view';
			expiry = '0';
			maxUploadMB = undefined;
			deleteOnExpiry = false;
			createdId = null;
			linkError = null;
			peopleError = null;
			selectedPerson = '';
			personLevel = 'view';
			void loadShares();
			void loadPeopleData(item.path);
		}
	});

	async function loadShares() {
		loadingLinks = true;
		try {
			shares = (await listShares()).shares;
		} catch (err) {
			linkError = err instanceof Error ? err.message : 'Unable to load share links.';
		} finally {
			loadingLinks = false;
		}
	}

	async function loadPeopleData(path: string) {
		loadingPeople = true;
		peopleError = null;
		try {
			const [peopleRes, sharesRes] = await Promise.all([
				listShareRecipients(),
				listDirectSharesForPath(path)
			]);
			recipients = peopleRes.people;
			directShares = sharesRes.shares;
			if (!selectedPerson && peopleRes.people.length > 0) {
				const firstFree = peopleRes.people.find(
					(p) => !sharesRes.shares.some((ds) => ds.recipient === p.username)
				);
				selectedPerson = firstFree?.username ?? '';
			}
		} catch (err) {
			peopleError = err instanceof Error ? err.message : 'Unable to load people.';
		} finally {
			loadingPeople = false;
		}
	}

	async function handleShareWithPerson() {
		if (!item || !selectedPerson || savingPerson) return;
		savingPerson = true;
		peopleError = null;
		try {
			await shareWithPerson({
				path: item.path,
				recipient: selectedPerson,
				level: readOnly ? 'view' : personLevel
			});
			selectedPerson = '';
			await loadPeopleData(item.path);
		} catch (err) {
			peopleError = err instanceof Error ? err.message : 'Unable to share with this person.';
		} finally {
			savingPerson = false;
		}
	}

	async function handleChangePersonLevel(ds: DirectShareRecord, nextLevel: GrantLevel) {
		if (!item || savingPerson) return;
		savingPerson = true;
		peopleError = null;
		try {
			await updateDirectShare(ds.id, { level: readOnly ? 'view' : nextLevel });
			await loadPeopleData(item.path);
		} catch (err) {
			peopleError = err instanceof Error ? err.message : 'Unable to update access.';
		} finally {
			savingPerson = false;
		}
	}

	async function handleRemovePerson(ds: DirectShareRecord) {
		if (!item || savingPerson) return;
		savingPerson = true;
		peopleError = null;
		try {
			await revokeDirectShare(ds.id);
			directShares = directShares.filter((existing) => existing.id !== ds.id);
		} catch (err) {
			peopleError = err instanceof Error ? err.message : 'Unable to remove access.';
		} finally {
			savingPerson = false;
		}
	}

	async function handleCreateLink() {
		if (!item || creatingLink) return;
		if (allowsUpload && maxUploadMB !== undefined) {
			if (!Number.isSafeInteger(maxUploadMB) || maxUploadMB < 1) {
				linkError = 'Max upload must be a whole number of MB.';
				return;
			}
		}
		creatingLink = true;
		linkError = null;
		try {
			const permissions: SharePermissionInput | undefined = item.isDir
				? {
						view: true,
						download: true,
						upload: access !== 'view',
						delete: access === 'upload-delete' || access === 'full',
						manage: access === 'full'
					}
				: undefined;
			const created = await createShare(item.path, {
				...(permissions ? { permissions } : {}),
				...(allowsUpload && maxUploadMB !== undefined
					? { maxUploadBytes: maxUploadMB * 1024 * 1024 }
					: {}),
				...(expiresInSeconds !== undefined ? { expiresInSeconds } : {}),
				...(canDeleteOnExpiry && deleteOnExpiry ? { deleteOnExpiry: true } : {})
			});
			createdId = created.id;
			shareStatusStore.refresh(item.path);
			shares = [{ ...created, path: item.path }, ...shares];
			await loadShares();
		} catch (err) {
			linkError = err instanceof Error ? err.message : 'Unable to create share link.';
		} finally {
			creatingLink = false;
		}
	}

	function handleRevoked(share: ShareRecord) {
		shares = shares.filter((existing) => existing.id !== share.id);
	}
</script>

<Modal {open} title={item ? `Share ${item.name}` : 'Share'} {onclose}>
	{#if item}
		<div
			class="mb-4 flex gap-1 rounded border border-border-secondary bg-surface-secondary p-1"
			role="tablist"
			aria-label="Share method"
		>
			<button
				type="button"
				role="tab"
				aria-selected={tab === 'people'}
				class="flex-1 cursor-pointer rounded px-3 py-1.5 text-xs font-medium transition-colors {tab ===
				'people'
					? 'bg-selection text-white'
					: 'text-text-secondary hover:text-text-primary'}"
				onclick={() => (tab = 'people')}
			>
				People
			</button>
			<button
				type="button"
				role="tab"
				aria-selected={tab === 'link'}
				class="flex-1 cursor-pointer rounded px-3 py-1.5 text-xs font-medium transition-colors {tab ===
				'link'
					? 'bg-selection text-white'
					: 'text-text-secondary hover:text-text-primary'}"
				onclick={() => (tab = 'link')}
			>
				Link
			</button>
		</div>

		{#if tab === 'people'}
			{#if peopleError}
				<p class="m-0 mb-3 text-[13px] text-danger" role="alert">{peopleError}</p>
			{/if}

			{#if loadingPeople}
				<div class="flex justify-center py-4"><Spinner /></div>
			{:else}
				{#if directShares.length > 0}
					<div class="mb-4">
						<div class="mb-1.5 text-xs font-medium text-text-secondary">People with access</div>
						<ul
							class="m-0 list-none divide-y divide-border-secondary rounded border border-border-secondary p-0"
						>
							{#each directShares as ds (ds.id)}
								<li class="flex items-center justify-between gap-2 px-3 py-2 text-[13px]">
									<span class="min-w-0 truncate font-medium text-text-primary">{ds.recipient}</span>
									<div class="flex shrink-0 items-center gap-1.5">
										<select
											value={ds.level}
											aria-label={`Change access for ${ds.recipient}`}
											disabled={savingPerson}
											onchange={(e) =>
												void handleChangePersonLevel(
													ds,
													e.currentTarget.value === 'edit' ? 'edit' : 'view'
												)}
											class="h-7 rounded border border-border-primary bg-surface-secondary px-1.5 text-xs text-text-primary"
										>
											<option value="view">View only</option>
											<option value="edit" disabled={readOnly}>Can edit</option>
										</select>
										<Button
											variant="secondary"
											size="sm"
											disabled={savingPerson}
											onclick={() => void handleRemovePerson(ds)}
										>
											Remove access
										</Button>
									</div>
								</li>
							{/each}
						</ul>
					</div>
				{/if}

				{#if availableRecipients.length === 0}
					<p class="m-0 text-[13px] text-text-secondary">
						{recipients.length === 0
							? 'No other people exist on this server yet. Add someone in Settings → Account → People.'
							: 'Everyone on this server already has direct access to this item.'}
					</p>
				{:else}
					<div class="grid gap-3 sm:grid-cols-2">
						<div>
							<label for="share-person" class={labelClass}>Person</label>
							<select
								id="share-person"
								bind:value={selectedPerson}
								class="h-8 w-full rounded border border-border-primary bg-surface-secondary px-2 text-sm text-text-primary focus:border-border-focus focus:outline-none"
							>
								<option value="">Choose a person…</option>
								{#each availableRecipients as person (person.username)}
									<option value={person.username}>
										{person.displayName} ({person.username})
									</option>
								{/each}
							</select>
						</div>
						<div>
							<label for="share-person-level" class={labelClass}>Access</label>
							<select
								id="share-person-level"
								bind:value={personLevel}
								class="h-8 w-full rounded border border-border-primary bg-surface-secondary px-2 text-sm text-text-primary focus:border-border-focus focus:outline-none"
							>
								<option value="view">View only</option>
								<option value="edit" disabled={readOnly}>
									Can edit{readOnly ? ' (read-only)' : ''}
								</option>
							</select>
						</div>
					</div>
				{/if}
			{/if}
		{:else}
			{#if linkError}
				<p class="m-0 mb-3 text-[13px] text-danger" role="alert">{linkError}</p>
			{/if}

			{#if loadingLinks && shares.length === 0}
				<div class="mb-4 flex justify-center py-3"><Spinner /></div>
			{:else if itemShares.length > 0}
				<div class="mb-4 overflow-hidden rounded border border-border-primary">
					<ShareLinkList
						shares={itemShares}
						showAccess={item.isDir}
						highlightId={createdId}
						onrevoked={handleRevoked}
					/>
				</div>
			{/if}

			<div class="grid gap-3 {item.isDir ? 'grid-cols-2' : ''}">
				{#if item.isDir}
					<div>
						<label for="share-access" class={labelClass}>Access</label>
						<Select id="share-access" options={ACCESS_OPTIONS} bind:value={access} />
					</div>
				{/if}
				<div>
					<label for="share-expiry" class={labelClass}>Expires</label>
					<Select
						id="share-expiry"
						options={EXPIRY_OPTIONS}
						bind:value={expiry}
						onchange={(value) => {
							if (value === '0') deleteOnExpiry = false;
						}}
					/>
				</div>
			</div>

			{#if canDeleteOnExpiry}
				<label class="mt-3 flex items-start gap-2 text-[13px] text-text-primary">
					<input type="checkbox" class="mt-0.5 accent-accent" bind:checked={deleteOnExpiry} />
					<span>
						Delete file when share expires
						<span class="block text-text-muted">
							The file is permanently deleted unless it changed or another active link shares it.
						</span>
					</span>
				</label>
			{/if}

			{#if allowsUpload}
				<div class="mt-3">
					<label for="share-upload-limit" class={labelClass}>Max upload per file (MB)</label>
					<input
						id="share-upload-limit"
						type="number"
						min="1"
						step="1"
						bind:value={maxUploadMB}
						placeholder="Server limit"
						class="h-8 w-full rounded border border-border-primary bg-surface-secondary px-3 text-sm text-text-primary placeholder:text-text-muted focus:border-border-focus focus:outline-none"
					/>
				</div>
			{/if}
		{/if}
	{/if}

	{#snippet footer()}
		{#if tab === 'people'}
			<Button
				variant="primary"
				disabled={!item || !selectedPerson || savingPerson}
				onclick={() => void handleShareWithPerson()}
			>
				{#if savingPerson}<Spinner size="sm" />{/if}
				Share with person
			</Button>
		{:else}
			<Button
				variant="primary"
				disabled={!item || creatingLink}
				onclick={() => void handleCreateLink()}
			>
				{#if creatingLink}<Spinner size="sm" />{/if}
				Create link
			</Button>
		{/if}
	{/snippet}
</Modal>
