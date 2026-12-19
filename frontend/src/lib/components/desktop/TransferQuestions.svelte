<script lang="ts">
	import { Button, Modal, Toggle } from '#lib/components/ui/index.js';
	import { questionView } from '#lib/browse/transferQuestionView.js';
	import { transferQuestions } from '#lib/browse/transferQuestions.svelte.js';
	import { jobsStore } from '#lib/stores/jobs.svelte.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import type { JobAnswer } from '#lib/api/jobQuestions.js';

	// Answers remembered for a batch go out as soon as its jobs ask.
	$effect(() => transferQuestions.answerRemembered(jobsStore.waiting));

	const current = $derived(transferQuestions.current);
	const view = $derived(
		current && questionView(current.question, settingsStore.current.dateFormat)
	);
	let applyToRest = $state(false);

	function answer(choice: JobAnswer) {
		if (!current) return;
		void transferQuestions.answer(current, choice, applyToRest);
		applyToRest = false;
	}

	function cancel() {
		if (!current) return;
		void transferQuestions.cancel(current);
		applyToRest = false;
	}
</script>

{#if current && view}
	<!-- Closing cancels the transfer, so a stray click outside does not. -->
	<Modal open title={view.title} closeOnBackdrop={false} onclose={cancel}>
		<div class="flex flex-col text-[13px] text-text-primary">
			{#if view.detail}
				<p class="m-0 pb-1.5 break-words text-text-secondary">{view.detail}</p>
			{/if}
			{#each view.rows as { label, value } (label)}
				<div class="flex min-h-[30px] items-center justify-between gap-4">
					<span class="shrink-0 text-text-secondary">{label}</span>
					<span class="min-w-0 truncate text-right" title={value}>{value}</span>
				</div>
			{/each}
			{#if view.canApplyToRest}
				<div class="flex min-h-[30px] items-center justify-between gap-4">
					<span class="text-text-secondary">Do this for the rest</span>
					<Toggle bind:checked={applyToRest} label="Do this for the rest" showLabel={false} />
				</div>
			{/if}
		</div>
		{#snippet footer()}
			{#if current.question.kind === 'noSpace'}
				<Button variant="secondary" onclick={cancel}>Cancel</Button>
			{/if}
			{#each view.choices as { answer: reply, label, variant } (reply)}
				<Button {variant} onclick={() => answer(reply)}>{label}</Button>
			{/each}
		{/snippet}
	</Modal>
{/if}
