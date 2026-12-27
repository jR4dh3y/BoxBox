<script lang="ts">
	import { ChevronDown, Copy } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/index.js';
	import {
		diagnoseMissingDrive,
		statusLabel,
		type MissingDriveDiagnostic
	} from '#lib/api/storage.js';
	import { driveAdvice } from '#lib/onboarding/driveCheck.js';
	import { copyText } from '#lib/utils/clipboard.js';

	let path = $state('');
	let readOnly = $state(false);
	let checking = $state(false);
	let check = $state<Promise<MissingDriveDiagnostic> | null>(null);
	let copy = $state<Promise<void> | null>(null);
</script>

<form
	class="mt-1 flex items-center gap-2"
	onsubmit={(event) => {
		event.preventDefault();
		if (checking || !path.trim()) return;
		checking = true;
		copy = null;
		check = diagnoseMissingDrive({ expectedPath: path.trim(), readOnly }).finally(
			() => (checking = false)
		);
	}}
>
	<input
		aria-label="Folder path on the server"
		placeholder="Path, e.g. /mnt/photos"
		autocomplete="off"
		spellcheck="false"
		required
		bind:value={path}
		oninput={() => (check = null)}
		class="h-8 min-w-0 flex-1 rounded-md border border-border-primary bg-surface-primary px-3 text-[13px] focus:border-accent focus:outline-none"
	/>
	<Button type="submit" variant="secondary" disabled={checking || !path.trim()}>
		{check ? 'Recheck' : 'Check'}
	</Button>
</form>

<label class="mt-2 flex w-fit cursor-pointer items-center gap-2 text-xs text-text-secondary">
	<input
		type="checkbox"
		class="accent-accent"
		bind:checked={readOnly}
		onchange={() => (check = null)}
	/>
	Mount as read-only for everyone
</label>

<div aria-live="polite" class="text-[13px] wrap-anywhere text-text-secondary">
	{#if check}
		{#await check}
			<p class="mt-3">Checking folder…</p>
		{:then result}
			{@const advice = driveAdvice(result)}
			<p class="mt-3 [@media(max-height:580px)]:mt-1">
				<strong class="font-medium text-text-primary">
					{result.pathStatus === 'read_only'
						? 'Read only for the server'
						: statusLabel(result.pathStatus)}.
				</strong>
				{advice.hint}
			</p>
			{#if advice.preview}
				{@const preview = advice.preview}
				<details class="group relative mt-2 [@media(max-height:580px)]:mt-1">
					<summary class="flex h-7 w-fit cursor-pointer list-none items-center gap-1 text-accent">
						{preview.label}
						<ChevronDown size={14} class="group-open:rotate-180" />
					</summary>
					<div class="absolute top-0 right-0">
						<Button size="sm" variant="secondary" onclick={() => (copy = copyText(preview.text))}>
							<Copy size={13} />
							{#if copy}
								{#await copy}Copying…{:then}Copied{:catch}Retry copy{/await}
							{:else}
								Copy
							{/if}
						</Button>
					</div>
					<pre
						class="mt-2 rounded-md bg-surface-primary p-2.5 text-xs leading-4 whitespace-pre-wrap text-text-primary max-[380px]:text-[11px]">{preview.text}</pre>
				</details>
			{/if}
		{:catch}
			<p role="alert" class="mt-3 text-danger">Couldn’t check this folder. Try again.</p>
		{/await}
	{/if}
</div>
