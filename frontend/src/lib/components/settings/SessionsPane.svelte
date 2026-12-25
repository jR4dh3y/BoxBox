<script lang="ts">
	import { onMount } from 'svelte';
	import { ChevronLeft, Laptop, Monitor, RefreshCw } from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import {
		fetchSessions,
		revokeSession,
		type PairedDeviceInfo,
		type SessionInfo
	} from '#lib/api/people.js';
	import { revokePairedClient } from '#lib/api/connect.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { calendarDate, fullDate } from '#lib/utils/dateFormat.js';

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

	async function handleRevokeDevice(clientId: string) {
		if (revokingId) return;
		revokingId = clientId;
		actionError = null;
		try {
			await revokePairedClient(clientId);
			if (view.kind === 'ready') {
				view = {
					...view,
					pairedDevices: view.pairedDevices.filter((item) => item.clientId !== clientId)
				};
			}
		} catch (err) {
			actionError = err instanceof Error ? err.message : 'Unable to revoke paired device.';
		} finally {
			revokingId = null;
		}
	}

	onMount(() => {
		void load();
	});
</script>

<div class="flex flex-col gap-3 py-1">
	<div class="flex items-center justify-between gap-2 border-b border-border-secondary pb-2">
		<div class="flex items-center gap-2">
			<button
				type="button"
				class="flex h-7 w-7 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
				aria-label="Back to Account"
				onclick={onback}
			>
				<ChevronLeft size={16} />
			</button>
			<h3 class="m-0 text-sm font-medium text-text-primary">Sessions and paired devices</h3>
		</div>
		<Button variant="secondary" size="sm" onclick={() => void load()}>
			<RefreshCw size={13} />
			Refresh
		</Button>
	</div>

	{#if actionError}
		<p class="m-0 text-xs text-danger" role="alert">{actionError}</p>
	{/if}

	{#if view.kind === 'loading'}
		<div class="flex justify-center py-6"><Spinner /></div>
	{:else if view.kind === 'error'}
		<p class="m-0 text-[13px] text-danger" role="alert">{view.message}</p>
	{:else}
		<section class="flex flex-col gap-2">
			<h4 class="m-0 text-xs font-medium tracking-wide text-text-secondary uppercase">
				Browser sessions
			</h4>
			{#if view.sessions.length === 0}
				<p class="m-0 text-[13px] text-text-secondary">No active browser sessions.</p>
			{:else}
				<ul
					class="m-0 list-none divide-y divide-border-secondary rounded border border-border-secondary p-0"
				>
					{#each view.sessions as session (session.sessionId)}
						<li class="flex items-center justify-between gap-3 px-3 py-2.5">
							<div class="flex min-w-0 items-start gap-2.5">
								<Monitor size={16} class="mt-0.5 shrink-0 text-text-secondary" />
								<div class="min-w-0">
									<div class="flex items-center gap-2 text-[13px] font-medium text-text-primary">
										<span class="truncate">{session.deviceLabel}</span>
										{#if session.isCurrent}
											<span
												class="rounded bg-surface-tertiary px-1.5 py-0.5 text-[11px] text-text-secondary"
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

		<section class="flex flex-col gap-2">
			<h4 class="m-0 text-xs font-medium tracking-wide text-text-secondary uppercase">
				Paired devices
			</h4>
			{#if view.pairedDevices.length === 0}
				<p class="m-0 text-[13px] text-text-secondary">No paired desktop devices.</p>
			{:else}
				<ul
					class="m-0 list-none divide-y divide-border-secondary rounded border border-border-secondary p-0"
				>
					{#each view.pairedDevices as device (device.clientId)}
						<li class="flex items-center justify-between gap-3 px-3 py-2.5">
							<div class="flex min-w-0 items-start gap-2.5">
								<Laptop size={16} class="mt-0.5 shrink-0 text-text-secondary" />
								<div class="min-w-0">
									<div class="truncate text-[13px] font-medium text-text-primary">
										{device.clientName}
									</div>
									<p class="m-0 mt-0.5 text-xs text-text-secondary">
										{#if device.lastActivityAt}
											Last activity {fullDate(
												device.lastActivityAt,
												settingsStore.current.dateFormat
											)} ·
										{/if}
										Expires {calendarDate(device.expiresAt, settingsStore.current.dateFormat)}
									</p>
								</div>
							</div>
							<Button
								variant="secondary"
								size="sm"
								disabled={revokingId !== null}
								onclick={() => void handleRevokeDevice(device.clientId)}
							>
								{revokingId === device.clientId ? 'Revoking…' : 'Revoke'}
							</Button>
						</li>
					{/each}
				</ul>
			{/if}
		</section>
	{/if}
</div>
