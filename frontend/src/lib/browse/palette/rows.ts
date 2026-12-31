import {
	Folder,
	FolderSearch,
	HardDrive,
	History,
	Images,
	Layers,
	Keyboard,
	LayoutDashboard,
	LayoutGrid,
	List,
	Monitor,
	Settings,
	Star,
	Trash2,
	Users,
	type Copy
} from 'lucide-svelte';
import type { FileInfo, MountPoint } from '#lib/api/files.js';
import type { RemoteCatalogSnapshot } from '../catalog.js';
import type { FolderViews } from '../folderViews.js';
import type { FavoriteFolder } from '#lib/stores/settings.svelte.js';
import { getFileIcon } from '#lib/utils/fileTypes.js';
import { parentFolder } from '../details.js';
import { opensAsFolder } from '../links.js';
import { mountOf } from '../mounts.js';
import { allowed, type Grant } from './access.js';
import { commands, forFolder, type CommandContext, type CommandId } from './commands.js';

export const scopes = ['All', 'Files', 'Places', 'Actions'] as const;
export type Scope = (typeof scopes)[number];
type Navigation =
	| 'recent'
	| 'shared'
	| 'trash'
	| 'gallery'
	| 'library'
	| 'save-search'
	| 'overview'
	| 'settings'
	| 'shortcuts'
	| 'list'
	| 'grid';

type Target =
	| { kind: 'file'; item: FileInfo; reveal: boolean }
	| { kind: 'place'; path: string }
	/** A collection or smart folder, which is no folder of its own. */
	| { kind: 'page'; place: { kind: 'collection' | 'smart-folder'; id: string } }
	| { kind: 'navigation'; action: Navigation }
	| { kind: 'command'; id: CommandId };

export interface Row {
	key: string;
	group: 'Files' | 'Selection' | 'Actions' | 'Devices' | 'Saved views' | 'Places';
	icon: typeof Copy;
	label: string;
	detail?: string;
	shortcut?: string;
	keywords?: string;
	reason?: string | null;
	target: Target;
}

export function commandRows(
	context: CommandContext & {
		/** The page is this server's, which has the gallery. */
		web: boolean;
		/** A search is shown, which can be saved as a smart folder. */
		search: boolean;
	},
	connection: string | null
): Row[] {
	const rows = commands(context).map(({ id, icon, label, shortcut, reason }): Row => ({
		key: id,
		label,
		shortcut,
		icon,
		keywords:
			id === 'preview' ? 'preview' : id === 'open-location' ? 'reveal containing folder' : id,
		group: forFolder(id) ? 'Actions' : 'Selection',
		reason: connection && (context.selected.length || forFolder(id)) ? connection : reason,
		target: { kind: 'command', id }
	}));
	const browse = (action: Navigation, label: string, icon: typeof Copy, shortcut?: string) =>
		rows.push({
			key: action,
			label,
			icon,
			shortcut,
			group: 'Actions',
			target: { kind: 'navigation', action }
		});
	if (context.web) browse('gallery', 'Open gallery', Images);
	if (context.search) browse('save-search', 'Save search', FolderSearch);
	browse('settings', 'Settings', Settings);
	browse('shortcuts', 'Keyboard shortcuts', Keyboard, 'F1');
	browse('list', 'List view', List);
	browse('grid', 'Grid view', LayoutGrid);
	return rows;
}

export interface Places {
	access: readonly Grant[];
	roots: readonly MountPoint[];
	catalog?: RemoteCatalogSnapshot;
	overrides: Readonly<Record<string, string>>;
	favorites: readonly FavoriteFolder[];
	views: FolderViews;
	viewPerFolder: boolean;
	showHidden: boolean;
	web: boolean;
	server?: string;
	smartFolders?: readonly { id: string; name: string }[];
	collections?: readonly { id: string; name: string; count: number }[];
}

