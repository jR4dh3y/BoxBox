<script lang="ts">
	import { onMount } from 'svelte';
	import { ChevronDown, ChevronLeft, ChevronRight, Copy, Folder, Trash2 } from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import {
		createInvite,
		createPerson,
		deletePerson,
		revokeInvite,
		updatePerson,
		validateGrants,
		type CreatedInvite,
		type GrantInput,
		type GrantLevel,
		type GrantValidationIssue,
		type PersonSummary,
		type UserRole
	} from '#lib/api/people.js';
	import {
		fetchStorageOverview,
		listStorageSubfolders,
		type StorageRootInfo,
		type StorageSubfolderEntry
	} from '#lib/api/storage.js';
	import { ApiRequestError } from '#lib/api/client.js';

	let {
		mode,
		person = null,
		onback,
		onsaved,
		ondirtychange
	}: {
		mode: 'add' | 'edit';
		person?: PersonSummary | null;
		onback: () => void;
		onsaved: () => void;
		ondirtychange?: (dirty: boolean) => void;
	} = $props();

	let step = $state<1 | 2>(1);
	let displayName = $state('');
	let username = $state('');
	let role = $state<UserRole>('member');
	let searchQuery = $state('');
	let deliveryMode = $state<'account' | 'invite'>('invite');
	let password = $state('');
	let confirm = $state('');
	let expiresInHours = $state(72);

	let roots = $state<StorageRootInfo[]>([]);
	let loadingRoots = $state(true);
	let expanded = $state<Record<string, boolean>>({});
	let childrenByPath = $state<Record<string, StorageSubfolderEntry[]>>({});
	let loadingPath = $state<Record<string, boolean>>({});

	// Selected grant map: path -> GrantLevel. Starts empty on Add!
	let selected = $state<Record<string, GrantLevel>>({});
	let initialGrantSig = $state('');

	let issues = $state<Record<string, GrantValidationIssue>>({});
	let error = $state<string | null>(null);
	let submitting = $state(false);
	let createdInvite = $state<CreatedInvite | null>(null);
	let copiedInvite = $state(false);
	let confirmDelete = $state(false);

	// Initialize edit state once from props.
	onMount(() => {
		if (mode === 'edit' && person) {
			displayName = person.displayName || person.username;
			username = person.username;
			role = person.role;
			const nextSelected: Record<string, GrantLevel> = {};
			for (const g of person.grants) {
				nextSelected[g.path] = g.level;
			}
			selected = nextSelected;
			initialGrantSig = JSON.stringify(Object.entries(nextSelected).sort());
		} else {
			selected = {};
			initialGrantSig = '[]';
		}
		void loadRoots();
	});

	$effect(() => {
		const curSig = JSON.stringify(Object.entries(selected).sort());
		const isDirty =
			mode === 'add'
				? Object.keys(selected).length > 0 || displayName.trim() !== ''
				: curSig !== initialGrantSig;
		ondirtychange?.(isDirty && createdInvite === null);
	});

	async function loadRoots() {
		loadingRoots = true;
		error = null;
		try {
			const overview = await fetchStorageOverview();
			roots = overview.roots;
		} catch (err) {
			error = err instanceof Error ? err.message : 'Unable to load authorized folders.';
		} finally {
			loadingRoots = false;
		}
	}

	async function toggleExpand(path: string) {
		const next = !expanded[path];
		expanded = { ...expanded, [path]: next };
		if (next && !childrenByPath[path] && !loadingPath[path]) {
			loadingPath = { ...loadingPath, [path]: true };
			try {
				const res = await listStorageSubfolders(path);
				childrenByPath = { ...childrenByPath, [path]: res.entries };
			} catch {
				childrenByPath = { ...childrenByPath, [path]: [] };
			} finally {
				loadingPath = { ...loadingPath, [path]: false };
			}
		}
	}

	function inheritedAncestor(path: string): { path: string; level: GrantLevel } | null {
		const parts = path.split('/');
		for (let i = parts.length - 1; i >= 1; i--) {
			const anc = parts.slice(0, i).join('/');
			const lvl = selected[anc];
			if (lvl) return { path: anc, level: lvl };
		}
		return null;
	}

	function toggleSelect(path: string, readOnly: boolean, unavailable: boolean) {
		const next = { ...selected };
		if (next[path]) {
			// Always allow removing an existing selection, even if the folder is currently unavailable.
			delete next[path];
		} else {
			if (unavailable) return;
			next[path] = readOnly ? 'view' : 'view';
		}
		selected = next;
		if (issues[path]) {
			const copy = { ...issues };
			delete copy[path];
			issues = copy;
		}
	}

	function removeGrant(path: string) {
		if (!selected[path]) return;
		const next = { ...selected };
		delete next[path];
		selected = next;
		if (issues[path]) {
			const copy = { ...issues };
			delete copy[path];
			issues = copy;
		}
	}

	function setLevel(path: string, level: GrantLevel, readOnly: boolean) {
		if (readOnly && level === 'edit') return;
		selected = { ...selected, [path]: level };
		if (issues[path]) {
			const copy = { ...issues };
			delete copy[path];
			issues = copy;
		}
	}

	interface FlatRow {
		path: string;
		name: string;
		depth: number;
		status: StorageRootInfo['status'];
		statusReason?: string;
		readOnly: boolean;
		hasChildren: boolean;
	}

	const flatRows = $derived.by(() => {
		const rows: FlatRow[] = [];
		const q = searchQuery.trim().toLowerCase();

		function walk(parentPath: string, depth: number) {
			const kids = childrenByPath[parentPath] ?? [];
			for (const kid of kids) {
				if (!q || kid.name.toLowerCase().includes(q) || kid.path.toLowerCase().includes(q)) {
					rows.push({
						path: kid.path,
						name: kid.name,
						depth,
						status: kid.status,
						statusReason: kid.statusReason,
						readOnly: kid.readOnly || kid.status === 'read_only',
						hasChildren: kid.hasChildren
					});
				}
				if (expanded[kid.path]) walk(kid.path, depth + 1);
			}
		}

		for (const root of roots) {
			const unavailable = root.status === 'unavailable' || root.status === 'permission_denied';
			if (!q || root.name.toLowerCase().includes(q) || root.path.toLowerCase().includes(q)) {
				rows.push({
					path: root.name,
					name: root.name,
					depth: 0,
					status: root.status,
					statusReason: root.statusReason,
					readOnly: root.readOnly || root.status === 'read_only',
					hasChildren: !unavailable
				});
			}
			if (expanded[root.name]) walk(root.name, 1);
		}
		return rows;
	});

	// Show full path when two visible rows share the same folder name.
	const duplicateNames = $derived.by(() => {
		const counts: Record<string, number> = {};
		for (const row of flatRows) {
			counts[row.name] = (counts[row.name] ?? 0) + 1;
		}
		const dupes: Record<string, boolean> = {};
		for (const [name, c] of Object.entries(counts)) {
			if (c > 1) dupes[name] = true;
		}
		return dupes;
	});

	const selectedGrants = $derived<GrantInput[]>(
		Object.entries(selected)
			.sort(([a], [b]) => a.localeCompare(b))
			.map(([path, level]) => ({ path, level }))
	);

	// Selected grants that are not currently visible in flatRows (e.g., nested below an unavailable
	// parent or a removed mount) must still be removable so owners are never blocked from saving edits.
	const hiddenSelectedGrants = $derived.by((): GrantInput[] => {
		const visiblePaths = new Set(flatRows.map((row) => row.path));
		return selectedGrants.filter((grant) => !visiblePaths.has(grant.path));
	});

	const lostRightsSummary = $derived.by((): { removed: string[]; reduced: string[] } => {
		const removed: string[] = [];
		const reduced: string[] = [];
		if (mode !== 'edit' || !person) return { removed, reduced };
		for (const prev of person.grants) {
			const next = selected[prev.path];
			if (!next) removed.push(prev.path);
			else if (prev.level === 'edit' && next === 'view') reduced.push(prev.path);
		}
		return { removed, reduced };
	});

	async function goToReview() {
		error = null;
		issues = {};
		if (!displayName.trim()) {
			error = 'Enter a name for this person.';
			return;
		}
		if (role !== 'owner' && selectedGrants.length > 0) {
			submitting = true;
			try {
				const check = await validateGrants(selectedGrants);
				if (!check.valid) {
					const map: Record<string, GrantValidationIssue> = {};
					for (const issue of check.issues) map[issue.path] = issue;
					issues = map;
					error =
						'Some selected folders changed or cannot grant edit access. Review the highlighted rows.';
					return;
				}
			} catch (err) {
				error = err instanceof Error ? err.message : 'Unable to validate selected folders.';
				return;
			} finally {
				submitting = false;
			}
		}
		step = 2;
	}

	async function handleSubmit() {
		if (submitting) return;
		submitting = true;
		error = null;
		issues = {};
		try {
			if (mode === 'edit' && person) {
				await updatePerson(person.username, {
					displayName: displayName.trim() || person.username,
					role,
					grants: role === 'owner' ? [] : selectedGrants
				});
				onsaved();
				return;
			}
			if (deliveryMode === 'account') {
				const targetUser = username.trim() || displayName.trim().toLowerCase().replace(/\s+/g, '.');
				await createPerson({
					username: targetUser,
					displayName: displayName.trim(),
					password,
					confirm,
					role,
					grants: role === 'owner' ? [] : selectedGrants
				});
				ondirtychange?.(false);
				onsaved();
				onback();
			} else {
				const created = await createInvite({
					...(username.trim() ? { username: username.trim() } : {}),
					displayName: displayName.trim(),
					role,
					grants: role === 'owner' ? [] : selectedGrants,
					expiresInHours
				});
				createdInvite = created;
				onsaved();
			}
		} catch (err) {
			if (err instanceof ApiRequestError && err.code === 'GRANT_CHANGED') {
				step = 1;
			}
			error = err instanceof Error ? err.message : 'Unable to save person.';
		} finally {
			submitting = false;
		}
	}

	async function handleDelete() {
		if (!person || submitting) return;
		submitting = true;
		error = null;
		try {
			await deletePerson(person.username);
			onsaved();
			onback();
		} catch (err) {
			error = err instanceof Error ? err.message : 'Unable to remove person.';
		} finally {
			submitting = false;
		}
	}

	function inviteAbsoluteUrl(path: string): string {
		if (typeof window === 'undefined') return path;
		return `${window.location.origin}${path}`;
	}

	async function copyInviteLink() {
		if (!createdInvite) return;
		try {
			await navigator.clipboard.writeText(inviteAbsoluteUrl(createdInvite.path));
			copiedInvite = true;
			setTimeout(() => (copiedInvite = false), 1800);
		} catch {
			// Ignore clipboard failures.
		}
	}

	async function handleRevokeCreatedInvite() {
		if (!createdInvite) return;
		try {
			await revokeInvite(createdInvite.invite.id);
			createdInvite = null;
			onsaved();
			onback();
		} catch (err) {
			error = err instanceof Error ? err.message : 'Unable to revoke invitation.';
		}
	}

	function statusText(status: StorageRootInfo['status']): string {
		switch (status) {
			case 'read_only':
				return 'Read only';
			case 'permission_denied':
				return 'Permission denied';
			case 'unavailable':
				return 'Unavailable';
			default:
				return '';
		}
	}
