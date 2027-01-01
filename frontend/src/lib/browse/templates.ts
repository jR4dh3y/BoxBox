/** The New from Template menu: what the Templates folder offers, and the actions that copy it. */

import type { FileInfo } from '#lib/api/files.js';
import { basenameEnd } from './names.js';
import { isHidden } from './hidden.js';

export interface Template {
	path: string;
	isDir: boolean;
	/** The name without its extension, as the desktop app's menu shows it. */
	label: string;
}

/** The folder's entries other than hidden ones, by name regardless of case. */
export function templatesIn(items: readonly FileInfo[]): Template[] {
	return items
		.filter((item) => !isHidden(item))
		.map((item) => ({ item, key: item.name.toLowerCase() }))
		.sort((left, right) => (left.key < right.key ? -1 : left.key > right.key ? 1 : 0))
		.map(({ item }) => ({
			path: item.path,
			isDir: item.isDir,
			label: item.name.slice(0, basenameEnd(item.name, item.isDir))
		}));
}

/** A menu item's ID that copies one template; it carries all the copy needs. */
export type TemplateAction = `template:${'file' | 'folder'}:${string}`;

export function templateAction(template: Template): TemplateAction {
	return `template:${template.isDir ? 'folder' : 'file'}:${template.path}`;
}

/** The template a menu item names, or null for any other item. */
export function parseTemplateAction(id: string): { path: string; isDir: boolean } | null {
	const match = /^template:(file|folder):(.+)$/s.exec(id);
	return match ? { path: match[2], isDir: match[1] === 'folder' } : null;
}

export function isTemplateAction(id: string): id is TemplateAction {
	return parseTemplateAction(id) !== null;
}
