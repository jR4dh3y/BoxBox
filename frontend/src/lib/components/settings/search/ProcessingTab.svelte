<script lang="ts">
	/**
	 * Who processes data: the processor and its models, where data goes and what each folder
	 * sends there, and this month's limit and use. A processor fixed in the configuration shows
	 * here and cannot change.
	 */
	import { untrack } from 'svelte';
	import { Lock } from 'lucide-svelte';
	import type { ProcessingChoice, ProcessingStatus, Provider } from '#lib/api/processing.js';
	import type { SearchSettings } from '#lib/settings/search/searchSettings.svelte.js';
	import {
		PROVIDER_OPTIONS,
		destinationWord,
		kindsText,
		parseLimit,
		processingWord,
		usageLines
	} from '#lib/settings/search/words.js';
	import { Button, Input, Select, Spinner, Toggle } from '#lib/components/ui/index.js';
	import SettingsRow from '../SettingsRow.svelte';
	import { TONES } from './tones.js';

	let { settings }: { settings: SearchSettings } = $props();

	interface Draft {
		provider: Provider;
		endpoint: string;
		embedModel: string;
		readModel: string;
		requests: string;
		tokens: string;
	}

	function draftOf(status: ProcessingStatus): Draft {
		return {
			provider: status.provider,
			endpoint: status.endpoint,
			embedModel: status.embedModel,
			readModel: status.readModel,
			requests: status.limit.requests ? String(status.limit.requests) : '',
			tokens: status.limit.tokens ? String(status.limit.tokens) : ''
		};
	}

	const status = $derived(settings.processing.kind === 'ready' ? settings.processing.value : null);
	let draft = $state<Draft | null>(null);
	let saved = $state<string>('');
	// The form starts from what the server holds, and follows it until edited.
	$effect(() => {
		const current = status;
		untrack(() => {
			if (!current) return;
			const next = draftOf(current);
			if (draft === null || JSON.stringify(draft) === saved) draft = next;
			saved = JSON.stringify(next);
		});
	});
	const changed = $derived(draft !== null && JSON.stringify(draft) !== saved);
	const locked = $derived(status?.managedBy !== undefined);

	type Test =
		| { kind: 'idle' }
		| { kind: 'testing' }
		| { kind: 'done'; text: string; tone: 'success' | 'danger' };
	let test = $state<Test>({ kind: 'idle' });

	function choice(form: Draft): ProcessingChoice | null {
		const requests = parseLimit(form.requests);
		const tokens = parseLimit(form.tokens);
		if (requests === null || tokens === null) return null;
		return {
			provider: form.provider,
			endpoint: form.provider === 'gemini' ? '' : form.endpoint.trim(),
			embedModel: form.embedModel.trim(),
			readModel: form.readModel.trim(),
			limit: { requests, tokens }
		};
	}
	const picked = $derived(draft ? choice(draft) : null);

	async function runTest() {
		if (!picked) return;
		test = { kind: 'testing' };
		const result = await settings.test(picked);
		if (result.kind === 'failed') {
			test = { kind: 'done', text: result.message, tone: 'danger' };
			return;
		}
		const { embedFound, readFound } = result.check;
		test =
			embedFound && readFound
				? { kind: 'done', text: 'Both models answered.', tone: 'success' }
				: {
						kind: 'done',
						text:
							!embedFound && !readFound
								? 'Neither model was found.'
								: !embedFound
									? 'The search model was not found.'
									: 'The reading model was not found.',
						tone: 'danger'
					};
	}

	async function save() {
		if (!picked) return;
		test = { kind: 'idle' };
		if (await settings.saveProcessing(picked)) saved = JSON.stringify(draft);
	}
</script>

