/**
 * What a browser view shows: a folder, Recent, Shared with me, per-server Trash, the gallery,
 * the library of smart folders and collections, or one of them.
 */
export type BrowsePlace =
	| { kind: 'folder'; path: string }
	| { kind: 'recent' }
	| { kind: 'shared-with-me' }
	| { kind: 'trash' }
	| { kind: 'gallery' }
	| { kind: 'library' }
	| { kind: 'collection'; id: string }
	| { kind: 'smart-folder'; id: string };

/** The pages listed from the catalog, which the library page draws. */
export type LibraryPlace = Extract<
	BrowsePlace,
	{ kind: 'gallery' | 'library' | 'collection' | 'smart-folder' }
>;

/** Where listed items come from, which decides what their menu offers. */
export type Listing = BrowsePlace['kind'];

export function isLibraryPlace(place: BrowsePlace): place is LibraryPlace {
	return (
		place.kind === 'gallery' ||
		place.kind === 'library' ||
		place.kind === 'collection' ||
		place.kind === 'smart-folder'
	);
}

/**
 * Special pages use `page=...`, not a path: a mount may be called "recent" or "trash".
 */
export function samePlace(a: BrowsePlace, b: BrowsePlace): boolean {
	return JSON.stringify(a) === JSON.stringify(b);
}

export function parseBrowsePlace(params: { get(name: string): string | null }): BrowsePlace {
	const page = params.get('page');
	const id = params.get('id');
	if (
		page === 'recent' ||
		page === 'shared-with-me' ||
		page === 'trash' ||
		page === 'gallery' ||
		page === 'library'
	)
		return { kind: page };
	if ((page === 'collection' || page === 'smart-folder') && id) return { kind: page, id };
	return { kind: 'folder', path: (params.get('path') ?? '').replace(/^\/+|\/+$/g, '') };
}