</script>

<div class="flex h-full flex-col gap-3 py-1">
	<div class="flex items-center justify-between gap-2 border-b border-border-secondary pb-2">
		<div class="flex items-center gap-2">
			<button
				type="button"
				class="flex h-7 w-7 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
				aria-label={step === 2 && !createdInvite ? 'Back to folder selection' : 'Back to People'}
				onclick={() => {
					if (step === 2 && !createdInvite) step = 1;
					else onback();
				}}
			>
				<ChevronLeft size={16} />
			</button>
			<h3 class="m-0 text-sm font-medium text-text-primary">
				{#if mode === 'edit' && person}
					{person.displayName}
				{:else}
					Add person · {step} of 2
				{/if}
			</h3>
		</div>
		{#if mode === 'edit' && person && !person.locked}
			<Button variant="secondary" size="sm" onclick={() => (confirmDelete = !confirmDelete)}>
				<Trash2 size={13} />
				Remove
			</Button>
		{/if}
	</div>

	{#if confirmDelete && person}
		<div class="rounded border border-danger/40 bg-surface-secondary p-3 text-xs" role="alert">
			<p class="m-0 font-medium text-text-primary">
				Remove {person.displayName} ({person.username})?
			</p>
			<p class="m-0 mt-1 text-text-secondary">
				Their active sessions, paired devices, and folder access will be revoked immediately.
			</p>
			<div class="mt-2.5 flex justify-end gap-2">
				<Button variant="secondary" size="sm" onclick={() => (confirmDelete = false)}>
					Cancel
				</Button>
				<Button
					variant="danger"
					size="sm"
					disabled={submitting}
					onclick={() => void handleDelete()}
				>
					Remove person
				</Button>
			</div>
		</div>
	{/if}

	{#if createdInvite}
		<div class="flex flex-col gap-3 rounded border border-border-secondary p-3" role="status">
			<div>
				<div class="text-sm font-medium text-text-primary">Single-use invitation ready</div>
				<p class="m-0 mt-1 text-xs text-text-secondary">
					This link is shown once and expires on {new Date(
						createdInvite.invite.expiresAt
					).toLocaleString()}. Creating another invite for {createdInvite.invite.displayName} replaces
					this one.
				</p>
			</div>
			<code
				class="block rounded bg-surface-secondary p-2 text-xs break-all text-text-primary select-all"
			>
				{inviteAbsoluteUrl(createdInvite.path)}
			</code>
			<div class="flex flex-wrap gap-2">
				<Button variant="primary" size="sm" onclick={() => void copyInviteLink()}>
					<Copy size={13} />
					{copiedInvite ? 'Copied' : 'Copy link'}
				</Button>
				<Button variant="secondary" size="sm" onclick={() => void handleRevokeCreatedInvite()}>
					Revoke
				</Button>
				<Button variant="secondary" size="sm" onclick={onback}>Done</Button>
			</div>
		</div>
	{:else if step === 1}
		<div class="flex min-h-0 flex-1 flex-col gap-2.5">
			<div class="grid gap-2.5 sm:grid-cols-2">
				<label class="flex flex-col gap-1 text-xs text-text-secondary">
					<span>Name</span>
					<input
						type="text"
						placeholder="Sam Patel"
						bind:value={displayName}
						class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
					/>
				</label>
				<label class="flex flex-col gap-1 text-xs text-text-secondary">
					<span>Role</span>
					<select
						bind:value={role}
						disabled={mode === 'edit' && person?.roleSource !== 'gui' && person?.role === 'owner'}
						class="h-8 rounded border border-border-primary bg-surface-secondary px-2 text-[13px] text-text-primary focus:border-accent focus:outline-none"
					>
						<option value="member">Member (selected folders)</option>
						<option value="owner">Owner (full server & setup)</option>
					</select>
				</label>
			</div>

			{#if mode === 'edit' && person?.locked}
				<p class="m-0 rounded bg-surface-secondary px-2.5 py-1.5 text-xs text-text-secondary">
					{person.configHint || 'Managed declaratively.'}
				</p>
			{/if}

			{#if role === 'member'}
				<div class="flex flex-col gap-1.5">
					<input
						type="search"
						placeholder="Find a folder…"
						bind:value={searchQuery}
						aria-label="Find a folder"
						class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
					/>
					<p class="m-0 text-[11px] text-text-muted">
						Expanding a folder never grants access. Selecting a folder includes its
						subfolders—expand and check specific subfolders instead to grant narrower access.
					</p>
				</div>

				{#if loadingRoots}
					<div class="flex justify-center py-6"><Spinner /></div>
				{:else}
					<div class="min-h-0 flex-1 overflow-y-auto rounded border border-border-secondary">
						{#if flatRows.length === 0}
							<p class="m-0 p-3 text-xs text-text-secondary">No authorized folders match.</p>
						{:else}
							<ul class="m-0 list-none divide-y divide-border-secondary p-0">
								{#each flatRows as row (row.path)}
									{@const unavailable =
										row.status === 'unavailable' || row.status === 'permission_denied'}
									{@const directLevel = selected[row.path]}
									{@const inherited = !directLevel ? inheritedAncestor(row.path) : null}
									{@const rowIssue = issues[row.path]}
									<li
										class="flex items-center justify-between gap-2 px-2.5 py-1.5 text-[13px] {rowIssue
											? 'bg-danger/10'
											: ''}"
									>
										<div
											class="flex min-w-0 flex-1 items-center gap-1.5"
											style={`padding-left: ${row.depth * 16}px`}
										>
											{#if row.hasChildren}
												<button
													type="button"
													class="flex h-5 w-5 shrink-0 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
													aria-label={expanded[row.path]
														? `Collapse ${row.name}`
														: `Expand ${row.name}`}
													onclick={() => void toggleExpand(row.path)}
												>
													{#if expanded[row.path]}
														<ChevronDown size={13} />
													{:else}
														<ChevronRight size={13} />
													{/if}
												</button>
											{:else}
												<span class="h-5 w-5 shrink-0"></span>
											{/if}

											<input
												type="checkbox"
												class="accent-accent"
												checked={Boolean(directLevel || inherited)}
												disabled={(unavailable && !directLevel) || Boolean(inherited)}
												aria-label={`Grant access to ${row.path}`}
												onchange={() => toggleSelect(row.path, row.readOnly, unavailable)}
											/>
											<Folder size={14} class="shrink-0 text-text-secondary" />
											<div class="min-w-0 flex-1">
												<div class="truncate text-text-primary">
													{row.name}
													{#if duplicateNames[row.name]}
														<span class="ml-1 text-[11px] text-text-muted">{row.path}</span>
													{/if}
												</div>
												{#if inherited}
													<div class="text-[11px] text-text-muted">
														Inherited from {inherited.path} ({inherited.level === 'edit'
															? 'Can edit'
															: 'View only'})
													</div>
												{:else if rowIssue}
													<div class="text-[11px] text-danger">{rowIssue.reason}</div>
												{:else if row.readOnly && directLevel}
													<div class="text-[11px] text-text-muted">
														Edit disabled: folder is read-only on this server.
													</div>
												{/if}
											</div>
										</div>

										<div class="shrink-0">
											{#if unavailable}
												<span class="text-xs text-text-muted" title={row.statusReason}>
													{statusText(row.status)}
												</span>
											{:else if directLevel}
												<select
													value={directLevel}
													aria-label={`Access level for ${row.path}`}
													onchange={(e) =>
														setLevel(
															row.path,
															e.currentTarget.value === 'edit' ? 'edit' : 'view',
															row.readOnly
														)}
													class="h-7 rounded border border-border-primary bg-surface-secondary px-1.5 text-xs text-text-primary focus:border-accent focus:outline-none"
												>
													<option value="view">View only</option>
													<option value="edit" disabled={row.readOnly}>
														Can edit{row.readOnly ? ' (read-only)' : ''}
													</option>
												</select>
											{:else if row.status === 'read_only'}
												<span class="text-xs text-text-muted">Read only</span>
											{/if}
										</div>
									</li>
								{/each}
							</ul>
						{/if}
					</div>
					{#if hiddenSelectedGrants.length > 0}
						<div class="rounded border border-border-secondary bg-surface-secondary p-2.5">
							<div class="mb-1.5 text-[11px] font-medium text-text-secondary">
								Other selected folders (hidden or unavailable)
							</div>
							<ul class="m-0 list-none space-y-1 p-0 text-xs">
								{#each hiddenSelectedGrants as grant (grant.path)}
									{@const rowIssue = issues[grant.path]}
									<li
										class="flex items-center justify-between gap-2 rounded px-1.5 py-1 {rowIssue
											? 'bg-danger/10'
											: ''}"
									>
										<div class="min-w-0 flex-1">
											<div class="truncate text-text-primary">{grant.path}</div>
											{#if rowIssue}
												<div class="text-[11px] text-danger">{rowIssue.reason}</div>
											{/if}
										</div>
										<button
											type="button"
											class="shrink-0 cursor-pointer rounded px-2 py-0.5 text-[11px] text-danger hover:bg-danger/10"
											onclick={() => removeGrant(grant.path)}
										>
											Remove
										</button>
									</li>
								{/each}
							</ul>
						</div>
					{/if}
				{/if}
			{:else}
				<p
					class="m-0 rounded border border-border-secondary bg-surface-secondary p-3 text-xs text-text-secondary"
				>
					Owners have full access to all authorized storage roots, People, and Server storage
					settings.
				</p>
			{/if}

			{#if error}
				<p class="m-0 text-xs text-danger" role="alert">{error}</p>
			{/if}

			<div class="mt-auto flex items-center justify-between border-t border-border-secondary pt-2">
				<span class="text-xs text-text-secondary">
					{#if role === 'owner'}
						Full owner access
					{:else}
						{selectedGrants.length} {selectedGrants.length === 1 ? 'folder' : 'folders'} selected
					{/if}
				</span>
				{#if mode === 'edit'}
					<Button
						variant="primary"
						size="sm"
						disabled={submitting}
						onclick={() => void goToReview()}
					>
						Review changes →
					</Button>
				{:else}
					<Button
						variant="primary"
						size="sm"
						disabled={submitting}
						onclick={() => void goToReview()}
					>
						Review →
					</Button>
				{/if}
			</div>
		</div>
	{:else}
		<!-- Step 2: Review & Create account / Create invitation / Save changes -->
		<div class="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto">
			<div class="rounded border border-border-secondary p-3 text-xs">
				<div class="font-medium text-text-primary">
					{displayName.trim()} · {role === 'owner' ? 'Owner' : 'Member'}
				</div>
				{#if role === 'member'}
					{#if selectedGrants.length === 0}
						<p class="m-0 mt-1 text-text-secondary">No folders granted yet.</p>
					{:else}
						<ul class="m-0 mt-2 list-none space-y-1 p-0">
							{#each selectedGrants as grant (grant.path)}
								<li class="flex items-center justify-between gap-2 text-text-primary">
									<span class="truncate font-mono text-[11px]">{grant.path}</span>
									<span class="shrink-0 text-text-secondary">
										{grant.level === 'edit'
											? 'Can edit (view, download, upload, edit, delete)'
											: 'View only (view, download)'}
									</span>
								</li>
							{/each}
						</ul>
					{/if}
				{/if}
			</div>

			{#if mode === 'edit' && (lostRightsSummary.removed.length > 0 || lostRightsSummary.reduced.length > 0)}
				<div
					class="rounded border border-warning/40 bg-surface-secondary p-3 text-xs"
					role="status"
				>
					<div class="font-medium text-text-primary">Rights that will be removed or reduced</div>
					{#if lostRightsSummary.removed.length > 0}
						<p class="m-0 mt-1 text-text-secondary">
							Access removed: {lostRightsSummary.removed.join(', ')}
						</p>
					{/if}
					{#if lostRightsSummary.reduced.length > 0}
						<p class="m-0 mt-1 text-text-secondary">
							Changed to View only: {lostRightsSummary.reduced.join(', ')}
						</p>
					{/if}
				</div>
			{/if}

			{#if mode === 'add'}
				<div class="flex gap-2" role="tablist" aria-label="Account creation method">
					<button
						type="button"
						role="tab"
						aria-selected={deliveryMode === 'invite'}
						class="flex-1 cursor-pointer rounded border px-3 py-2 text-xs font-medium transition-colors {deliveryMode ===
						'invite'
							? 'border-accent bg-accent/10 text-text-primary'
							: 'border-border-secondary text-text-secondary hover:bg-surface-elevated'}"
						onclick={() => (deliveryMode = 'invite')}
					>
						Single-use invitation link
					</button>
					<button
						type="button"
						role="tab"
						aria-selected={deliveryMode === 'account'}
						class="flex-1 cursor-pointer rounded border px-3 py-2 text-xs font-medium transition-colors {deliveryMode ===
						'account'
							? 'border-accent bg-accent/10 text-text-primary'
							: 'border-border-secondary text-text-secondary hover:bg-surface-elevated'}"
						onclick={() => (deliveryMode = 'account')}
					>
						Credentials now
					</button>
				</div>

				<label class="flex flex-col gap-1 text-xs text-text-secondary">
					<span>
						Username {deliveryMode === 'invite' ? '(optional — recipient can choose)' : ''}
					</span>
					<input
						type="text"
						placeholder="sam"
						bind:value={username}
						class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
					/>
				</label>

				{#if deliveryMode === 'invite'}
					<label class="flex flex-col gap-1 text-xs text-text-secondary">
						<span>Invitation expires in</span>
						<select
							bind:value={expiresInHours}
							class="h-8 rounded border border-border-primary bg-surface-secondary px-2 text-[13px] text-text-primary focus:border-accent focus:outline-none"
						>
							<option value={24}>24 hours</option>
							<option value={72}>3 days</option>
							<option value={168}>7 days</option>
							<option value={720}>30 days</option>
						</select>
					</label>
				{:else}
					<div class="grid gap-2.5 sm:grid-cols-2">
						<label class="flex flex-col gap-1 text-xs text-text-secondary">
							<span>Password (min 8 chars)</span>
							<input
								type="password"
								autocomplete="new-password"
								bind:value={password}
								class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
							/>
						</label>
						<label class="flex flex-col gap-1 text-xs text-text-secondary">
							<span>Confirm password</span>
							<input
								type="password"
								autocomplete="new-password"
								bind:value={confirm}
								class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
							/>
						</label>
					</div>
				{/if}
			{/if}

			{#if error}
				<p class="m-0 text-xs text-danger" role="alert">{error}</p>
			{/if}

			<div class="mt-auto flex items-center justify-between border-t border-border-secondary pt-2">
				<Button variant="secondary" size="sm" onclick={() => (step = 1)}>Back</Button>
				<Button
					variant="primary"
					size="sm"
					disabled={submitting ||
						(mode === 'add' && deliveryMode === 'account' && (!password || !confirm))}
					onclick={() => void handleSubmit()}
				>
					{#if submitting}<Spinner size="sm" />{/if}
					{#if mode === 'edit'}
						Save changes
					{:else if deliveryMode === 'invite'}
						Create invitation
					{:else}
						Create account
					{/if}
				</Button>
			</div>
		</div>
	{/if}
</div>
