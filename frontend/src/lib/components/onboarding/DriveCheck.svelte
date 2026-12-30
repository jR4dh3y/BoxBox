<script lang="ts">
	import { ChevronDown, Copy } from 'lucide-svelte';
	import { Button, Toggle } from '#lib/components/ui/index.js';
	import {
		diagnoseMissingDrive,
		statusLabel,
		type MissingDriveDiagnostic
	} from '#lib/api/storage.js';
	import { driveAdvice } from '#lib/onboarding/driveCheck.js';
	import { copyText } from '#lib/utils/clipboard.js';

	let { path = $bindable(), readOnly = $bindable() }: { path: string; readOnly: boolean } =
		$props();
	let checking = $state(false);
	let check = $state<Promise<MissingDriveDiagnostic> | null>(null);
	let copy = $state<Promise<void> | null>(null);
</script>

<form
	class="flex flex-col gap-2.5"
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
		placeholder="/mnt/photos"
		autocomplete="off"
		spellcheck="false"
		required
		bind:value={path}
		oninput={() => (check = null)}
		class="h-10 min-w-0 rounded-lg border border-border-primary bg-surface-secondary px-3 text-sm text-text-primary focus:border-accent focus:outline-none"
	/>
	<div class="flex items-center justify-between gap-2">
		<Toggle bind:checked={readOnly} label="Mount as read-only" onchange={() => (check = null)} />
		<Button type="submit" disabled={checking || !path.trim()}>
			{checking ? 'Checking…' : check ? 'Recheck' : 'Check'}
		</Button>
	</div>
</form>

<div aria-live="polite" class="text-[13px] wrap-anywhere text-text-secondary">
	{#if check}
		{#await check then result}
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
				<div class="mt-3 rounded-xl bg-surface-secondary p-2.5">
					<details
						class="group"
						ontoggle={(event) => {
							if (event.currentTarget.open)
								event.currentTarget.scrollIntoView({ block: 'nearest' });
						}}
					>
						<summary
							class="flex min-h-8 cursor-pointer list-none items-center justify-between gap-2 font-medium text-text-primary"
						>
							<span class="flex min-w-0 items-center gap-1.5">
								<span class="truncate">{preview.label}</span>
								<ChevronDown size={14} class="shrink-0 group-open:rotate-180" />
							</span>
							<Button
								size="sm"
								variant="secondary"
								onclick={(event) => {
									event.preventDefault();
									event.stopPropagation();
									copy = copyText(preview.text);
								}}
							>
								<Copy size={13} />
								{#if copy}
									{#await copy}Copying…{:then}Copied{:catch}Retry copy{/await}
								{:else}
									Copy
								{/if}
							</Button>
						</summary>
						<pre
							class="m-0 mt-2 max-h-36 overflow-y-auto text-xs leading-5 whitespace-pre-wrap text-text-primary select-text max-[380px]:text-[11px]">{preview.text}</pre>
					</details>
				</div>
			{/if}
		{:catch}
			<p role="alert" class="mt-3 text-danger">Couldn’t check this folder. Try again.</p>
		{/await}
	{/if}
</div>
