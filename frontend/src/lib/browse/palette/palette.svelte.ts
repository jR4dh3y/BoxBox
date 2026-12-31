import { untrack } from 'svelte';
import { isLocalDesktop } from '#lib/api/desktop.js';
import type { FileInfo } from '#lib/api/files.js';
import { accountStore } from '#lib/stores/account.svelte.js';
import { clipboardStore } from '#lib/stores/clipboard.svelte.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { toastStore } from '#lib/stores/toast.svelte.js';
import type { RemoteCatalogSnapshot } from '../catalog.js';
import type { BrowseData } from '../data.svelte.js';
import { parentFolder } from '../details.js';
import type { useFileActions } from '../fileActions.svelte.js';
import { opensAsFolder } from '../links.js';
import type { useBrowseLocation } from '../location.svelte.js';
import type { usePaneLocation } from '../paneLocation.svelte.js';
import { browseRequests } from '../requests.svelte.js';
import { getBrowseClipboardPublication } from '../clipboardPublication.js';
import { clipboardHint } from '../selectionBar.js';
import { allowed, grants } from './access.js';
import {
	blocked,
	needsPreview,
	previewFor,
	sameItems,
	sourcesUnchanged,
	targets,
	type CommandContext,
	type CommandId
} from './commands.js';
import { useLookup } from './lookup.svelte.js';
import { savedViews } from '#lib/library/saved.svelte.js';
import {
	commandRows,
	fileRow,
	matchingRows,
	placeRows,
	rowId,
	type Row,
	type Scope
} from './rows.js';

export interface PaletteProps {
	initialQuery: string;
	data: BrowseData;
	location: ReturnType<typeof useBrowseLocation | typeof usePaneLocation>;
	files: ReturnType<typeof useFileActions>;
	selectedItems: FileInfo[];
	catalog?: RemoteCatalogSnapshot;
	onClose: () => void;
	onShortcuts: () => void;
	onSettings: () => void;
}

interface Review {
	id: CommandId;
	label: string;
	detail: string | null;
	items: FileInfo[];
	operation: typeof clipboardStore.operation;
}

