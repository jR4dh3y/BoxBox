<script lang="ts">
	/**
	 * Read, Write and Run toggles for owner, group and others, the mode as `ls` shows it, and
	 * Apply to contents for a folder. Rows of the Properties grid; each click applies at once.
	 */
	import { onDestroy, untrack } from 'svelte';
	import { setMode, type ItemPermissions } from '#lib/api/properties.js';
	import { applyModeInside } from '#lib/browse/mutations.js';
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import { PermissionWrites } from '#lib/browse/permissionWrites.svelte.js';
	import {
		LOCK_REASONS,
		PERMISSION_CLASSES,
		modeString,
		octalMode,
		permissionSegments
	} from '#lib/browse/permissions.js';
	import { toastStore } from '#lib/stores/toast.svelte.js';
	import { Button } from '#lib/components/ui/index.js';

	let {
		path,
		isDir,
		permissions,
		owner,
		group
	}: {
		path: string;
		isDir: boolean;
		permissions: ItemPermissions;
		owner: string | null;
		group: string | null;
	} = $props();

	// The server's first answer seeds the writes, which own the mode from then on. Writes a
	// closed dialog left running carry on here instead.
	const session = browseRequests.sessionSignal;
	const writes = PermissionWrites.open(
		untrack(() => path),
		untrack(() => permissions.mode),
		(mode, signal) => setMode(path, mode, signal),
		(message) => toastStore.error(message),
		session
	);
	onDestroy(() => writes.close());
	const editable = $derived(permissions.lock === null);
	const names = $derived({ owner, group, others: null });
	const kind = $derived(permissions.lock === 'symlink' ? 'l' : isDir ? 'd' : '-');
	let applying = false;

	// Not disabled while starting: a focused button that turns disabled drops focus out of the
	// dialog, and Escape then no longer reaches it.
	async function apply() {
		if (applying) return;
		applying = true;
		try {
			await applyModeInside(path, writes.shown, session);
		} catch (error) {
			if (session.aborted) return;
			toastStore.error(error instanceof Error ? error.message : 'Could not apply the permissions');
		} finally {
			applying = false;
		}
	}
</script>

{#each PERMISSION_CLASSES as permissionClass (permissionClass.id)}
	<dt class="self-center text-text-secondary">{permissionClass.label}</dt>
	<dd class="m-0 flex min-w-0 items-center justify-between gap-3">
		<span class="min-w-0 truncate text-text-primary select-text">{names[permissionClass.id]}</span>
		<div
			role="group"
			aria-label="{permissionClass.label} permissions"
			class="flex shrink-0 gap-0.5 rounded-md border border-border-secondary bg-surface-primary p-0.5 {editable
				? ''
				: 'opacity-60'}"
		>
			{#each permissionSegments(writes.shown, permissionClass.bits, isDir, permissions.runnable) as segment (segment.bit)}
				<button
					type="button"
					aria-pressed={segment.on}
					disabled={!editable}
					class="h-[22px] w-[44px] rounded border text-xs transition-colors enabled:cursor-pointer sm:w-[52px] {segment.on
						? 'border-accent/60 bg-accent/15 text-text-primary'
						: 'border-transparent text-text-muted hover:enabled:bg-surface-tertiary hover:enabled:text-text-secondary'}"
					onclick={() => writes.toggle(segment.bit)}
				>
					{segment.label}
				</button>
			{/each}
		</div>
	</dd>
{/each}
{#if editable && isDir}
	<dt class="self-center text-text-secondary">Contents</dt>
	<dd class="m-0 text-right">
		<Button variant="secondary" size="sm" disabled={writes.writing} onclick={apply}>
			Apply to contents
		</Button>
	</dd>
{/if}
<dt class="text-text-secondary">Mode</dt>
<dd class="m-0 text-right font-mono text-text-primary select-text">
	{modeString(writes.shown, kind)}&ensp;{octalMode(writes.shown)}
</dd>
{#if permissions.lock}
	<dd class="col-start-2 m-0 text-xs text-text-muted">{LOCK_REASONS[permissions.lock]}</dd>
{/if}
{#if writes.error}
	<dd class="col-start-2 m-0 text-xs text-danger" role="alert">{writes.error}</dd>
{/if}
