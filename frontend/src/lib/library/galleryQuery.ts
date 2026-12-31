/** The gallery's filter, as the strip and the folder select above the grid set it. */
import type { ItemKind } from '#lib/api/catalogItem.js';
import type { LibraryQuery } from '#lib/api/library.js';

export type GalleryShow = 'all' | 'photos' | 'videos';

export const GALLERY_SHOW: readonly { value: GalleryShow; label: string }[] = [
	{ value: 'all', label: 'All' },
	{ value: 'photos', label: 'Photos' },
	{ value: 'videos', label: 'Videos' }
];

const KINDS: Record<GalleryShow, ItemKind[]> = {
	all: ['image', 'video'],
	photos: ['image'],
	videos: ['video']
};

export interface GalleryFilter {
	show: GalleryShow;
	/** A virtual folder, or null for every indexed folder. */
	scope: string | null;
	/** Words searched for in the toolbar. */
	text: string;
}

export function galleryQuery({ show, scope, text }: GalleryFilter): LibraryQuery {
	return {
		kinds: KINDS[show],
		...(scope ? { scope: [scope] } : {}),
		...(text ? { text } : {})
	};
}

/** What a smart folder saved from the gallery is first called, such as "Photos in Pictures". */
export function smartFolderName({ show, text }: GalleryFilter, scopeName: string | null): string {
	const what = show === 'all' ? 'Photos and videos' : show === 'photos' ? 'Photos' : 'Videos';
	const words = text ? ` of “${text}”` : '';
	return scopeName ? `${what}${words} in ${scopeName}` : `${what}${words}`;
}

/** The sentence an empty gallery shows when indexed folders hold nothing that matches. */
export function nothingMatches({ show, text }: GalleryFilter): string {
	const what = show === 'all' ? 'photos or videos' : show;
	return text ? `No ${what} match “${text}”.` : `No ${what} here.`;
}

export type GalleryEmpty =
	/** No folder the account can see is indexed; an owner can choose one. */
	{ kind: 'no-folders' } | { kind: 'indexing' } | { kind: 'no-match'; message: string };

/** Why the gallery is empty, from the indexed folders the account can see. */
export function galleryEmpty(
	filter: GalleryFilter,
	folders: readonly { state: { kind: string } }[]
): GalleryEmpty {
	const filtered = filter.show !== 'all' || filter.scope !== null || filter.text !== '';
	if (folders.length === 0) return { kind: 'no-folders' };
	if (!filtered && folders.some((folder) => folder.state.kind === 'indexing'))
		return { kind: 'indexing' };
	return { kind: 'no-match', message: nothingMatches(filter) };
}
