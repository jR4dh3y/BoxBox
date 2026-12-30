<script lang="ts">
	import { copyText } from '#lib/utils/clipboard.js';
	import PaneHeader from './PaneHeader.svelte';
	import { Copy } from 'lucide-svelte';
	import { Button, Toggle } from '#lib/components/ui/index.js';
	import {
		diagnoseMissingDrive,
		statusLabel,
		type MissingDriveDiagnostic
	} from '#lib/api/storage.js';

	let { onback }: { onback: () => void } = $props();

	let expectedPath = $state('');
	let hostPath = $state('');
	let mountName = $state('');
	let readOnly = $state(false);
	let loading = $state(false);
	let error = $state<string | null>(null);
	let result = $state<MissingDriveDiagnostic | null>(null);
	let copiedKind = $state<'compose' | 'config' | null>(null);

	function clearResult() {
		result = null;
		copiedKind = null;
		error = null;
	}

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
		error = null;
		try {
			await copyText(text);
			copiedKind = kind;
			setTimeout(() => {
				if (copiedKind === kind) copiedKind = null;
			}, 1800);
		} catch {
			error = 'Couldn’t copy the configuration. Select the text and copy it manually.';
		}
	}
</script>

<div class="flex min-w-0 flex-col gap-4 wrap-anywhere">
	<PaneHeader title="Missing a drive?" {onback} back="Server storage" />

	<form
		class="flex flex-col gap-4 rounded-2xl bg-surface-primary p-4"
		oninput={clearResult}
		onsubmit={(event) => {
			event.preventDefault();
			void runCheck();
		}}
	>
		<label class="flex min-w-0 flex-col gap-1.5 text-[13px] text-text-secondary">
			<span>Folder path in BoxBox</span>
			<input
				type="text"
				required
				placeholder="/media/external-drive"
				disabled={loading}
				bind:value={expectedPath}
				class="h-10 min-w-0 rounded-lg border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
			/>
		</label>
		<div class="grid gap-2.5 sm:grid-cols-2">
			<label class="flex min-w-0 flex-col gap-1.5 text-[13px] text-text-secondary">
				<span>Host path (if different)</span>
				<input
					type="text"
					placeholder="/mnt/storage/photos"
					disabled={loading}
					bind:value={hostPath}
					class="h-10 min-w-0 rounded-lg border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
				/>
			</label>
			<label class="flex min-w-0 flex-col gap-1.5 text-[13px] text-text-secondary">
				<span>Display name (optional)</span>
				<input
					type="text"
					placeholder="Photos"
					disabled={loading}
					bind:value={mountName}
					class="h-10 min-w-0 rounded-lg border border-border-primary bg-surface-secondary px-2.5 text-[13px] text-text-primary focus:border-accent focus:outline-none"
				/>
			</label>
		</div>
		<div class="flex flex-wrap items-center justify-between gap-2">
			<Toggle
				label="Mount as read-only"
				bind:checked={readOnly}
				disabled={loading}
				onchange={clearResult}
			/>
			<Button type="submit" disabled={loading || !expectedPath.trim()}>
				{loading ? 'Checking…' : result ? 'Recheck' : 'Check'}
			</Button>
		</div>
		{#if error}
			<p class="m-0 text-xs text-danger" role="alert">{error}</p>
		{/if}
	</form>

	{#if result}
		<div class="flex flex-col gap-3 rounded-2xl bg-surface-primary p-4">
			<div>
				<div class="text-[13px] font-medium text-text-primary">
					{result.expectedPath} · {statusLabel(result.pathStatus)}
				</div>
				{#if result.pathStatus === 'permission_denied'}
					<div class="text-xs text-text-secondary">Access required for {result.checkedAs}</div>
				{/if}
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

			{#if result.inContainer}<div class="flex flex-col gap-2">
					<div class="flex items-center justify-between">
						<span class="text-xs font-medium text-text-primary">Docker Compose</span>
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
						class="m-0 rounded-lg bg-surface-secondary p-2.5 font-mono text-[11px] whitespace-pre-wrap text-text-primary">{result.composePreview}</pre>
				</div>{/if}

			<div class="flex flex-col gap-2">
				<div class="flex items-center justify-between">
					<span class="text-xs font-medium text-text-primary">config.yaml</span>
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
					class="m-0 rounded-lg bg-surface-secondary p-2.5 font-mono text-[11px] whitespace-pre-wrap text-text-primary">{result.configPreview}</pre>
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
