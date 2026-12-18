import type { FileInfo } from '#lib/api/files.js';
import { getFileTypeDescription, getPreviewType } from '#lib/utils/fileTypes.js';
import { formatFileSize } from '#lib/utils/format.js';

/** What Quick Look draws an item as, known from its name. */
export type QuickLookKind =
	'picture' | 'video' | 'audio' | 'pdf' | 'text' | 'document' | 'folder' | 'other';

export function quickLookKind(item: FileInfo): QuickLookKind {
	if (item.isDir) return 'folder';
	switch (getPreviewType(item.name)) {
		case 'image':
			return 'picture';
		case 'video':
			return 'video';
		case 'audio':
			return 'audio';
		case 'pdf':
			return 'pdf';
		case 'code':
		case 'text':
			return 'text';
		case 'office':
		case 'notebook':
			return 'document';
		case 'unsupported':
			return 'other';
	}
}

/** The line under the name: type, size, what the content adds, and the place in the folder. */
export function quickLookFacts(
	item: FileInfo,
	detail: string | null,
	index: number,
	count: number
): string {
	const facts = [item.isDir ? 'Folder' : getFileTypeDescription(item.name)];
	if (!item.isDir) facts.push(formatFileSize(item.size));
	if (detail) facts.push(detail);
	if (count > 1 && index >= 0) facts.push(`${index + 1} of ${count}`);
	return facts.join(' · ');
}

/** `m:ss`, or `h:mm:ss` past an hour. */
export function clock(seconds: number): string {
	const total = Number.isFinite(seconds) ? Math.max(0, Math.floor(seconds)) : 0;
	const hours = Math.floor(total / 3600);
	const minutes = Math.floor((total % 3600) / 60);
	const rest = String(total % 60).padStart(2, '0');
	return hours > 0 ? `${hours}:${String(minutes).padStart(2, '0')}:${rest}` : `${minutes}:${rest}`;
}

export function percent(scale: number): string {
	return `${Math.round(scale * 100)}%`;
}

/** The band's main action: a folder opens, a file on this computer opens in its app, others download. */
export type QuickLookAction = 'open-folder' | 'open-in-app' | 'download';

export function quickLookAction(item: FileInfo, native: boolean): QuickLookAction {
	if (item.isDir) return 'open-folder';
	return native ? 'open-in-app' : 'download';
}

export const ACTION_LABELS: Record<QuickLookAction, string> = {
	'open-folder': 'Open',
	'open-in-app': 'Open in App',
	download: 'Download'
};
