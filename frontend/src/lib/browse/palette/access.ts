import { isLocalDesktop } from '#lib/api/desktop.js';
import { getFileInfo, listRoots, type FileInfo, type MountPoint } from '#lib/api/files.js';
import { search } from '#lib/api/search.js';
import {
	listMyAccess,
	type EffectiveAccessEntry,
	type GrantCapabilities
} from '#lib/api/people.js';
import type { RemoteCatalogSnapshot } from '../catalog.js';
import { isHidden } from '../hidden.js';
import { mountOf } from '../mounts.js';

export type Permission = keyof GrantCapabilities;
export type Grant = Pick<
	EffectiveAccessEntry,
	'path' | 'name' | 'isDir' | 'available' | 'capabilities'
>;

function driveGrant(root: MountPoint): Grant {
	const write = !root.readOnly;
	return {
		path: root.name,
		name: root.label ?? root.name,
		isDir: true,
		available: true,
		capabilities: {
			view: true,
			download: true,
			upload: write,
			edit: write,
			delete: write,
			manage: write
		}
	};
}

/** Direct shares can be narrower than a mount, down to a single file. */
export async function grants(
	catalog: RemoteCatalogSnapshot | undefined,
	signal: AbortSignal,
	paths?: string[]
): Promise<Grant[]> {
	if (isLocalDesktop()) {
		const local = await listRoots(undefined, signal);
		const roots = [...local.roots];
		for (const server of catalog?.servers ?? []) {
			if (paths && !paths.some((path) => path.startsWith('@remote/' + server.id + '/'))) continue;
			if (catalog?.states[server.id]?.kind !== 'ready') continue;
			try {
				roots.push(...(await listRoots(server, signal)).roots);
			} catch {
				signal.throwIfAborted();
				// One offline server must not hide the other locations.
			}
		}
		return roots.map(driveGrant);
	}
	const access = await listMyAccess(signal);
	return access.entries;
}

function covers(grant: Grant, path: string): boolean {
	return path === grant.path || (grant.isDir && path.startsWith(grant.path + '/'));
}

export function allowed(
	access: readonly Grant[],
	path: string,
	permission: Permission = 'view'
): boolean {
	return access.some((g) => g.available && g.capabilities[permission] && covers(g, path));
}

/** Never infer a grant from a remembered view, bookmark or old search result. */
export function unavailable(
	access: readonly Grant[],
	path: string,
	permission: Permission,
	roots: readonly MountPoint[]
): string | null {
	if (!allowed(access, path)) return 'You no longer have access to this location.';
	if (permission === 'view') return null;
	if (permission !== 'download' && mountOf(roots, path)?.readOnly)
		return 'This location is read-only.';
	if (allowed(access, path, permission)) return null;
	const verb = {
		edit: 'edit',
		delete: 'delete',
		upload: 'add files',
		manage: 'share',
		download: 'download'
	}[permission];
	return `You don’t have permission to ${verb} here.`;
}

export function searchRoots(access: readonly Grant[]): Grant[] {
	const roots: Grant[] = [];
	for (const grant of access) {
		if (
			!grant.available ||
			!grant.capabilities.view ||
			roots.some((root) => covers(root, grant.path))
		)
			continue;
		for (let i = roots.length - 1; i >= 0; i--) {
			if (covers(grant, roots[i].path)) roots.splice(i, 1);
		}
		roots.push(grant);
	}
	return roots;
}

export const RESULT_LIMIT = 40;
export interface Matches {
	items: FileInfo[];
	failed: string[];
	more: boolean;
}

/** Keep at most two directory walks in flight and let a fast drive answer first. */
export async function findFiles(
	access: readonly Grant[],
	query: string,
	hidden: boolean,
	signal: AbortSignal,
	publish: (matches: Matches) => void
) {
	const roots = searchRoots(access);
	const needle = query.toLowerCase();
	const rank = (item: FileInfo) => {
		const name = item.name.toLowerCase();
		return name === needle ? 0 : name.startsWith(needle) ? 1 : 2;
	};
	let items: FileInfo[] = [];
	const failed: string[] = [];
	let more = false;
	let next = 0;
	async function worker() {
		while (!signal.aborted && next < roots.length) {
			const root = roots[next++];
			try {
				const batch = root.isDir
					? (await search(root.path, query, signal)).results
					: root.name.toLowerCase().includes(needle)
						? [await getFileInfo(root.path, signal)]
						: [];
				if (signal.aborted) return;
				const accepted = batch.filter(
					(file) => covers(root, file.path) && (hidden || !isHidden(file))
				);
				items = items.concat(accepted).sort((a, b) => rank(a) - rank(b));
				if (items.length > RESULT_LIMIT) {
					more = true;
					items.length = RESULT_LIMIT;
				}
			} catch {
				if (signal.aborted) return;
				failed.push(root.name);
			}
			publish({ items, failed: [...failed], more });
		}
	}
	await Promise.all([worker(), worker()]);
}
