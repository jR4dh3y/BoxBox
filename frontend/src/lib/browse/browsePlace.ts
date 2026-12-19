/** What a browser view shows: a folder, which is the drives at '', or Recent, which is no folder. */
export type BrowsePlace = { kind: 'folder'; path: string } | { kind: 'recent' };

/**
 * Recent is `page=recent`, not a path: a mount may be called "recent". A Recent address
 * ignores any `path` it also carries.
 */
export function samePlace(a: BrowsePlace, b: BrowsePlace): boolean {
	return a.kind === 'recent' ? b.kind === 'recent' : b.kind === 'folder' && a.path === b.path;
}

export function parseBrowsePlace(params: { get(name: string): string | null }): BrowsePlace {
	if (params.get('page') === 'recent') return { kind: 'recent' };
	return { kind: 'folder', path: (params.get('path') ?? '').replace(/^\/+|\/+$/g, '') };
}
