import type { FileInfo } from '#lib/api/files.js';

/** A link to a folder opens and looks like a folder; every other command acts on the link itself. */
export function opensAsFolder(file: Pick<FileInfo, 'isDir' | 'link'>): boolean {
	return file.isDir || file.link?.isDir === true;
}
