<script lang="ts">
	import {
		AArrowDown,
		AArrowUp,
		Check,
		Minus,
		Pause,
		Play,
		Plus,
		RotateCcw,
		RotateCw,
		TextWrap,
		Volume1,
		Volume2,
		VolumeX
	} from 'lucide-svelte';
	import { clock, percent, type QuickLookKind } from '#lib/quickLook/content.js';
	import {
		setVolume,
		sound,
		speaker,
		stepVolume,
		toggleMuted,
		type MediaPlayback
	} from '#lib/quickLook/media.svelte.js';
	import type { PictureView, ZoomChange } from '#lib/quickLook/picture.svelte.js';
	import type { TextView } from '#lib/quickLook/text.svelte.js';
	import type { TextEdit } from '#lib/quickLook/textEdit.svelte.js';
	import GlassButton from './GlassButton.svelte';
	import GlassSlider from './GlassSlider.svelte';

	let {
		kind,
		picture,
		media,
		text,
		edit,
		onzoom
	}: {
		kind: QuickLookKind;
		picture: PictureView;
		media: MediaPlayback;
		text: TextView;
		edit: TextEdit;
		onzoom: (change: ZoomChange) => void;
	} = $props();

	const readingClass =
		'flex h-[30px] min-w-16 shrink-0 cursor-pointer items-center justify-center rounded-md border-none bg-transparent px-1.5 text-xs text-white/85 tabular-nums hover:bg-white/10';
	const divider = 'mx-1 h-[18px] w-px shrink-0 bg-white/18';
</script>

{#if kind === 'picture'}
	<GlassButton title="Zoom out" disabled={picture.fitted} onclick={() => onzoom('out')}>
		<Minus size={18} />
	</GlassButton>
	<button
		type="button"
		class="{readingClass} min-w-[84px]"
		title={picture.fitted ? 'Actual size' : 'Fit'}
		onclick={() => onzoom(picture.fitted ? 'actual' : 'fit')}
	>
		{picture.fitted ? `Fit · ${percent(picture.scale)}` : percent(picture.scale)}
	</button>
	<GlassButton title="Zoom in" disabled={!picture.canZoomIn} onclick={() => onzoom('in')}>
		<Plus size={18} />
	</GlassButton>
	<span class={divider}></span>
	<GlassButton title="Rotate left" onclick={() => picture.rotate(false)}>
		<RotateCcw size={18} />
	</GlassButton>
	<GlassButton title="Rotate right" onclick={() => picture.rotate(true)}>
		<RotateCw size={18} />
	</GlassButton>
{:else if kind === 'text'}
	<GlassButton title="Wrap lines" pressed={text.wrap} onclick={() => (text.wrap = !text.wrap)}>
		<TextWrap size={18} />
	</GlassButton>
	<span class={divider}></span>
	<GlassButton title="Smaller text" disabled={!text.canShrink} onclick={() => onzoom('out')}>
		<AArrowDown size={18} />
	</GlassButton>
	<button type="button" class={readingClass} title="Reset text size" onclick={() => onzoom('fit')}>
		{percent(text.scale)}
	</button>
	<GlassButton title="Larger text" disabled={!text.canGrow} onclick={() => onzoom('in')}>
		<AArrowUp size={18} />
	</GlassButton>
	<!-- One control that says where the file stands: nothing until it is edited, Save while it
	     has changes, Saving while it saves, and Saved afterwards. -->
	{#if edit.status.kind !== 'clean'}
		<span class={divider}></span>
	{/if}
	{#if edit.status.kind === 'saved'}
		<span class="flex h-[30px] items-center gap-1 px-1.5 text-white/60">
			<Check size={14} />
			Saved
		</span>
	{:else if edit.status.kind === 'saving'}
		<GlassButton title="Saving" words disabled onclick={() => undefined}>Saving…</GlassButton>
	{:else if edit.status.kind === 'dirty' || edit.status.kind === 'failed'}
		{#if edit.status.kind === 'failed'}
			<span class="max-w-60 truncate text-danger" title={edit.status.message}>
				{edit.status.message}
			</span>
		{/if}
		<GlassButton title="Save (Ctrl+S)" words disabled={!edit.canSave} onclick={() => edit.save()}>
			Save
		</GlassButton>
	{/if}
{:else if (kind === 'video' || kind === 'audio') && !media.failure}
	{@const icon = speaker()}
	<div class="flex w-[min(52vw,520px)] items-center gap-1.5">
		<GlassButton title={media.paused ? 'Play' : 'Pause'} onclick={() => media.toggle()}>
			{#if media.paused}<Play size={18} />{:else}<Pause size={18} />{/if}
		</GlassButton>
		<span class="min-w-10 shrink-0 text-center tabular-nums">{clock(media.position)}</span>
		<div class="min-w-20 flex-1">
			<GlassSlider
				label="Seek"
				value={media.share}
				fill="var(--color-accent)"
				onchange={(share) => media.seek(share)}
			/>
		</div>
		<span class="min-w-10 shrink-0 text-center tabular-nums">{clock(media.duration)}</span>
		<GlassButton title={sound.muted ? 'Unmute' : 'Mute'} onclick={toggleMuted}>
			{#if icon === 'muted'}<VolumeX size={18} />{:else if icon === 'low'}<Volume1
					size={18}
				/>{:else}<Volume2 size={18} />{/if}
		</GlassButton>
		<div class="w-[72px] shrink-0">
			<GlassSlider
				label="Volume"
				value={sound.muted ? 0 : sound.volume}
				fill="white"
				onchange={setVolume}
				onwheel={(event) => stepVolume(event.deltaY)}
			/>
		</div>
	</div>
{/if}