export function placeRows({
	access,
	roots,
	overrides,
	favorites,
	views,
	viewPerFolder,
	showHidden,
	web,
	server,
	catalog,
	smartFolders = [],
	collections = []
}: Places): Row[] {
	const rows: Row[] = [];
	const navigate = (action: Navigation, label: string, icon: typeof Copy, keywords: string) =>
		rows.push({
			key: action,
			label,
			icon,
			group: 'Places',
			keywords,
			target: { kind: 'navigation', action }
		});
	navigate('overview', 'Overview', LayoutDashboard, 'home drives devices');
	if (web) {
		navigate('recent', 'Recent', History, 'history');
		navigate('library', 'Library', Layers, 'smart folders collections');
		navigate('shared', 'Shared with me', Users, 'people');
	}
	navigate('trash', 'Trash', Trash2, 'bin restore');
	for (const remote of catalog?.servers ?? []) {
		const state = catalog?.states[remote.id];
		const path = '@remote/' + remote.id;
		rows.push({
			key: path,
			label: remote.name,
			group: 'Devices',
			icon: Monitor,
			keywords: 'server',
			detail: state?.kind === 'error' ? 'Offline · Reconnect' : 'BoxBox server',
			target: { kind: 'place', path }
		});
	}
	const visited = new Set<string>();
	for (const grant of access) {
		if (!grant.isDir || !grant.capabilities.view || visited.has(grant.path)) continue;
		visited.add(grant.path);
		const root = roots.find((root) => root.name === grant.path);
		const place = root?.kind === 'place' || !root;
		const path = grant.path;
		rows.push({
			key: path,
			label: overrides[path] || root?.label || grant.name,
			icon: place ? Folder : HardDrive,
			group: place ? 'Places' : 'Devices',
			detail: root?.serverName || (place ? path : server || 'Drive'),
			keywords: path + ' drive server',
			reason: grant.available ? null : 'Unavailable. Reconnect the drive and retry.',
			target: { kind: 'place', path }
		});
	}
	function saved(path: string, label: string, detail: string, icon: typeof Copy) {
		if (!path || visited.has(path) || !allowed(access, path)) return;
		if (!showHidden && path.split('/').some((part) => part.startsWith('.'))) return;
		visited.add(path);
		rows.push({
			key: path,
			label,
			detail,
			icon,
			group: 'Saved views',
			target: { kind: 'place', path }
		});
	}
	for (const { id, name } of smartFolders)
		rows.push({
			key: 'smart-folder:' + id,
			label: name,
			detail: 'Smart folder',
			icon: FolderSearch,
			group: 'Saved views',
			target: { kind: 'page', place: { kind: 'smart-folder', id } }
		});
	for (const { id, name } of collections)
		rows.push({
			key: 'collection:' + id,
			label: name,
			detail: 'Collection',
			icon: Layers,
			group: 'Saved views',
			target: { kind: 'page', place: { kind: 'collection', id } }
		});
	for (const { path, name } of favorites) saved(path, name, 'Favorite · ' + path, Star);
	for (const [path, view] of Object.entries(views)) {
		const mode = viewPerFolder ? view.mode : undefined;
		if (!mode && !view.sort) continue;
		const grid = mode === 'grid';
		saved(
			path,
			path.split('/').at(-1) || path,
			(grid ? 'Grid' : mode ? 'List' : 'Saved sort') + ' · ' + path,
			grid ? LayoutGrid : List
		);
	}
	return rows;
}

export function fileRow(
	item: FileInfo,
	access: readonly Grant[],
	roots: readonly MountPoint[]
): Row {
	const folder = parentFolder(item.path);
	const location = mountOf(roots, item.path);
	const detail = location?.serverName
		? location.serverName + ' · ' + folder.split('/').slice(2).join('/')
		: folder;
	return {
		key: 'file:' + item.path,
		label: item.name,
		detail,
		group: 'Files',
		icon: opensAsFolder(item) ? Folder : getFileIcon(item.name, false),
		target: { kind: 'file', item, reveal: allowed(access, folder) }
	};
}

/** Separate section keys from paths. A mount can itself be called "recent" or "settings". */
export function rowId(row: Row) {
	return row.target.kind + ':' + row.key;
}

export function matchingRows(rows: Row[], input: string, scope: Scope, selected: boolean): Row[] {
	const query = input.toLowerCase().trim();
	const terms = query.split(/\s+/);
	const actions = (row: Row) => row.group === 'Actions' || row.group === 'Selection';
	const filtered = rows.filter((row) => {
		if (scope === 'Files') return row.group === 'Files';
		if (scope === 'Places' && (actions(row) || row.group === 'Files')) return false;
		if (scope === 'Actions' && !actions(row)) return false;
		if (!query && !selected && scope === 'All' && row.group === 'Selection') return false;
		if (row.group === 'Files') return true;
		const text = [row.label, row.keywords, row.detail, row.shortcut, row.group]
			.join(' ')
			.toLowerCase();
		return terms.every((term) => text.includes(term));
	});
	const groups = selected
		? ['Selection', 'Places', 'Devices', 'Saved views', 'Actions']
		: ['Places', 'Devices', 'Saved views', 'Actions', 'Selection'];
	const rank = (row: Row) => {
		if (!query) return (row.reason ? 10 : 0) + groups.indexOf(row.group);
		const label = row.label.toLowerCase();
		if (label === query || (row.target.kind === 'command' && row.target.id === query)) return 0;
		if (row.group === 'Files') return 2;
		return label.startsWith(query) ? 1 : 3;
	};
	return filtered.sort((a, b) => rank(a) - rank(b));
}

/** Odd parts are literal matches. Keep original spelling and offsets in filenames. */
export function labelParts(label: string, input: string): string[] {
	const query = input.trim();
	if (!query) return [label];
	const fold = (text: string) => text.replace(/[A-Z]/g, (letter) => letter.toLowerCase());
	const text = fold(label);
	const term = fold(query);
	const parts: string[] = [];
	let from = 0;
	for (let at = text.indexOf(term); at !== -1; at = text.indexOf(term, from)) {
		parts.push(label.slice(from, at), label.slice(at, at + term.length));
		from = at + term.length;
	}
	parts.push(label.slice(from));
	return parts;
}
