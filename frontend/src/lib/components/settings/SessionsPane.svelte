<script lang="ts">
	import PaneHeader from './PaneHeader.svelte';
	import { onMount } from 'svelte';
	import PairingCodeSettings from './PairingCodeSettings.svelte';
	import { Monitor, RefreshCw } from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import {
		fetchSessions,
		revokeSession,
		type PairedDeviceInfo,
		type SessionInfo
	} from '#lib/api/people.js';
	import { AccountPairing } from '#lib/settings/pairing.svelte.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { fullDate } from '#lib/utils/dateFormat.js';

	let { onback }: { onback: () => void } = $props();

	let view = $state<
		| { kind: 'loading' }
		| { kind: 'error'; message: string }
		| { kind: 'ready'; sessions: SessionInfo[]; pairedDevices: PairedDeviceInfo[] }
	>({ kind: 'loading' });
	let revokingId = $state<string | null>(null);
	let actionError = $state<string | null>(null);

	async function load() {
		view = { kind: 'loading' };
		actionError = null;
		try {
			const res = await fetchSessions();
			view = { kind: 'ready', sessions: res.sessions, pairedDevices: res.pairedDevices };
		} catch (err) {
			view = {
				kind: 'error',
				message: err instanceof Error ? err.message : 'Unable to load active sessions.'
			};
		}
	}

	async function handleRevokeSession(sessionId: string) {
		if (revokingId) return;
		revokingId = sessionId;
		actionError = null;
		try {
			await revokeSession(sessionId);
			if (view.kind === 'ready') {
				view = {
					...view,
					sessions: view.sessions.filter((item) => item.sessionId !== sessionId)
				};
			}
		} catch (err) {
			actionError = err instanceof Error ? err.message : 'Unable to revoke session.';
		} finally {
			revokingId = null;
		}
	}

	const pairing = new AccountPairing();
	onMount(() => {
		void load();
		pairing.start();
		return () => pairing.dispose();
	});
</script>

<svelte:window onfocus={() => pairing.refresh()} />

<div class="flex flex-col gap-4">
	<PaneHeader title="Devices" {onback}>
		<Button
			variant="secondary"
			size="sm"
			onclick={() => {
				void load();
				void pairing.refresh();
			}}
		>
			<RefreshCw size={13} />
			Refresh
		</Button>
	</PaneHeader>

	{#if actionError}
		<p class="m-0 text-xs text-danger" role="alert">{actionError}</p>
	{/if}

	{#if view.kind === 'loading'}
		<div class="flex justify-center py-6"><Spinner /></div>
	{:else if view.kind === 'error'}
		<p class="m-0 text-[13px] text-danger" role="alert">{view.message}</p>
	{:else}
		<section class="flex flex-col gap-2">
			<h4 class="m-0 text-[15px] font-semibold text-text-primary">Browser sessions</h4>
			{#if view.sessions.length === 0}
				<p class="m-0 text-[13px] text-text-secondary">No active browser sessions.</p>
			{:else}
				<ul
					class="m-0 list-none divide-y divide-border-secondary rounded-xl bg-surface-primary p-0"
				>
					{#each view.sessions as session (session.sessionId)}
						<li class="flex items-center justify-between gap-3 px-4 py-4">
							<div class="flex min-w-0 items-start gap-2.5">
								<Monitor size={22} class="mt-1 shrink-0 text-accent" />
								<div class="min-w-0">
									<div class="flex items-center gap-2 text-[13px] font-medium text-text-primary">
										<span class="truncate">{session.deviceLabel}</span>
										{#if session.isCurrent}
											<span
												class="shrink-0 rounded bg-accent/15 px-1.5 py-0.5 text-[11px] text-text-secondary"
											>
												This device
											</span>
										{/if}
									</div>
									<p class="m-0 mt-0.5 text-xs text-text-secondary">
										Last activity {fullDate(
											session.lastActivityAt || session.expiresAt,
											settingsStore.current.dateFormat
										)}
									</p>
								</div>
							</div>
							{#if !session.isCurrent}
								<Button
									variant="secondary"
									size="sm"
									disabled={revokingId !== null}
									onclick={() => void handleRevokeSession(session.sessionId)}
								>
									{revokingId === session.sessionId ? 'Revoking…' : 'Revoke'}
								</Button>
							{/if}
						</li>
					{/each}
				</ul>
			{/if}
		</section>
	{/if}
	<PairingCodeSettings {pairing} devices={view.kind === 'ready' ? view.pairedDevices : []} />
</div>
