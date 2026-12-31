/**
 * How search results are shown: a tab for each kind found, photos and videos first, and for
 * the rest the passage that matched.
 */
import type { ItemKind } from '#lib/api/catalogItem.js';
import type { SearchMatch } from '#lib/api/search.js';
import { duration } from '#lib/library/months.js';

export type SearchTab = 'all' | 'photos' | 'videos' | 'audio' | 'documents';

const TAB_KINDS: Record<Exclude<SearchTab, 'all'>, readonly ItemKind[]> = {
	photos: ['image'],
	videos: ['video'],
	audio: ['audio'],
	documents: ['pdf', 'document', 'text']
};
const TAB_LABELS: Record<Exclude<SearchTab, 'all'>, string> = {
	photos: 'Photos',
	videos: 'Videos',
	audio: 'Audio',
	documents: 'Documents'
};
const ORDER = ['photos', 'videos', 'documents', 'audio'] as const;

/** Folders, archives and other files are only under All. */
export function tabOf(kind: ItemKind): Exclude<SearchTab, 'all'> | null {
	return ORDER.find((tab) => TAB_KINDS[tab].includes(kind)) ?? null;
}

export function isMedia(kind: ItemKind): boolean {
	return kind === 'image' || kind === 'video';
}

/** All, without a count since the status bar has it, then each kind found, with its count. */
export function searchTabs(
	kinds: readonly ItemKind[]
): { value: SearchTab; label: string; count: number | null }[] {
	const counts = new Map<SearchTab, number>();
	for (const kind of kinds) {
		const tab = tabOf(kind);
		if (tab) counts.set(tab, (counts.get(tab) ?? 0) + 1);
	}
	return [
		{ value: 'all', label: 'All', count: null },
		...ORDER.filter((tab) => counts.has(tab)).map((tab) => ({
			value: tab,
			label: TAB_LABELS[tab],
			count: counts.get(tab) ?? 0
		}))
	];
}

/** The items a tab shows, in the order it shows them: in All, photos and videos first. */
export function tabItems<T extends { kind: ItemKind }>(tab: SearchTab, items: readonly T[]): T[] {
	if (tab === 'all')
		return [
			...items.filter((item) => isMedia(item.kind)),
			...items.filter((item) => !isMedia(item.kind))
		];
	return items.filter((item) => tabOf(item.kind) === tab);
}

/** The searched words in `text`, each part marked; matching ignores case. */
export function highlight(text: string, query: string): { text: string; match: boolean }[] {
	const words = query
		.toLocaleLowerCase()
		.split(/\s+/)
		.filter((word) => word.length > 0);
	if (words.length === 0) return [{ text, match: false }];
	const lower = text.toLocaleLowerCase();
	const marked = new Array<boolean>(text.length).fill(false);
	for (const word of words)
		for (let at = lower.indexOf(word); at !== -1; at = lower.indexOf(word, at + word.length))
			marked.fill(true, at, at + word.length);
	const parts: { text: string; match: boolean }[] = [];
	for (let at = 0; at < text.length; at++) {
		const last = parts.at(-1);
		if (last && last.match === marked[at]) last.text += text[at];
		else parts.push({ text: text[at] ?? '', match: marked[at] ?? false });
	}
	return parts;
}

/** Where in the file the passage is: `Page 3: ` for a page, the moment for a recording. */
export function passagePrefix(match: SearchMatch | undefined): string {
	if (!match || match.kind === 'name') return '';
	if (match.page) return `Page ${match.page}: `;
	if (match.atMs !== undefined) return `${duration(match.atMs)}: `;
	return '';
}

/** The folder an item is in, from the folder searched; empty when it is that folder. */
export function relativeFolder(path: string, root: string): string {
	const folder = path.slice(0, Math.max(0, path.lastIndexOf('/')));
	if (folder === root) return '';
	return folder.startsWith(`${root}/`) ? folder.slice(root.length + 1) : folder;
}

/** Why each result matched, by path. */
export function matchesByPath(
	results: readonly { path: string; match?: SearchMatch }[]
): Map<string, SearchMatch> {
	const found = new Map<string, SearchMatch>();
	for (const result of results) if (result.match) found.set(result.path, result.match);
	return found;
}
