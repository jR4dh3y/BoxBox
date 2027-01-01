<script lang="ts">
	import { AlertTriangle, X } from 'lucide-svelte';
	import Button from '#lib/components/ui/Button.svelte';
	import Spinner from '#lib/components/ui/Spinner.svelte';
	import { authStore } from '#lib/stores/auth.svelte.js';

	let { isLoginPage }: { isLoginPage: boolean } = $props();
</script>

{#if authStore.authAlert}
	<div
		class="fixed right-4 z-[200] flex w-[calc(100vw-2rem)] max-w-lg items-start gap-3 rounded-lg border px-4 py-3 shadow-lg {isLoginPage
			? 'top-4'
			: 'bottom-11'} {authStore.authAlert.kind === 'terminal'
			? 'border-warning/40 bg-warning/10 text-warning'
			: 'border-danger/30 bg-danger/10 text-danger'}"
		role="alert"
		aria-live="assertive"
	>
		<AlertTriangle size={18} class="mt-0.5 shrink-0" />
		<div class="flex-1 space-y-2">
			<p class="m-0 text-sm">{authStore.authAlert.message}</p>
			{#if authStore.authAlert.kind === 'transient' && authStore.authAlert.source === 'restore'}
				<Button
					type="button"
					variant="secondary"
					size="sm"
					disabled={authStore.isRestoringSession || authStore.isLoading}
					onclick={() => authStore.initialize()}
				>
					{#if authStore.isRestoringSession}
						<Spinner size="sm" />
						<span>Retrying...</span>
					{:else}
						<span>Retry session</span>
					{/if}
				</Button>
			{/if}
		</div>
		<button
			type="button"
			class="shrink-0 rounded p-0.5 transition-colors hover:bg-surface-elevated"
			onclick={() => authStore.clearAuthAlert()}
			aria-label="Dismiss authentication alert"
		>
			<X size={16} />
		</button>
	</div>
{/if}
