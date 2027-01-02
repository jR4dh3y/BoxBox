<script lang="ts">
	import type { Snippet } from 'svelte';
	import { X } from 'lucide-svelte';

	interface Props {
		open?: boolean;
		title?: string;
		size?: 'md' | 'lg' | 'xl' | 'settings';
		label?: string;
		/** Content that manages its own spacing and scrolling, like a two-pane layout, sets this false. */
		padded?: boolean;
		children: Snippet;
		heading?: Snippet;
		headerActions?: Snippet;
		footer?: Snippet;
		/** A dialog whose close does something lasting, such as cancel work, sets this false. */
		closeOnBackdrop?: boolean;
		onclose?: () => void;
	}

	let {
		open = false,
		title,
		label,
		size = 'md',
		padded = true,
		children,
		heading,
		headerActions,
		footer,
		closeOnBackdrop = true,
		onclose
	}: Props = $props();

	const widthClass = $derived(
		size === 'settings'
			? 'max-w-[960px] rounded-[20px] max-sm:mx-2'
			: size === 'xl'
				? 'max-w-2xl'
				: size === 'lg'
					? 'max-w-3xl'
					: 'max-w-md'
	);

	function handleBackdropClick(e: MouseEvent) {
		if (closeOnBackdrop && e.target === e.currentTarget) {
			onclose?.();
		}
	}

	function handleKeydown(e: KeyboardEvent) {
		if (e.key === 'Escape' && !e.defaultPrevented) {
			// A dialog opened from inside another one closes alone.
			e.stopPropagation();
			if (e.target instanceof HTMLOptionElement) return;
			onclose?.();
		}
	}

	let dialogEl = $state<HTMLDivElement | undefined>();

	$effect(() => {
		if (!open) return;
		const opener = document.activeElement;
		// Focus into the dialog so Escape/typing reach it immediately
		// (otherwise a keyboard opener like F2 leaves focus on the page behind).
		(
			dialogEl?.querySelector<HTMLElement>('[data-initial-focus]') ??
			dialogEl?.querySelector<HTMLElement>('input') ??
			dialogEl
		)?.focus();
		return () => {
			if (opener instanceof HTMLElement && opener.isConnected)
				opener.focus({ preventScroll: true });
		};
	});
</script>

{#if open}
	<div
		bind:this={dialogEl}
		class="fixed inset-0 z-50 flex items-center justify-center bg-black/55"
		role="dialog"
		aria-label={label ?? title}
		aria-modal="true"
		tabindex="-1"
		onclick={handleBackdropClick}
		onkeydown={handleKeydown}
	>
		<div
			class="mx-4 flex max-h-[90vh] w-full {widthClass} flex-col overflow-hidden {size ===
			'settings'
				? ''
				: 'rounded-xl'} border border-border-primary bg-surface-secondary shadow-2xl motion-safe:animate-pop-in"
		>
			{#if title}
				<div class="flex shrink-0 items-center justify-between gap-3 px-4 pt-3">
					{#if heading}{@render heading()}{:else}<h2
							class="min-w-0 truncate text-sm font-medium text-text-primary"
							{title}
						>
							{title}
						</h2>{/if}
					<div class="flex shrink-0 items-center gap-2">
						{@render headerActions?.()}
						<button
							type="button"
							class="grid size-8 cursor-pointer place-items-center rounded-md text-text-secondary transition-colors hover:bg-surface-elevated hover:text-text-primary"
							onclick={onclose}
							aria-label="Close"
						>
							<X size={16} />
						</button>
					</div>
				</div>
			{/if}
			<div
				class="min-h-0 flex-1 {padded
					? title
						? 'overflow-y-auto px-4 pt-2 pb-4'
						: 'overflow-y-auto p-4'
					: 'overflow-hidden'}"
			>
				{@render children()}
			</div>
			{#if footer}
				<div class="flex shrink-0 flex-wrap justify-end gap-2 px-4 pb-4">
					{@render footer()}
				</div>
			{/if}
		</div>
	</div>
{/if}
