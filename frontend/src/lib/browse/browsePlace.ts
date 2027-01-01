/** What a browser view shows: a folder, Recent, Shared with me, or per-server Trash. */
export type BrowsePlace =
	| { kind: 'folder'; path: string }
	| { kind: 'recent' }
	| { kind: 'shared-with-me' }
	| { kind: 'trash' };

/**
 * Special pages use `page=...`, not a path: a mount may be called "recent" or "trash".
 */
export function samePlace(a: BrowsePlace, b: BrowsePlace): boolean {
	if (a.kind !== b.kind) return false;
	return a.kind === 'folder' && b.kind === 'folder' ? a.path === b.path : true;
}

export function parseBrowsePlace(params: { get(name: string): string | null }): BrowsePlace {
	const pageParam = params.get('page');
	if (pageParam === 'recent') return { kind: 'recent' };
	if (pageParam === 'shared-with-me') return { kind: 'shared-with-me' };
	if (pageParam === 'trash') return { kind: 'trash' };
	return { kind: 'folder', path: (params.get('path') ?? '').replace(/^\/+|\/+$/g, '') };
}
