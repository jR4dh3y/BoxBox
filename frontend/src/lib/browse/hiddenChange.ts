/** What the item menu's Hide or Unhide does to a selection. Only the menu and its actions load it. */
import type { FileInfo } from '#lib/api/files.js';
import { isHidden } from './hidden.js';

/** Hidden by its folder's .hidden alone, so Unhide shows it again. */
export function canUnhide(item: Pick<FileInfo, 'name' | 'hidden' | 'insideHidden'>): boolean {
	return item.hidden === true && !item.insideHidden && !item.name.startsWith('.');
}

/** The menu's Hide or Unhide for a selection, and the items it changes. */
export type HiddenChange =
	{ kind: 'hide'; items: FileInfo[] } | { kind: 'unhide'; items: FileInfo[] };

/** Hide while anything selected is shown, as Pin does for a folder; else Unhide. */
export function hiddenChange(items: readonly FileInfo[]): HiddenChange {
	const shown = items.filter((item) => !isHidden(item));
	return shown.length > 0
		? { kind: 'hide', items: shown }
		: { kind: 'unhide', items: items.filter(canUnhide) };
}