{#if settings.processing.kind === 'loading'}
	<div class="flex justify-center py-6"><Spinner /></div>
{:else if settings.processing.kind === 'failed'}
	<p class="m-0 text-[13px] text-danger" role="alert">{settings.processing.message}</p>
{:else if status && draft}
	{@const word = processingWord(status)}
	{@const where = destinationWord(status)}
	<div class="flex flex-col gap-5">
		<div class="px-2">
			<SettingsRow label="Who processes data">
				<div class="flex min-w-0 items-center gap-2">
					{#if locked}
						<span class="flex items-center gap-1 text-xs text-text-muted">
							<Lock size={12} />{status.managedBy === 'env'
								? 'Set in the environment'
								: 'Set in config.yaml'}
						</span>
					{/if}
					<div class="w-56 max-sm:w-44">
						<Select
							label="Who processes data"
							value={draft.provider}
							options={[...PROVIDER_OPTIONS]}
							disabled={locked}
							onchange={(value) => {
								const provider = PROVIDER_OPTIONS.find((option) => option.value === value)?.value;
								if (!provider || !draft) return;
								// Another processor starts from its own endpoint and models.
								if (provider !== status.provider)
									draft = { ...draft, provider, endpoint: '', embedModel: '', readModel: '' };
								else draft = { ...draftOf(status), requests: draft.requests, tokens: draft.tokens };
								test = { kind: 'idle' };
							}}
						/>
					</div>
				</div>
			</SettingsRow>
			{#if draft.provider !== 'off'}
				{#if draft.provider === 'gemini'}
					<SettingsRow label="API key">
						<span class="text-xs {status.keySet ? 'text-text-secondary' : 'text-danger'}">
							{status.keySet
								? 'In the server’s configuration'
								: 'Missing from the server’s configuration'}
						</span>
					</SettingsRow>
				{:else}
					<SettingsRow label="Endpoint">
						<div class="w-56 max-sm:w-full">
							<Input bind:value={draft.endpoint} placeholder="Default" disabled={locked} />
						</div>
					</SettingsRow>
				{/if}
				<SettingsRow label="Search model">
					<div class="w-56 max-sm:w-full">
						<Input bind:value={draft.embedModel} placeholder="Default" disabled={locked} />
					</div>
				</SettingsRow>
				<SettingsRow label="Reading model">
					<div class="w-56 max-sm:w-full">
						<Input bind:value={draft.readModel} placeholder="Default" disabled={locked} />
					</div>
				</SettingsRow>
			{/if}
			{#if status.provider !== 'off'}
				<SettingsRow label="State">
					<span
						class="text-xs {TONES[word.tone]}"
						title={status.state.kind === 'unreachable' ? status.state.reason : undefined}
					>
						{word.text}
					</span>
				</SettingsRow>
			{/if}
		</div>
		{#if !locked && (changed || draft.provider !== 'off')}
			<div class="-mt-2 flex flex-wrap items-center justify-end gap-2 px-2">
				{#if test.kind === 'done'}
					<span class="mr-auto text-xs {test.tone === 'success' ? 'text-success' : 'text-danger'}">
						{test.text}
					</span>
				{/if}
				{#if draft.provider !== 'off'}
					<Button
						variant="secondary"
						size="sm"
						disabled={test.kind === 'testing' || picked === null}
						onclick={() => void runTest()}
					>
						Test
					</Button>
				{/if}
				<Button
					variant="primary"
					size="sm"
					disabled={!changed || picked === null || settings.busy}
					onclick={() => void save()}
				>
					Save
				</Button>
			</div>
		{/if}

		{#if status.provider !== 'off'}
			<div class="flex flex-col gap-1">
				<h4 class="m-0 px-2 text-[15px] font-semibold text-text-primary">Where data goes</h4>
				<div class="px-2">
					<SettingsRow label="Destination">
						<span class="min-w-0 truncate text-xs {TONES[where.tone]}">{where.text}</span>
					</SettingsRow>
					{#each status.sends as send (send.folderId)}
						<SettingsRow label={send.path.split('/').at(-1) ?? send.path}>
							<span class="text-xs text-text-secondary">{kindsText(send.kinds)}</span>
						</SettingsRow>
					{:else}
						<SettingsRow label="Folders">
							<span class="text-xs text-text-secondary">None send anything yet</span>
						</SettingsRow>
					{/each}
				</div>
			</div>
		{/if}

		<div class="flex flex-col gap-1">
			<h4 class="m-0 px-2 text-[15px] font-semibold text-text-primary">This month</h4>
			<div class="px-2">
				<SettingsRow label="Used">
					<span class="text-right text-xs text-text-secondary">
						{usageLines(status).join(', ')}
					</span>
				</SettingsRow>
				<SettingsRow label="Request limit">
					<div class="w-32">
						<Input bind:value={draft.requests} placeholder="No limit" disabled={locked} />
					</div>
				</SettingsRow>
				<SettingsRow label="Token limit">
					<div class="w-32">
						<Input bind:value={draft.tokens} placeholder="No limit" disabled={locked} />
					</div>
				</SettingsRow>
				<SettingsRow label="Pause processing">
					<Toggle
						checked={status.paused}
						label="Pause processing"
						showLabel={false}
						disabled={settings.busy}
						onchange={(paused) => void settings.pauseProcessing(paused)}
					/>
				</SettingsRow>
			</div>
		</div>
	</div>
{/if}
