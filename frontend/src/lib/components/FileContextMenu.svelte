<script lang="ts">
	import ContextMenu from '#lib/components/ui/ContextMenu.svelte';
	import { useTemplates } from '#lib/browse/templateMenu.svelte.js';
	import {
		getFileContextMenuItems,
		type FileContextMenuOptions
	} from '#lib/utils/fileContextMenu.js';

	interface Props extends Pick<
		FileContextMenuOptions,
		'items' | 'canPaste' | 'favoritePaths' | 'canCreate' | 'readOnly' | 'selectable' | 'recent'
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
		recent,
		x,
		y,
		onSelect,
		onClose
	}: Props = $props();

	const templates = useTemplates(() => !recent);
	const menuItems = $derived(
		getFileContextMenuItems({
			items,
			canPaste,
			favoritePaths,
			canCreate,
			readOnly,
			selectable,
			recent,
			templates: templates.current
		})
	);
</script>

<ContextMenu items={menuItems} {x} {y} {onSelect} {onClose} />