export function usePalette(props: () => PaletteProps, dismiss: () => void) {
	let text = $state(untrack(() => props().initialQuery));
	let scope = $state<Scope>('All');
	let chosen = $state<string | null>(null);
	let review = $state.raw<Review | null>(null);
	let error = $state('');
	let running = $state(false);
	const location = untrack(() => props().location);
	const web = !isLocalDesktop();
	if (web) savedViews.ensure();
	const origin = untrack(() => location.viewKey);
	const lookup = useLookup(
		() => props().catalog,
		() => (!review && (scope === 'All' || scope === 'Files') ? text : ''),
		dismiss
	);
	function close() {
		lookup.stop();
		dismiss();
	}
	$effect(() => {
		if (location.viewKey !== origin) untrack(close);
	});
	const context = $derived<CommandContext>({
		path: location.path,
		roots: props().data.roots,
		readOnly: props().data.isReadOnly,
		selected: props().selectedItems,
		favorites: props().files.favoritePaths,
		access: lookup.entries,
		clipboard: { items: clipboardStore.items, operation: clipboardStore.operation }
	});
	const places = $derived(
		placeRows({
			access: lookup.entries,
			roots: props().data.roots,
			catalog: props().catalog,
			overrides: settingsStore.current.driveNameOverrides,
			favorites: settingsStore.current.favoriteFolders,
			views: settingsStore.current.folderViews,
			viewPerFolder: settingsStore.current.viewPerFolder,
			showHidden: settingsStore.current.showHiddenFiles,
			web,
			server: accountStore.me?.serverName,
			smartFolders: web ? savedViews.smartFolders : [],
			collections: web ? savedViews.collections : []
		})
	);
	const actions = $derived(
		commandRows(
			{
				...context,
				web: web && 'openPlace' in location,
				search: web && location.isSearchActive && location.place.kind === 'folder'
			},
			lookup.reason
		)
	);
	const results = $derived(
		lookup.matches.items.map((item) => fileRow(item, lookup.entries, props().data.roots))
	);
	const rows = $derived(
		matchingRows([...places, ...actions, ...results], text, scope, context.selected.length > 0)
	);
	const index = $derived(
		Math.max(
			0,
			rows.findIndex((row) => rowId(row) === chosen)
		)
	);
	const active = $derived(rows[index]);

	function filter(input: string, group = scope) {
		if (running) return;
		text = input;
		scope = group;
		chosen = null;
		error = '';
	}

	function step(delta: number) {
		if (rows.length === 0) return;
		const next =
			Math.abs(delta) === 1
				? (index + delta + rows.length) % rows.length
				: Math.max(0, Math.min(rows.length - 1, index + delta));
		chosen = rowId(rows[next]);
		error = '';
	}

	function navigate(target: Extract<Row['target'], { kind: 'navigation' }>) {
		close();
		switch (target.action) {
			case 'settings':
				return props().onSettings();
			case 'shortcuts':
				return props().onShortcuts();
			case 'list':
			case 'grid':
				return location.setViewMode(target.action);
			case 'overview':
				return location.navigate('');
			case 'recent':
			case 'shared':
			case 'gallery':
			case 'library':
				if ('openPlace' in location)
					location.openPlace({
						kind: target.action === 'shared' ? 'shared-with-me' : target.action
					});
				break;
			case 'trash':
				if ('openPlace' in location) location.openPlace({ kind: 'trash' });
				else location.openPage('trash');
				break;
			case 'save-search': {
				const path = location.path;
				const text = location.trimmedSearchQuery;
				void props().files.run((actions) => actions.saveSearch(path, text));
			}
		}
	}

	function snapshot(id: CommandId, label: string): Review {
		return {
			id,
			label,
			items: [...targets(id, context)],
			operation: context.clipboard.operation,
			detail: previewFor(id, context)
		};
	}

	/** An approval covers only the items, operation and folder that were shown. */
	function unchanged(request: Review): boolean {
		const items = targets(request.id, context);
		return (
			sameItems(items, request.items) &&
			(request.id !== 'paste' || request.operation === context.clipboard.operation)
		);
	}

	async function execute(request: Review) {
		if (running) return;
		running = true;
		error = '';
		const { id, items } = request;
		const { signal } = lookup;
		try {
			const ran = await props().files.run(async (actions) => {
				if (signal.aborted) return;
				const access = await grants(props().catalog, signal, [
					context.path,
					...items.map((item) => item.path)
				]).catch(() => null);
				if (signal.aborted || location.viewKey !== origin) return;
				if (!access) {
					error = 'Could not verify access. Check your connection and try again.';
					return;
				}
				const reason = blocked(id, { ...context, access });
				if (reason) {
					error = reason;
					lookup.reconnect();
					return;
				}
				if (id === 'delete' || (id === 'paste' && request.operation === 'cut')) {
					const current = await sourcesUnchanged(items, signal).catch(() => null);
					if (signal.aborted || location.viewKey !== origin) return;
					if (!current) {
						error =
							current === null
								? 'Could not verify the selected items. Check your connection and try again.'
								: 'An item changed or disappeared. Close the palette and review the selection again.';
						return;
					}
				}
				if (!unchanged(request)) {
					error = 'The selection changed. Close the palette and review it again.';
					return;
				}
				close();
				if (id === 'delete') return actions.deleteAfterPreview(items);
				if (id === 'paste')
					return props().files.paste.paste(context.path, getBrowseClipboardPublication().revision);
				await actions.handleContextMenuAction(id, items);
				if (id === 'copy' || id === 'cut') toastStore.info(clipboardHint(id, items.length));
			});
			if (!ran && !signal.aborted)
				error = 'Could not verify access. Check your connection and try again.';
		} finally {
			running = false;
		}
	}

	async function choose(row: Row | undefined, reveal = false) {
		if (!row || running || review) return;
		chosen = rowId(row);
		error = '';
		if (row.reason) return;
		const { target } = row;
		if (
			reveal &&
			target.kind !== 'file' &&
			!(target.kind === 'command' && target.id === 'open-location')
		)
			return;
		if (target.kind === 'navigation') return navigate(target);
		if (target.kind === 'page') {
			close();
			if ('openPlace' in location) location.openPlace(target.place);
			return;
		}
		if (target.kind === 'command') {
			const request = snapshot(target.id, row.label);
			if (needsPreview(target.id, context)) review = request;
			else await execute(request);
			return;
		}
		if (
			target.kind === 'place' &&
			target.path.startsWith('@remote/') &&
			target.path.split('/').length === 2
		) {
			close();
			location.navigate(target.path);
			void browseRequests.changed();
			return;
		}
		const path = target.kind === 'place' ? target.path : target.item.path;
		const { signal } = lookup;
		running = true;
		try {
			const access = await grants(props().catalog, signal, [path]);
			if (signal.aborted || location.viewKey !== origin) return;
			if (!allowed(access, path)) {
				error = 'This location is no longer available.';
				lookup.reconnect();
				return;
			}
			if (target.kind === 'file' && reveal && !allowed(access, parentFolder(path))) {
				error = 'You don’t have access to the containing folder.';
				return;
			}
			close();
			if (target.kind === 'place' || (!reveal && opensAsFolder(target.item)))
				location.navigate(path);
			else
				await props().files.handleContextMenuAction(reveal ? 'open-location' : 'preview', [
					target.item
				]);
		} catch {
			if (!signal.aborted) error = 'Could not reach this location. Check the connection and retry.';
		} finally {
			running = false;
		}
	}

	return {
		get text() {
			return text;
		},
		get scope() {
			return scope;
		},
		get review() {
			return review;
		},
		get error() {
			return error;
		},
		get running() {
			return running;
		},
		get rows() {
			return rows;
		},
		get active() {
			return active;
		},
		get index() {
			return index;
		},
		lookup,
		filter,
		step,
		choose,
		close,
		back() {
			if (!running) {
				review = null;
				error = '';
			}
		},
		confirm() {
			if (review) void execute(review);
		}
	};
}
