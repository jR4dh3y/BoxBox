<script lang="ts">
	/**
	 * Quick Look: the file over a dimmed folder, with a band of controls and the folder's items
	 * that fades while the pointer rests. It follows the desktop app's Quick Look.
	 */
	import { onDestroy, untrack } from 'svelte';
	import { Music } from 'lucide-svelte';
	import type { FileInfo } from '#lib/api/files.js';
	import { getDownloadUrl, getPreviewUrl, saveFileContent } from '#lib/api/files.js';
	import { isNativePath, openDesktopFile } from '#lib/api/desktop.js';
	import { isTextEntryTarget } from '#lib/browse/fileShortcuts.js';
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import { rememberUse } from '#lib/browse/recentUse.js';
	import { Spinner } from '#lib/components/ui/index.js';
	import { loadPreviewComponent } from '#lib/components/preview/registry.js';
	import { QuickLookChrome } from '#lib/quickLook/chrome.svelte.js';
	import { clock, quickLookAction, quickLookFacts, quickLookKind } from '#lib/quickLook/content.js';
	import { MediaPlayback, sound } from '#lib/quickLook/media.svelte.js';
	import { PictureView, type ZoomChange } from '#lib/quickLook/picture.svelte.js';
	import { TextView } from '#lib/quickLook/text.svelte.js';
	import { TextEdit } from '#lib/quickLook/textEdit.svelte.js';
	import type { Rect } from '#lib/quickLook/zoom.js';
	import { toastStore } from '#lib/stores/toast.svelte.js';
	import { getFileIcon, getPreviewType } from '#lib/utils/fileTypes.js';
	import QuickLookBand from './QuickLookBand.svelte';
	import QuickLookControls from './QuickLookControls.svelte';

	let {
		file,
		items,
		onselect,
		onopenfolder,
		onfilesaved,
		onclose
	}: {
		file: FileInfo;
		/** The folder's items in their order, for the strip and the arrow keys. */
		items: FileInfo[];
		onselect: (item: FileInfo) => void;
		onopenfolder: (item: FileInfo) => void;
		onfilesaved: (item: FileInfo, session: AbortSignal) => void;
		onclose: () => void;
	} = $props();

	/** Room around the file, inside the window. */
	const MARGIN_X = 56;
	const MARGIN_Y = 36;
	const PDF_COLUMN = 960;
	const TEXT_SHEET = 1040;
	/** Between a text sheet and the band's controls. */
	const SHEET_GAP = 12;

	let root = $state<HTMLDivElement | null>(null);
	let width = $state(0);
	let height = $state(0);
	const stage = $derived<Rect>({
		x: MARGIN_X,
		y: MARGIN_Y,
		width: Math.max(1, width - MARGIN_X * 2),
		height: Math.max(1, height - MARGIN_Y * 2)
	});

	const chrome = new QuickLookChrome();
	const text = new TextView();
	const edit = new TextEdit();
	onDestroy(() => chrome.dispose());

	const kind = $derived(quickLookKind(file));
	const native = $derived(isNativePath(file.path));
	const previewUrl = $derived(getPreviewUrl(file.path));
	const index = $derived(items.findIndex((item) => item.path === file.path));
	// A refreshed listing passes a new object for the same file; the views follow its path only.
	const path = $derived(file.path);
	// One view per item, so a new item opens fitted and paused.
	const picture = $derived.by(() => {
		void path;
		return new PictureView(() => stage);
	});
	const media = $derived.by(() => {
		void path;
		return new MediaPlayback();
	});
	let videoSize = $state<{ path: string; width: number; height: number } | null>(null);

	const detail = $derived.by(() => {
		if (kind === 'picture' && picture.natural)
			return `${picture.natural.width} × ${picture.natural.height}`;
		if ((kind === 'video' || kind === 'audio') && media.duration > 0) return clock(media.duration);
		return null;
	});
	const facts = $derived(quickLookFacts(file, detail, index, items.length));

	// Closing returns the keyboard to where it was, so shortcuts keep working on the list.
	$effect(() => {
		const opener = untrack(() => document.activeElement);
		root?.focus({ preventScroll: true });
		return () => {
			if (opener instanceof HTMLElement && opener.isConnected)
				opener.focus({ preventScroll: true });
		};
	});

	$effect(() => {
		void stage;
		untrack(() => picture.follow());
	});

	// One volume for every file played; the element takes it whenever it changes.
	$effect(() => {
		void sound.volume;
		void sound.muted;
		media.applySound();
	});

	function sync(event: Event) {
		media.sync(event);
	}

	function step(delta: number) {
		chrome.activity();
		const next = items[index + delta];
		if (index >= 0 && next) onselect(next);
	}

	function act() {
		switch (quickLookAction(file, native)) {
			case 'open-folder':
				onopenfolder(file);
				break;
			case 'open-in-app':
				void openDesktopFile(file.path).catch((error: unknown) =>
					toastStore.error(error instanceof Error ? error.message : 'Open failed')
				);
				break;
			case 'download':
				rememberUse([file.path]);
				window.open(getDownloadUrl(file.path), '_blank');
				break;
		}
	}

	function zoom(change: ZoomChange) {
		chrome.activity();
		if (kind === 'picture') picture.change(change);
		else if (kind === 'text') text.change(change);
	}

	function keydown(event: KeyboardEvent) {
		chrome.activity();
		if (event.defaultPrevented) return;
		if (isTextEntryTarget(event.target)) {
			// Escape hands the keyboard back from the text; a second one closes.
			if (event.key === 'Escape') {
				event.preventDefault();
				root?.focus({ preventScroll: true });
			}
			return;
		}
		const onButton = event.target instanceof HTMLElement && event.target.closest('button');
		if (event.ctrlKey || event.metaKey) {
			const change: ZoomChange | null =
				event.key === '=' || event.key === '+'
					? 'in'
					: event.key === '-'
						? 'out'
						: event.key === '0'
							? 'fit'
							: null;
			if (change) {
				event.preventDefault();
				zoom(change);
			}
			return;
		}
		if (event.altKey) return;
		switch (event.key) {
			case ' ':
				if (onButton) return;
				onclose();
				break;
			case 'Escape':
				onclose();
				break;
			case 'Enter':
				if (onButton) return;
				act();
				break;
			case 'ArrowLeft':
			case 'ArrowUp':
				step(-1);
				break;
			case 'ArrowRight':
			case 'ArrowDown':
				step(1);
				break;
			case '+':
			case '=':
				zoom('in');
				break;
			case '-':
				zoom('out');
				break;
			case '0':
				zoom('fit');
				break;
			case '1':
				zoom('actual');
				break;
			case 'r':
				if (kind === 'picture') picture.rotate(true);
				break;
			case 'R':
				if (kind === 'picture') picture.rotate(false);
				break;
			case 'k':
				if (kind === 'video' || kind === 'audio') media.toggle();
				break;
			case 'w':
				if (kind === 'text') text.wrap = !text.wrap;
				break;
			default:
				return;
		}
		event.preventDefault();
	}

	function wheel(event: WheelEvent) {
		chrome.activity();
		if (kind !== 'picture') return;
		event.preventDefault();
		picture.wheel(event);
	}

	/** A click beside the file closes Quick Look; the file and the band take their own. */
	function clickBeside(event: MouseEvent) {
		if (event.target instanceof HTMLElement && event.target.dataset.quickLookBackdrop) onclose();
	}

	const pictureBox = $derived.by(() => {
		const rect = picture.rect;
		if (!rect) return null;
		const sideways = picture.quarters % 2 !== 0;
		const boxWidth = sideways ? rect.height : rect.width;
		const boxHeight = sideways ? rect.width : rect.height;
		return {
			left: rect.x + rect.width / 2 - boxWidth / 2,
			top: rect.y + rect.height / 2 - boxHeight / 2,
			width: boxWidth,
			height: boxHeight
		};
	});

	/** A video fitted to the stage, growing past its own size as players do. */
	const videoBox = $derived.by(() => {
		if (!videoSize || videoSize.path !== file.path) return null;
		const scale = Math.min(stage.width / videoSize.width, stage.height / videoSize.height);
		const boxWidth = videoSize.width * scale;
		const boxHeight = videoSize.height * scale;
		return {
			left: stage.x + (stage.width - boxWidth) / 2,
			top: stage.y + (stage.height - boxHeight) / 2,
			width: boxWidth,
			height: boxHeight
		};
	});

	const sheetWidth = $derived(Math.min(stage.width, kind === 'pdf' ? PDF_COLUMN : TEXT_SHEET));
	let bandControls = $state(0);
	/** A text sheet ends above the band, so its last lines, scrollbar and caret stay in view. */
	const sheetHeight = $derived(
		kind === 'pdf'
			? height - stage.y
			: Math.max(1, Math.min(stage.height, height - stage.y - bandControls - SHEET_GAP))
	);
	const Icon = $derived(getFileIcon(file.name, file.isDir));

	async function save(content: string) {
		const session = browseRequests.sessionSignal;
		const saved = await saveFileContent(file.path, content, session);
		if (!session.aborted) onfilesaved(saved, session);
	}
