<script lang="ts">
	/** Step: review configured server storage and optionally add a folder mount. */
	import { onMount } from 'svelte';
	import { FolderPlus, HardDrive, RefreshCw } from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import {
		addStorageMount,
		fetchStorageOverview,
		rescanStorage,
		type StorageOverview
	} from '#lib/api/storage.js';
	import { browseRequests } from '#lib/browse/requests.svelte.js';

	let overview = $state<StorageOverview | null>(null);
	let loading = $state(true);
	let rescanning = $state(false);
	let loadError = $state<string | null>(null);

	let adding = $state(false);
	let name = $state('');
	let path = $state('');
	let readOnly = $state(false);
	let submitting = $state(false);
	let formError = $state<string | null>(null);

	async function load() {
		loading = true;
		loadError = null;
		try {
			overview = await fetchStorageOverview();
		} catch (err) {
			loadError = err instanceof Error ? err.message : 'Unable to load server storage.';
		} finally {
			loading = false;
		}
	}

	async function handleRescan() {
		if (rescanning) return;
		rescanning = true;
		loadError = null;
		try {
			const res = await rescanStorage();
			overview = res.overview;
			void browseRequests.changed();
		} catch (err) {
			loadError = err instanceof Error ? err.message : 'Unable to rescan storage.';
		} finally {
			rescanning = false;
		}
	}

	async function handleAddMount(event: SubmitEvent) {
		event.preventDefault();
		if (submitting) return;
		formError = null;
		const cleanName = name.trim();
		const cleanPath = path.trim();
		if (!cleanName || !cleanPath) {
			formError = 'Enter both a display name and an absolute server path.';
			return;
		}
		submitting = true;
		try {
			await addStorageMount({
				name: cleanName,
				path: cleanPath,
				readOnly,
				autoDiscover: false,
				kind: 'drive'
			});
			name = '';
			path = '';
			readOnly = false;
			adding = false;
			await load();
			void browseRequests.changed();
		} catch (err) {
			formError = err instanceof Error ? err.message : 'Unable to add storage folder.';
		} finally {
			submitting = false;
		}
	}

	function statusLabel(status: string): string {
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

	onMount(() => {
		void load();
	});
</script>

<div class="flex flex-col gap-4">
	<div class="flex items-start justify-between gap-3">
		<div>
			<h2 class="m-0 text-lg font-semibold text-text-primary">Server storage</h2>
			<p class="mt-1 mb-0 text-[13px] text-text-secondary">
				Review the folders mounted on this server or add another path.
			</p>
		</div>
		<div class="flex shrink-0 items-center gap-1.5">
			<Button variant="secondary" size="sm" onclick={() => (adding = !adding)}>
				<FolderPlus size={14} />
				{adding ? 'Hide form' : 'Add folder'}
			</Button>
			<Button variant="ghost" size="sm" disabled={rescanning} onclick={handleRescan}>
				<RefreshCw size={14} class={rescanning ? 'animate-spin' : ''} />
				Rescan
			</Button>
		</div>
	</div>

	{#if adding}
		<form
			onsubmit={handleAddMount}
			class="flex flex-col gap-3 rounded-lg border border-border-primary bg-surface-primary p-3.5"
		>
			<div class="grid gap-2.5 sm:grid-cols-2">
				<label class="flex flex-col gap-1 text-xs text-text-secondary">
					<span>Name</span>
					<input
						type="text"
						bind:value={name}
						placeholder="Media"
						class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
					/>
				</label>
				<label class="flex flex-col gap-1 text-xs text-text-secondary">
					<span>Server path</span>
					<input
						type="text"
						bind:value={path}
						placeholder="/srv/media"
						class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
					/>
				</label>
			</div>
			<div class="flex items-center justify-between gap-2">
				<label class="flex items-center gap-2 text-xs text-text-secondary">
					<input type="checkbox" bind:checked={readOnly} class="accent-accent" />
					<span>Read-only mount</span>
				</label>
				<Button type="submit" size="sm" disabled={submitting}>
					{submitting ? 'Adding…' : 'Save mount'}
				</Button>
			</div>
			{#if formError}
				<p class="m-0 text-xs text-danger" role="alert">{formError}</p>
			{/if}
		</form>
	{/if}

	{#if loading}
		<div class="flex justify-center py-6"><Spinner /></div>
	{:else if loadError}
		<p
			class="m-0 rounded border border-danger/30 bg-danger/10 p-3 text-xs text-danger"
			role="alert"
		>
			{loadError}
		</p>
	{:else if overview && overview.roots.length > 0}
		<ul
			class="m-0 max-h-56 list-none divide-y divide-border-secondary overflow-y-auto rounded-lg border border-border-secondary bg-surface-primary p-0"
		>
			{#each overview.roots as root (root.name)}
				<li class="flex items-center justify-between gap-3 px-3 py-2.5">
					<div class="flex min-w-0 items-center gap-2.5">
						<HardDrive size={15} class="shrink-0 text-text-secondary" />
						<div class="min-w-0">
							<div class="truncate text-[13px] font-medium text-text-primary">{root.name}</div>
							<div class="truncate text-xs text-text-muted">{root.path}</div>
						</div>
					</div>
					<span
						class="shrink-0 rounded px-2 py-0.5 text-[11px] font-medium {root.status === 'available'
							? 'bg-surface-secondary text-text-secondary'
							: 'bg-danger/10 text-danger'}"
					>
						{statusLabel(root.status)}
					</span>
				</li>
			{/each}
		</ul>
	{:else}
		<p
			class="m-0 rounded-lg border border-border-secondary bg-surface-primary p-4 text-center text-xs text-text-secondary"
		>
			No storage folders are mounted yet. Add one above or configure mounts in Settings later.
		</p>
	{/if}

	<p class="m-0 text-xs text-text-muted">
		Missing a drive or using Docker binds? Diagnostics and YAML previews are available in Settings →
		Account → Server storage.
	</p>
</div>
