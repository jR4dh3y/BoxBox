<script lang="ts">
	import { onMount } from 'svelte';
	import {
		AlertTriangle,
		ChevronDown,
		ChevronLeft,
		ChevronRight,
		Folder,
		HardDrive,
		HelpCircle,
		Lock,
		Plus,
		RefreshCw,
		Trash2
	} from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import {
		addStorageMount,
		fetchStorageOverview,
		listStorageSubfolders,
		previewTrashPolicy,
		removeStorageMount,
		rescanStorage,
		updateTrashPolicy,
		type MountStatus,
		type StorageOverview,
		type StorageRootInfo,
		type StorageSubfolderEntry,
		type TrashPolicy,
		type TrashPolicyPreview
	} from '#lib/api/storage.js';
	import { accountStore } from '#lib/stores/account.svelte.js';
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import { formatFileSize } from '#lib/utils/format.js';

	let {
		onback,
		onmissingdrive
	}: {
		onback: () => void;
		onmissingdrive: () => void;
	} = $props();

	let view = $state<
		| { kind: 'loading' }
		| { kind: 'error'; message: string }
		| { kind: 'ready'; overview: StorageOverview }
	>({ kind: 'loading' });
	let rescanning = $state(false);
	let announcement = $state<string | null>(null);
	let actionError = $state<string | null>(null);

	let expanded = $state<Record<string, boolean>>({});
	let subfolders = $state<Record<string, StorageSubfolderEntry[]>>({});

	let showAddForm = $state(false);
	let newName = $state('');
	let newPath = $state('');
	let newReadOnly = $state(false);
	let newAutoDiscover = $state(false);
	let adding = $state(false);

	// Per-mount Trash policy editor
	let trashMount = $state<StorageRootInfo | null>(null);
	let policyEnabled = $state(true);
	let policyMaxMB = $state(1024);
	let policyDays = $state(30);
	let policyPreview = $state<TrashPolicyPreview | null>(null);
	let savingPolicy = $state(false);

	async function load() {
		view = { kind: 'loading' };
		actionError = null;
		try {
			const overview = await fetchStorageOverview();
			view = { kind: 'ready', overview };
		} catch (err) {
			view = {
				kind: 'error',
				message: err instanceof Error ? err.message : 'Unable to load server storage.'
			};
		}
	}

	async function handleRescan() {
		if (rescanning) return;
		rescanning = true;
		actionError = null;
		try {
			const res = await rescanStorage();
			view = { kind: 'ready', overview: res.overview };
			announcement = res.summary;
			void browseRequests.changed();
		} catch (err) {
			actionError = err instanceof Error ? err.message : 'Unable to rescan storage.';
		} finally {
			rescanning = false;
		}
	}

	async function toggleExpand(path: string) {
		const next = !expanded[path];
		expanded = { ...expanded, [path]: next };
		if (next && !subfolders[path]) {
			try {
				const res = await listStorageSubfolders(path);
				subfolders = { ...subfolders, [path]: res.entries };
			} catch {
				subfolders = { ...subfolders, [path]: [] };
			}
		}
	}

	async function handleAddMount(event: SubmitEvent) {
		event.preventDefault();
		if (adding) return;
		adding = true;
		actionError = null;
		try {
			await addStorageMount({
				name: newName.trim(),
				path: newPath.trim(),
				readOnly: newReadOnly,
				autoDiscover: newAutoDiscover
			});
			newName = '';
			newPath = '';
			newReadOnly = false;
			newAutoDiscover = false;
			showAddForm = false;
			await load();
			void browseRequests.changed();
			announcement = 'Storage root added and active across browse, search, jobs, and sharing.';
		} catch (err) {
			actionError = err instanceof Error ? err.message : 'Unable to add storage root.';
		} finally {
			adding = false;
		}
	}

	async function handleRemoveMount(name: string) {
		actionError = null;
		try {
			await removeStorageMount(name);
			await load();
			void browseRequests.changed();
			announcement = `Removed GUI storage root "${name}".`;
		} catch (err) {
			actionError = err instanceof Error ? err.message : 'Unable to remove storage root.';
		}
	}

	function openTrashEditor(root: StorageRootInfo) {
		trashMount = root;
		policyEnabled = root.trashPolicy.enabled;
		policyMaxMB = Math.max(0, Math.round(root.trashPolicy.maxBytes / (1024 * 1024)));
		policyDays = root.trashPolicy.retentionDays;
		policyPreview = null;
		void refreshPolicyPreview();
	}

	function currentDraftPolicy(): TrashPolicy {
		return {
			enabled: policyEnabled,
			maxBytes: Math.max(0, Math.round(policyMaxMB)) * 1024 * 1024,
			retentionDays: Math.max(0, Math.round(policyDays))
		};
	}

	async function refreshPolicyPreview() {
		if (!trashMount) return;
		try {
			policyPreview = await previewTrashPolicy(trashMount.name, currentDraftPolicy());
		} catch {
			policyPreview = null;
		}
	}

	async function saveTrashPolicy() {
		if (!trashMount || savingPolicy) return;
		savingPolicy = true;
		actionError = null;
		try {
			await updateTrashPolicy(trashMount.name, currentDraftPolicy());
			announcement = `Updated Trash policy for ${trashMount.name}.`;
			trashMount = null;
			await load();
		} catch (err) {
			actionError = err instanceof Error ? err.message : 'Unable to save Trash policy.';
		} finally {
			savingPolicy = false;
		}
	}

	function statusLabel(status: MountStatus): string {
		switch (status) {
			case 'available':
				return 'Available';
			case 'read_only':
				return 'Read only';
			case 'permission_denied':
				return 'Permission denied';
			default:
				return 'Unavailable';
		}
	}

	function sourceBadge(root: StorageRootInfo): string {
		if (root.source === 'yaml') return 'Managed by YAML';
		if (root.source === 'env') return 'Managed by environment';
		return 'Managed in GUI';
	}

	onMount(() => {
		void load();
	});

	$effect(() => {
		void accountStore.storageRevision;
		if (accountStore.storageRevision > 0) void load();
	});
