<script lang="ts">
	import ContextMenu from '#lib/components/ui/ContextMenu.svelte';
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { savedViews } from '#lib/library/saved.svelte.js';
	import { useTemplates } from '#lib/browse/templateMenu.svelte.js';
	import {
		getFileContextMenuItems,
		type FileContextMenuOptions
	} from '#lib/utils/fileContextMenu.js';

	interface Props extends Pick<
		FileContextMenuOptions,
		'items' | 'canPaste' | 'favoritePaths' | 'canCreate' | 'readOnly' | 'selectable' | 'listing'
	> {
		x: number;
		y: number;
		onSelect: (action: string) => void;
		onClose: () => void;
	}

	let {
		items,
		canPaste,
		favoritePaths,
		canCreate,
		readOnly,
		selectable,
		listing,
		x,
		y,
		onSelect,
		onClose
	}: Props = $props();

	const templates = useTemplates(() => listing === undefined || listing === 'folder');
	// Collections are this server's; the desktop's own files cannot join one.
	const web = !isLocalDesktop();
	if (web) savedViews.ensure();
	const menuItems = $derived(
		getFileContextMenuItems({
			items,
			canPaste,
			favoritePaths,
			canCreate,
			readOnly,
			selectable,
			listing,
			collections: web ? savedViews.collections : undefined,
			templates: templates.current
		})
	);
	// A page that is no folder offers nothing for its empty space.
	$effect(() => {
		if (menuItems.length === 0) onClose();
	});
</script>

{#if menuItems.length > 0}
	<ContextMenu items={menuItems} {x} {y} {onSelect} {onClose} />
{/if}
