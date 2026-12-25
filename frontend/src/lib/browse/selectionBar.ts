/**
 * The bar along the bottom of a touch screen while items are selected: the actions people
 * reach for most, so they need not open each item's menu. The rest stay under More.
 */
import { supportsServerTransfer } from '#lib/api/desktop.js';
import { Copy, Inbox, Scissors, Share2, Trash2 } from 'lucide-svelte';

export type SelectionAction = 'share' | 'add-to-shelf' | 'copy' | 'cut' | 'delete';

export interface SelectionButton {
	id: SelectionAction;
	label: string;
	icon: typeof Copy;
	disabled: boolean;
}

export function selectionButtons(
	items: readonly { path: string }[],
	readOnly: boolean
): SelectionButton[] {
	return [
		{
			id: 'share',
			label: 'Share',
			icon: Share2,
			// A link shares one file or folder.
			disabled: items.length !== 1 || !supportsServerTransfer(items)
		},
		{
			id: 'add-to-shelf',
			label: 'Shelf',
			icon: Inbox,
			disabled: items.length === 0 || !supportsServerTransfer(items)
		},
		{ id: 'copy', label: 'Copy', icon: Copy, disabled: items.length === 0 },
		{ id: 'cut', label: 'Cut', icon: Scissors, disabled: readOnly || items.length === 0 },
		{ id: 'delete', label: 'Delete', icon: Trash2, disabled: readOnly || items.length === 0 }
	];
}

/** What the toast says after Copy or Cut, since the paste happens somewhere else. */
export function clipboardHint(action: 'copy' | 'cut', count: number): string {
	const what = count === 1 ? '1 item' : `${count} items`;
	return `${action === 'copy' ? 'Copied' : 'Cut'} ${what}. Open a folder, then tap + and Paste.`;
}

/** Whether two selections hold the same items, so a finished command may end the one it took. */
export function sameSelection(
	a: readonly { path: string }[],
	b: readonly { path: string }[]
): boolean {
	const paths = new Set(a.map((item) => item.path));
	return a.length === b.length && b.every((item) => paths.has(item.path));
}