</script>

<div class="flex flex-col gap-3 py-1">
	<div class="flex items-center justify-between gap-2 border-b border-border-secondary pb-2">
		<div class="flex items-center gap-2">
			<button
				type="button"
				class="flex h-7 w-7 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
				aria-label={trashMount ? 'Back to Server storage' : 'Back to Account'}
				onclick={() => {
					if (trashMount) trashMount = null;
					else onback();
				}}
			>
				<ChevronLeft size={16} />
			</button>
			<h3 class="m-0 text-sm font-medium text-text-primary">
				{trashMount ? `${trashMount.name} · Trash` : 'Server storage'}
			</h3>
		</div>
		{#if !trashMount}
			<div class="flex items-center gap-1.5">
				<Button variant="secondary" size="sm" onclick={() => (showAddForm = !showAddForm)}>
					<Plus size={13} />
					Add folder
				</Button>
				<Button
					variant="secondary"
					size="sm"
					disabled={rescanning}
					onclick={() => void handleRescan()}
				>
					<RefreshCw size={13} class={rescanning ? 'animate-spin' : ''} />
					{rescanning ? 'Rescanning…' : 'Rescan'}
				</Button>
			</div>
		{/if}
	</div>

	{#if announcement}
		<p
			class="m-0 rounded bg-surface-secondary px-2.5 py-1.5 text-xs text-text-primary"
			role="status"
		>
			{announcement}
		</p>
	{/if}
	{#if actionError}
		<p class="m-0 text-xs text-danger" role="alert">{actionError}</p>
	{/if}

	{#if trashMount}
		<div class="flex flex-col gap-3 rounded border border-border-secondary p-3">
			<label class="flex items-center gap-2 text-[13px] text-text-primary">
				<input
					type="checkbox"
					class="accent-accent"
					bind:checked={policyEnabled}
					onchange={() => void refreshPolicyPreview()}
				/>
				<span>Keep deleted items in bounded Trash for {trashMount.name}</span>
			</label>
			<div class="grid gap-2.5 sm:grid-cols-2">
				<label class="flex flex-col gap-1 text-xs text-text-secondary">
					<span>Byte budget (MiB)</span>
					<input
						type="number"
						min="0"
						step="1"
						disabled={!policyEnabled}
						bind:value={policyMaxMB}
						onchange={() => void refreshPolicyPreview()}
						class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
					/>
				</label>
				<label class="flex flex-col gap-1 text-xs text-text-secondary">
					<span>Retention (days)</span>
					<input
						type="number"
						min="0"
						max="3650"
						step="1"
						disabled={!policyEnabled}
						bind:value={policyDays}
						onchange={() => void refreshPolicyPreview()}
						class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
					/>
				</label>
			</div>

			{#if policyPreview}
				<div class="rounded bg-surface-secondary p-2.5 text-xs text-text-secondary" role="status">
					<div class="font-medium text-text-primary">Preview of affected items</div>
					<p class="m-0 mt-1">
						Currently retained: {policyPreview.currentItems} items ({formatFileSize(
							policyPreview.currentBytes
						)}).
						{#if policyPreview.evictedItems > 0}
							Saving this policy will permanently remove {policyPreview.evictedItems} item{policyPreview.evictedItems ===
							1
								? ''
								: 's'} ({formatFileSize(policyPreview.evictedBytes)}) and keep {policyPreview.remainingItems}.
						{:else}
							No retained items will be evicted.
						{/if}
					</p>
				</div>
			{/if}

			<div class="flex justify-end gap-2">
				<Button variant="secondary" size="sm" onclick={() => (trashMount = null)}>Cancel</Button>
				<Button
					variant="primary"
					size="sm"
					disabled={savingPolicy}
					onclick={() => void saveTrashPolicy()}
				>
					{#if savingPolicy}<Spinner size="sm" />{/if}
					Save Trash policy
				</Button>
			</div>
		</div>
	{:else}
		{#if showAddForm}
			<form
				class="flex flex-col gap-2.5 rounded border border-border-secondary p-3"
				onsubmit={handleAddMount}
			>
				<div class="grid gap-2.5 sm:grid-cols-2">
					<label class="flex flex-col gap-1 text-xs text-text-secondary">
						<span>Name</span>
						<input
							type="text"
							required
							placeholder="Backups"
							bind:value={newName}
							class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
						/>
					</label>
					<label class="flex flex-col gap-1 text-xs text-text-secondary">
						<span>Server path</span>
						<input
							type="text"
							required
							placeholder="/srv/backups"
							bind:value={newPath}
							class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
						/>
					</label>
				</div>
				<div class="flex flex-wrap gap-4 text-xs text-text-primary">
					<label class="flex items-center gap-1.5">
						<input type="checkbox" class="accent-accent" bind:checked={newReadOnly} />
						<span>Read only</span>
					</label>
					<label class="flex items-center gap-1.5">
						<input type="checkbox" class="accent-accent" bind:checked={newAutoDiscover} />
						<span>Auto-discover nested mounts</span>
					</label>
				</div>
				<div class="flex justify-end gap-2">
					<Button variant="secondary" size="sm" onclick={() => (showAddForm = false)}>
						Cancel
					</Button>
					<Button variant="primary" size="sm" type="submit" disabled={adding}>
						{#if adding}<Spinner size="sm" />{/if}
						Save root
					</Button>
				</div>
			</form>
		{/if}

		{#if view.kind === 'loading'}
			<div class="flex justify-center py-6"><Spinner /></div>
		{:else if view.kind === 'error'}
			<p class="m-0 text-[13px] text-danger" role="alert">{view.message}</p>
		{:else}
			<div class="flex flex-wrap items-center justify-between gap-2 text-xs text-text-secondary">
				<span>Checked as {view.overview.checkedAs}</span>
				{#if view.overview.nasEnabled}
					<span>NAS identity mapping managed by operator config</span>
				{/if}
			</div>

			{#if view.overview.conflicts.length > 0}
				<div
					class="flex flex-col gap-1 rounded border border-warning/40 bg-surface-secondary p-2.5 text-xs"
					role="alert"
				>
					<div class="flex items-center gap-1.5 font-medium text-text-primary">
						<AlertTriangle size={14} class="text-warning" />
						Configuration conflicts detected
					</div>
					{#each view.overview.conflicts as conflict (`${conflict.kind}:${conflict.key}`)}
						<p class="m-0 text-text-secondary">{conflict.message}</p>
					{/each}
				</div>
			{/if}

			{#if view.overview.roots.length === 0}
				<p class="m-0 py-3 text-[13px] text-text-secondary">
					No authorized storage roots are currently available.
				</p>
			{:else}
				<ul
					class="m-0 list-none divide-y divide-border-secondary rounded border border-border-secondary p-0"
				>
					{#each view.overview.roots as root (root.name)}
						<li class="flex flex-col px-3 py-2.5">
							<div class="flex items-start justify-between gap-2">
								<div class="flex min-w-0 items-start gap-2">
									<button
										type="button"
										class="mt-0.5 flex h-5 w-5 shrink-0 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated"
										aria-label={expanded[root.name]
											? `Collapse ${root.name}`
											: `Expand ${root.name}`}
										onclick={() => void toggleExpand(root.name)}
									>
										{#if expanded[root.name]}
											<ChevronDown size={13} />
										{:else}
											<ChevronRight size={13} />
										{/if}
									</button>
									<HardDrive size={15} class="mt-0.5 shrink-0 text-text-secondary" />
									<div class="min-w-0">
										<div class="flex flex-wrap items-center gap-1.5">
											<span class="text-[13px] font-medium text-text-primary">{root.name}</span>
											<span
												class="rounded bg-surface-tertiary px-1.5 py-0.5 text-[11px] text-text-secondary"
											>
												{statusLabel(root.status)}
											</span>
											<span class="inline-flex items-center gap-1 text-[11px] text-text-muted">
												{#if root.locked}<Lock size={10} />{/if}
												{sourceBadge(root)}
											</span>
										</div>
										<div class="truncate font-mono text-[11px] text-text-muted">{root.path}</div>
										{#if root.statusReason}
											<div class="mt-0.5 text-xs text-text-secondary">{root.statusReason}</div>
										{/if}
										{#if root.configHint}
											<div class="mt-0.5 text-[11px] text-text-muted">{root.configHint}</div>
										{/if}
									</div>
								</div>
								<div class="flex shrink-0 items-center gap-1.5">
									<Button variant="secondary" size="sm" onclick={() => openTrashEditor(root)}>
										Trash
									</Button>
									{#if !root.locked}
										<button
											type="button"
											class="flex h-7 w-7 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-danger"
											aria-label={`Remove ${root.name}`}
											onclick={() => void handleRemoveMount(root.name)}
										>
											<Trash2 size={14} />
										</button>
									{/if}
								</div>
							</div>

							{#if expanded[root.name]}
								<div class="mt-2 ml-7 border-l border-border-secondary pl-3">
									{#if !subfolders[root.name]}
										<div class="py-1 text-xs text-text-secondary">Loading subfolders…</div>
									{:else if subfolders[root.name].length === 0}
										<div class="py-1 text-xs text-text-muted">No subfolders.</div>
									{:else}
										<ul class="m-0 list-none space-y-1 p-0">
											{#each subfolders[root.name] as sub (sub.path)}
												<li class="flex items-center justify-between gap-2 text-xs">
													<span class="flex min-w-0 items-center gap-1.5 text-text-primary">
														<Folder size={13} class="shrink-0 text-text-secondary" />
														<span class="truncate">{sub.name}</span>
													</span>
													<span class="shrink-0 text-text-secondary">
														{statusLabel(sub.status)}
													</span>
												</li>
											{/each}
										</ul>
									{/if}
								</div>
							{/if}
						</li>
					{/each}
				</ul>
			{/if}
		{/if}

		<!-- Always show Missing a drive? even for an empty list -->
		<div class="border-t border-border-secondary pt-2">
			<button
				type="button"
				class="flex w-full cursor-pointer items-center justify-between rounded px-2.5 py-2 text-left text-[13px] text-text-primary hover:bg-surface-elevated focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
				onclick={onmissingdrive}
			>
				<span class="flex items-center gap-2">
					<HelpCircle size={15} class="text-text-secondary" />
					<span>Missing a drive?</span>
				</span>
				<ChevronRight size={15} class="text-text-secondary" />
			</button>
		</div>
	{/if}
</div>