</script>

<svelte:window onkeydown={keydown} />

<!-- svelte-ignore a11y_click_events_have_key_events -->
<div
	bind:this={root}
	bind:clientWidth={width}
	bind:clientHeight={height}
	class="fixed inset-0 z-[1000] animate-fade-in overflow-hidden bg-black/84 text-sm leading-[1.4] text-white outline-none"
	role="dialog"
	aria-modal="true"
	aria-label="Quick Look: {file.name}"
	tabindex="-1"
	data-quick-look-backdrop="true"
	onclick={clickBeside}
	onpointermove={(event) => {
		chrome.activity();
		picture.move(event);
	}}
	onpointerup={() => picture.release()}
	onpointercancel={() => picture.release()}
	onwheel={wheel}
>
	{#key file.path}
		<div
			class="absolute inset-0 animate-fade-in"
			data-quick-look-backdrop="true"
			aria-live="polite"
		>
			{#if kind === 'picture' && picture.failed}
				<p
					class="absolute inset-0 m-auto flex max-w-[480px] items-center justify-center text-center text-white/75"
					data-quick-look-backdrop="true"
				>
					This picture could not be shown. It may be missing, or in a format the browser cannot
					draw.
				</p>
			{:else if kind === 'picture'}
				<!-- The keys zoom and turn it too; the pointer adds dragging and double clicks. -->
				<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
				<img
					src={previewUrl}
					alt={file.name}
					draggable="false"
					class={[
						'absolute max-w-none transition-transform duration-200 ease-out select-none',
						!pictureBox && 'opacity-0',
						picture.fitted && 'shadow-2xl',
						picture.pannable && (picture.dragging ? 'cursor-grabbing' : 'cursor-grab'),
						// A finger on a zoomed picture pans it instead of scrolling or zooming the page.
						picture.pannable && 'touch-none'
					]}
					style:left="{pictureBox?.left ?? 0}px"
					style:top="{pictureBox?.top ?? 0}px"
					style:width={pictureBox ? `${pictureBox.width}px` : undefined}
					style:height={pictureBox ? `${pictureBox.height}px` : undefined}
					style:transform="rotate({picture.quarters * 90}deg)"
					onload={(event) => {
						if (event.currentTarget instanceof HTMLImageElement)
							picture.loaded(event.currentTarget.naturalWidth, event.currentTarget.naturalHeight);
					}}
					onerror={() => (picture.failed = true)}
					onmousedown={(event) => {
						event.preventDefault();
						picture.press(event);
					}}
					onpointerdown={(event) => {
						// Touch sends its mouse events only after a tap, too late to start a drag.
						if (event.pointerType !== 'mouse') picture.grab(event);
					}}
				/>
			{:else if kind === 'video'}
				{#if media.failure}
					<p
						class="absolute inset-0 m-auto flex max-w-[480px] items-center justify-center text-center text-white/75"
						data-quick-look-backdrop="true"
					>
						{media.failure}
					</p>
				{:else}
					<!-- svelte-ignore a11y_media_has_caption -->
					<video
						src={previewUrl}
						autoplay
						playsinline
						preload="metadata"
						class={['absolute cursor-pointer bg-black shadow-2xl', !videoBox && 'opacity-0']}
						style:left="{videoBox?.left ?? 0}px"
						style:top="{videoBox?.top ?? 0}px"
						style:width={videoBox ? `${videoBox.width}px` : undefined}
						style:height={videoBox ? `${videoBox.height}px` : undefined}
						bind:this={media.element}
						onplay={sync}
						onpause={sync}
						ontimeupdate={sync}
						ondurationchange={sync}
						onloadedmetadata={(event) => {
							sync(event);
							const video = event.currentTarget;
							if (video instanceof HTMLVideoElement && video.videoWidth > 0)
								videoSize = { path: file.path, width: video.videoWidth, height: video.videoHeight };
						}}
						onerror={(event) => {
							const video = event.currentTarget;
							media.fail(video instanceof HTMLMediaElement ? video.error : null, 'video');
						}}
						onclick={() => media.toggle()}
					></video>
				{/if}
			{:else if kind === 'audio'}
				<div
					class="absolute inset-0 flex flex-col items-center justify-center gap-3.5"
					data-quick-look-backdrop="true"
				>
					<button
						type="button"
						class="cursor-pointer border-none bg-transparent p-0 text-accent"
						aria-label={media.paused ? 'Play' : 'Pause'}
						onclick={() => media.toggle()}
					>
						<Music size={128} strokeWidth={1} />
					</button>
					{#if media.failure}
						<p class="m-0 max-w-[480px] text-center text-white/75">{media.failure}</p>
					{/if}
				</div>
				<audio
					src={previewUrl}
					autoplay
					preload="metadata"
					bind:this={media.element}
					onplay={sync}
					onpause={sync}
					ontimeupdate={sync}
					ondurationchange={sync}
					onerror={(event) => {
						const audio = event.currentTarget;
						media.fail(audio instanceof HTMLMediaElement ? audio.error : null, 'audio');
					}}
				></audio>
			{:else if kind === 'pdf' || kind === 'text' || kind === 'document'}
				{@const previewType = getPreviewType(file.name)}
				<div
					class={[
						'absolute overflow-hidden shadow-2xl',
						kind === 'pdf'
							? 'bg-white'
							: 'rounded-[10px] border border-border-secondary bg-surface-primary'
					]}
					style:left="{stage.x + (stage.width - sheetWidth) / 2}px"
					style:top="{stage.y}px"
					style:width="{sheetWidth}px"
					style:height="{sheetHeight}px"
				>
					{#await loadPreviewComponent(previewType)}
						<div class="flex size-full items-center justify-center"><Spinner /></div>
					{:then Preview}
						{#if Preview && kind === 'text'}
							<Preview
								url={previewUrl}
								filename={file.name}
								onSave={save}
								fontSize={text.size}
								wrap={text.wrap}
								{edit}
							/>
						{:else if Preview && previewType === 'office'}
							<Preview
								url={previewUrl}
								filename={file.name}
								downloadUrl={native ? '' : getDownloadUrl(file.path)}
							/>
						{:else if Preview}
							<Preview url={previewUrl} filename={file.name} />
						{/if}
					{/await}
				</div>
			{:else}
				<div
					class="absolute flex flex-col items-center justify-center gap-3.5"
					style:left="{stage.x}px"
					style:top="{stage.y}px"
					style:width="{stage.width}px"
					style:height="{stage.height - 120}px"
					data-quick-look-backdrop="true"
				>
					<Icon
						size={128}
						strokeWidth={1}
						class={file.isDir ? 'text-folder' : 'text-text-secondary'}
					/>
					<p class="m-0 font-medium text-white/92">{file.name}</p>
					{#if !file.isDir}
						<p class="m-0 max-w-[520px] text-center text-white/60">
							There is no preview for this kind of file.
						</p>
					{/if}
				</div>
			{/if}
		</div>
	{/key}

	<QuickLookBand
		{file}
		{items}
		{index}
		{facts}
		{width}
		{native}
		frosted={kind === 'picture' && picture.rect
			? { left: picture.rect.x, width: picture.rect.width }
			: null}
		shown={chrome.shown}
		onhover={(hovered) => chrome.hover(hovered)}
		onfocus={(focused) => chrome.focus(focused)}
		{onselect}
		onact={act}
		{onclose}
		bind:controls={bandControls}
	>
		<QuickLookControls {kind} {picture} {media} {text} {edit} onzoom={zoom} />
	</QuickLookBand>
</div>
