<script lang="ts">
	/** The toolbar's "+" menu. Loaded on first open, so it stays out of the browse page's first download. */
	import ContextMenu from '#lib/components/ui/ContextMenu.svelte';
	import { useTemplates } from '#lib/browse/templateMenu.svelte.js';
	import { addMenuItems, toAddAction, type AddAction } from '#lib/utils/addMenu.js';

	let {
		x,
		y,
		canCreate,
		canUpload,
		canPaste,
		onSelect,
		onClose
	}: {
		x: number;
		y: number;
		canCreate: boolean;
		canUpload: boolean;
		canPaste: boolean;
		onSelect: (action: AddAction) => void;
		onClose: () => void;
	} = $props();

	const templates = useTemplates();
	const items = $derived(addMenuItems(canCreate, canUpload, canPaste, templates.current));
</script>

<ContextMenu
	{items}
	{x}
	{y}
	onSelect={(id) => {
		const action = toAddAction(id);
		if (action) onSelect(action);
	}}
	{onClose}
/>
