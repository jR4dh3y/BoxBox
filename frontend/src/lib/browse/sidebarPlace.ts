/** What a sidebar place's or favorite's card names: the row shows only the folder's name. */
import { isLocalDesktop } from '#lib/api/desktop.js';
import type { MountPoint } from '#lib/api/files.js';
import { parseRemotePath } from '#lib/api/remotePaths.js';
import type { SidebarFolder } from './hoverPoint.js';
import { mountOf } from './mounts.js';

export interface PlaceCard {
	name: string;
	/** The computer or server the folder is on, as the drive card names it. */
	origin: string;
	/** Null for Recent, which is no folder. */
	location: string | null;
}

/**
 * On this server a folder is named by its real path, as its drive card names the drive; on a
 * paired server, by its path there, which is all that server tells.
 */
export function placeCard(roots: readonly MountPoint[], folder: SidebarFolder): PlaceCard {
	const here = isLocalDesktop() ? 'This computer' : 'This server';
	if (folder.kind === 'recent') return { name: 'Recent', origin: here, location: null };
	const source = parseRemotePath(folder.path);
	const mount = mountOf(roots, folder.path);
	return {
		// A place's row raises its name with CSS `capitalize`.
		name: folder.kind === 'place' ? capitalized(folder.name) : folder.name,
		origin: source.kind === 'remote' ? (mount?.serverName ?? 'Server') : here,
		location:
			source.kind === 'remote' ? source.path : mount ? realPath(mount, folder.path) : folder.path
	};
}

/** Each word's first letter raised, as CSS `capitalize` shows it. */
function capitalized(name: string): string {
	return name
		.split(' ')
		.map((word) => word.charAt(0).toLocaleUpperCase() + word.slice(1))
		.join(' ');
}

/** `path` below `mount`, written with the separator the server's own path uses. */
function realPath(mount: MountPoint, path: string): string {
	const separator = mount.path.includes('\\') && !mount.path.includes('/') ? '\\' : '/';
	const rest = path.slice(mount.name.length).split('/').filter(Boolean);
	const base = mount.path.endsWith(separator) ? mount.path.slice(0, -1) : mount.path;
	return [base, ...rest].join(separator) || separator;
}
