/**
 * Which items are hidden. A dot name hides an item, as does its folder's .hidden file, which
 * Nautilus, Thunar and Dolphin read too. Hide and Unhide (`hiddenChange.ts`) edit that file, so a
 * dot name stays hidden until it is renamed.
 */
import type { FileInfo } from '#lib/api/files.js';

export function isHidden(item: Pick<FileInfo, 'name' | 'hidden'>): boolean {
	return item.hidden === true || item.name.startsWith('.');
}
