<script lang="ts">
	import { Check, Copy, Laptop } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/index.js';
	import type { AccountPairing } from '#lib/settings/pairing.svelte.js';
	import type { PairedDeviceInfo } from '#lib/api/people.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { accountStore } from '#lib/stores/account.svelte.js';
	import { fullDate } from '#lib/utils/dateFormat.js';
	import { shakeElement } from '#lib/utils/shake.js';

	let { pairing, devices }: { pairing: AccountPairing; devices: PairedDeviceInfo[] } = $props();
	const dateFormat = $derived(settingsStore.current.dateFormat);
	let passwordEl = $state<HTMLInputElement | null>(null);

	function formatRemaining(seconds: number): string {
		const mins = Math.floor(seconds / 60);
		const secs = seconds % 60;
		return `${mins}:${String(secs).padStart(2, '0')}`;
	}
</script>

{#if pairing.clients.kind === 'ready' && pairing.clients.clients.length}
	<section class="flex flex-col gap-2">
		<h4 class="text-[15px] font-semibold">Paired desktops</h4>
		<ul class="m-0 list-none divide-y divide-border-secondary rounded-xl bg-surface-primary p-0">
			{#each pairing.clients.clients as client (client.clientId)}
				{@const activity = devices.find(
					(device) => device.clientId === client.clientId
				)?.lastActivityAt}
				<li class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 px-3.5 py-2.5">
					<div class="flex min-w-0 items-center gap-2.5">
						<Laptop size={18} class="shrink-0 text-accent" />
						<span class="truncate text-[13px] font-medium">{client.clientName}</span>
					</div>
					<div class="flex shrink-0 items-center gap-3">
						<span class="text-xs text-text-secondary tabular-nums">
							{activity ? 'Last activity' : 'Paired'}
							{fullDate(activity ?? client.createdAt, dateFormat)}
						</span>
						<Button
							variant="secondary"
							size="sm"
							disabled={pairing.revoking !== null}
							onclick={() => pairing.revoke(client.clientId)}
						>
							{pairing.revoking === client.clientId ? 'Revoking…' : 'Revoke'}
						</Button>
					</div>
				</li>
			{/each}
		</ul>
	</section>
{/if}
{#if pairing.connectionError}
	<p class="text-[13px] text-danger" role="alert">{pairing.connectionError}</p>
{/if}

<section class="flex flex-col gap-3 rounded-2xl bg-surface-primary p-4">
	<div class="flex items-center justify-between gap-3">
		<h4 class="flex shrink-0 items-center gap-2 text-[15px] font-semibold">
			<Laptop size={18} class="text-accent" />Pair a desktop
		</h4>
		{#if pairing.state.kind === 'ready'}
			<span class="text-xs text-text-secondary tabular-nums" role="timer">
				{formatRemaining(pairing.remainingSeconds)}
			</span>
		{:else if pairing.error}
			<span class="truncate text-xs text-danger" role="alert">{pairing.error}</span>
		{/if}
	</div>
	{#if pairing.state.kind === 'ready'}
		<div class="flex flex-wrap items-center justify-between gap-3" role="status">
			<code class="text-2xl font-semibold tracking-wider select-all">
				{pairing.state.pairing.code}
			</code>
			<Button variant="secondary" size="sm" onclick={() => pairing.copy()}>
				<Copy size={14} />{pairing.copied ? 'Copied' : 'Copy code'}
			</Button>
		</div>
		{#if pairing.error}
			<p class="m-0 text-xs text-danger" role="alert">{pairing.error}</p>
		{/if}
	{:else if pairing.state.kind === 'paired'}
		<div class="flex flex-wrap items-center justify-between gap-3" role="status">
			<span class="flex items-center gap-2 text-sm text-text-primary">
				<Check size={16} class="shrink-0 text-accent" />
				{pairing.state.clientName} paired
			</span>
			<Button variant="secondary" size="sm" onclick={() => pairing.reset()}>Pair another</Button>
		</div>
	{:else}
		{@const expired = pairing.state.kind === 'expired'}
		{@const prompt = expired ? 'Expired — enter password again' : 'Confirm your password'}
		<form
			class="flex flex-wrap items-center gap-2.5"
			onsubmit={async (event) => {
				event.preventDefault();
				await pairing.generate();
				if (pairing.error) {
					shakeElement(passwordEl);
					passwordEl?.focus({ preventScroll: true });
				}
			}}
		>
			{#if accountStore.me?.username}
				<input
					type="hidden"
					name="username"
					autocomplete="username"
					value={accountStore.me.username}
				/>
			{/if}
			<input
				bind:this={passwordEl}
				name="password"
				type="password"
				autocomplete="current-password"
				required
				aria-invalid={pairing.error ? 'true' : undefined}
				bind:value={pairing.password}
				disabled={pairing.state.kind === 'generating'}
				oninput={() => {
					if (pairing.error) pairing.error = '';
				}}
				aria-label={prompt}
				placeholder={prompt}
				class="h-10 min-w-0 flex-1 basis-44 rounded-lg border bg-surface-secondary px-3 text-sm focus:outline-none {pairing.error
					? 'border-danger focus:border-danger'
					: 'border-border-primary focus:border-accent'}"
			/>
			<Button type="submit" disabled={pairing.state.kind === 'generating' || !pairing.password}>
				{pairing.state.kind === 'generating' ? 'Generating…' : 'Generate code'}
			</Button>
		</form>
	{/if}
</section>
