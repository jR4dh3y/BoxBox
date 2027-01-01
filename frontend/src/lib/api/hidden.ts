/** Hide and Unhide, which only the item menu's actions load. */
import { api } from './client';
import { parseFile, type FileInfo } from './files';
import { parseRemotePath, pathEndpoint } from './remotePaths';

/**
 * Lists an item in its folder's .hidden file, or takes it out, and returns the item.
 * PATCH /api/v1/files/*path with `{ hidden }`
 */
export async function setHidden(
	path: string,
	hidden: boolean,
	signal?: AbortSignal
): Promise<FileInfo> {
	return parseFile(
		await api.patch<unknown>(pathEndpoint(path, '/files'), { hidden }, signal),
		parseRemotePath(path)
	);
}
