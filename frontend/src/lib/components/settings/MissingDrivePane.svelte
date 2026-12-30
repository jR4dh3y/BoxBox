<script lang="ts">
	import { ChevronLeft, Copy, RefreshCw } from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import { diagnoseMissingDrive, type MissingDriveDiagnostic } from '#lib/api/storage.js';

	let { onback }: { onback: () => void } = $props();

	let expectedPath = $state('/media/drive');
	let hostPath = $state('');
	let mountName = $state('');
	let readOnly = $state(false);
	let loading = $state(false);
	let error = $state<string | null>(null);
	let result = $state<MissingDriveDiagnostic | null>(null);
	let copiedKind = $state<'compose' | 'config' | null>(null);

	async function runCheck() {
		if (!expectedPath.trim() || loading) return;
		loading = true;
		error = null;
		try {
			result = await diagnoseMissingDrive({
				expectedPath: expectedPath.trim(),
				...(hostPath.trim() ? { hostPath: hostPath.trim() } : {}),
				...(mountName.trim() ? { mountName: mountName.trim() } : {}),
				readOnly
			});
		} catch (err) {
			error = err instanceof Error ? err.message : 'Unable to run storage diagnostic.';
		} finally {
			loading = false;
		}
	}

	async function copySnippet(kind: 'compose' | 'config', text: string) {
		try {
			await navigator.clipboard.writeText(text);
			copiedKind = kind;
			setTimeout(() => {
				if (copiedKind === kind) copiedKind = null;
			}, 1800);
		} catch {
			// Ignore clipboard failures in restricted environments.
		}
	}

	function statusBadge(status: MissingDriveDiagnostic['pathStatus']): string {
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
</script>

<div class="flex flex-col gap-3 py-1">
	<div class="flex items-center gap-2 border-b border-border-secondary pb-2">
		<button
			type="button"
			class="flex h-7 w-7 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
			aria-label="Back to Server storage"
			onclick={onback}
		>
			<ChevronLeft size={16} />
		</button>
		<h3 class="m-0 text-sm font-medium text-text-primary">Missing a drive?</h3>
	</div>

	<p class="m-0 text-xs text-text-secondary">
		Tell BoxBox where you expect the folder to appear. BoxBox checks permissions and mount
		visibility as its own runtime identity and never modifies host files or asks for privileged
		credentials or a Docker socket.
	</p>

	<form
		class="flex flex-col gap-2.5 rounded border border-border-secondary p-3"
		onsubmit={(event) => {
			event.preventDefault();
			void runCheck();
		}}
	>
		<label class="flex flex-col gap-1 text-xs text-text-secondary">
			<span>Where do you expect this folder inside BoxBox?</span>
			<input
				type="text"
				required
				placeholder="/media/external-drive"
				bind:value={expectedPath}
				class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
			/>
		</label>
		<div class="grid gap-2.5 sm:grid-cols-2">
			<label class="flex flex-col gap-1 text-xs text-text-secondary">
				<span>Host path (optional, if different)</span>
				<input
					type="text"
					placeholder="/mnt/storage/photos"
					bind:value={hostPath}
					class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
				/>
			</label>
			<label class="flex flex-col gap-1 text-xs text-text-secondary">
				<span>Display name (optional)</span>
				<input
					type="text"
					placeholder="Photos"
					bind:value={mountName}
					class="h-8 rounded border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
				/>
			</label>
		</div>
		<label class="flex items-center gap-2 text-xs text-text-primary">
			<input type="checkbox" class="accent-accent" bind:checked={readOnly} />
			<span>Mount as read-only</span>
		</label>
		{#if error}
			<p class="m-0 text-xs text-danger" role="alert">{error}</p>
		{/if}
		<div class="flex justify-end">
			<Button variant="primary" size="sm" type="submit" disabled={loading || !expectedPath.trim()}>
				{#if loading}<Spinner size="sm" />{/if}
				{result ? 'Recheck' : 'Check storage setup'}
			</Button>
		</div>
	</form>

	{#if result}
		<div class="flex flex-col gap-3 rounded border border-border-secondary p-3">
			<div class="flex flex-wrap items-center justify-between gap-2">
				<div>
					<div class="text-[13px] font-medium text-text-primary">
						{result.expectedPath} · {statusBadge(result.pathStatus)}
					</div>
					<div class="text-xs text-text-secondary">Checked as {result.checkedAs}</div>
				</div>
				<Button variant="secondary" size="sm" disabled={loading} onclick={() => void runCheck()}>
					<RefreshCw size={13} />
					Recheck
				</Button>
			</div>

			<div class="flex flex-col gap-2">
				{#each result.findings as finding (finding.category)}
					<div class="rounded bg-surface-secondary p-2.5 text-xs">
						<div class="font-medium text-text-primary">{finding.title}</div>
						<p class="m-0 mt-0.5 text-text-secondary">{finding.summary}</p>
						{#if finding.details}
							<p class="m-0 mt-1 text-text-muted">{finding.details}</p>
						{/if}
					</div>
				{/each}
			</div>

			<div class="flex flex-col gap-2">
				<div class="flex items-center justify-between">
					<span class="text-xs font-medium text-text-primary">Compose bind preview</span>
					<Button
						variant="secondary"
						size="sm"
						onclick={() => void copySnippet('compose', result?.composePreview ?? '')}
					>
						<Copy size={12} />
						{copiedKind === 'compose' ? 'Copied' : 'Copy'}
					</Button>
				</div>
				<pre
					class="m-0 overflow-x-auto rounded bg-surface-secondary p-2.5 font-mono text-[11px] text-text-primary">{result.composePreview}</pre>
			</div>

			<div class="flex flex-col gap-2">
				<div class="flex items-center justify-between">
					<span class="text-xs font-medium text-text-primary">BoxBox config.yaml preview</span>
					<Button
						variant="secondary"
						size="sm"
						onclick={() => void copySnippet('config', result?.configPreview ?? '')}
					>
						<Copy size={12} />
						{copiedKind === 'config' ? 'Copied' : 'Copy'}
					</Button>
				</div>
				<pre
					class="m-0 overflow-x-auto rounded bg-surface-secondary p-2.5 font-mono text-[11px] text-text-primary">{result.configPreview}</pre>
			</div>

			{#if result.nextSteps.length > 0}
				<ol class="m-0 list-decimal space-y-1 pl-4 text-xs text-text-secondary">
					{#each result.nextSteps as step (step)}
						<li>{step}</li>
					{/each}
				</ol>
			{/if}
		</div>
	{/if}
</div>
