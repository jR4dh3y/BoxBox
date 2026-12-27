<script lang="ts">
	import { Laptop, Copy } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/index.js';
	import type { AccountPairing } from '#lib/settings/pairing.svelte.js';
	import type { PairedDeviceInfo } from '#lib/api/people.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { calendarDate, fullDate } from '#lib/utils/dateFormat.js';

	let { pairing, devices }: { pairing: AccountPairing; devices: PairedDeviceInfo[] } = $props();
	const dateFormat = $derived(settingsStore.current.dateFormat);
</script>

{#if pairing.clients.kind === 'ready' && pairing.clients.clients.length}
	<section class="flex flex-col gap-2">
		<h4 class="text-[15px] font-semibold">Paired desktops</h4>
		<ul class="m-0 list-none divide-y divide-border-secondary rounded-xl bg-surface-primary p-0">
			{#each pairing.clients.clients as client (client.clientId)}
				{@const activity = devices.find(
					(device) => device.clientId === client.clientId
				)?.lastActivityAt}
				<li class="flex items-center gap-3 p-4">
					<Laptop size={22} class="shrink-0 text-accent" />
					<div class="min-w-0 flex-1">
						<div class="truncate text-[13px] font-medium">{client.clientName}</div>
						<p class="mt-1 text-xs text-text-secondary">
							{activity ? 'Last activity' : 'Paired'}
							{fullDate(activity ?? client.createdAt, dateFormat)} · Expires {calendarDate(
								client.expiresAt,
								dateFormat
							)}
						</p>
					</div>
					<Button
						variant="secondary"
						size="sm"
						disabled={pairing.revoking !== null}
						onclick={() => pairing.revoke(client.clientId)}
					>
						{pairing.revoking === client.clientId ? 'Revoking…' : 'Revoke'}
					</Button>
				</li>
			{/each}
		</ul>
	</section>
{/if}
{#if pairing.connectionError}
	<p class="text-[13px] text-danger" role="alert">{pairing.connectionError}</p>
{/if}

<section class="mt-2 flex flex-col gap-3 rounded-2xl bg-surface-primary p-5">
	<h4 class="flex items-center gap-2 text-[15px] font-semibold">
		<Laptop size={20} class="text-accent" />Pair a desktop
	</h4>
	{#if pairing.state.kind === 'ready'}
		<div role="status">
			<div class="flex flex-wrap items-center justify-between gap-3">
				<code class="text-2xl tracking-wider select-all">{pairing.state.pairing.code}</code>
				<Button variant="secondary" size="sm" onclick={() => pairing.copy()}>
					<Copy size={14} />{pairing.copied ? 'Copied' : 'Copy code'}
				</Button>
			</div>
			<p class="mt-2 text-xs text-text-secondary">
				Enter in BoxBox Desktop by {new Date(pairing.state.pairing.expiresAt).toLocaleTimeString()}.
			</p>
		</div>
	{:else if pairing.state.kind === 'closed'}
		<p class="text-[13px] text-text-secondary" role="status">Code used or expired.</p>
	{/if}
	<form
		class="flex flex-wrap items-center gap-3"
		onsubmit={(event) => {
			event.preventDefault();
			void pairing.generate();
		}}
	>
		<input
			type="password"
			autocomplete="current-password"
			required
			bind:value={pairing.password}
			disabled={pairing.state.kind === 'generating'}
			aria-label="Confirm your password"
			placeholder="Confirm your password"
			class="h-10 min-w-0 flex-1 basis-44 rounded-lg border border-border-primary bg-surface-secondary px-3 text-sm focus:border-accent focus:outline-none"
		/>
		<Button type="submit" disabled={pairing.state.kind === 'generating' || !pairing.password}>
			{pairing.state.kind === 'generating'
				? 'Generating…'
				: pairing.state.kind === 'ready'
					? 'Replace pairing code'
					: 'Generate pairing code'}
		</Button>
	</form>
	{#if pairing.error}<p class="text-[13px] text-danger" role="alert">{pairing.error}</p>{/if}
</section>
