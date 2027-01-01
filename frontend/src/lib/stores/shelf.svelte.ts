/**
 * File shelf store: collect files/folders across places, deduplicate by (identity, path),
 * and clear cleanly on identity switch or sign-out.
 */

import type { FileInfo } from '#lib/api/files.js';
import { parentFolder } from '#lib/browse/details.js';

export interface ShelfItem {
	key: string;
	identity: string;
	path: string;
	name: string;
	isDir: boolean;
	size: number;
	sourceFolder: string;
	error: string | null;
}

class ShelfStore {
	items = $state<ShelfItem[]>([]);
	open = $state(false);
	busy = $state(false);

	get count(): number {
		return this.items.length;
	}

	add(files: readonly FileInfo[], identity = 'current'): number {
		const existing: Record<string, boolean> = {};
		for (const item of this.items) existing[item.key] = true;
		const additions: ShelfItem[] = [];
		for (const file of files) {
			const key = `${identity}::${file.path}`;
			if (existing[key]) continue;
			existing[key] = true;
			additions.push({
				key,
				identity,
				path: file.path,
				name: file.name,
				isDir: file.isDir,
				size: file.size,
				sourceFolder: parentFolder(file.path) || file.path.split('/')[0] || '',
				error: null
			});
		}
		if (additions.length > 0) this.items = [...this.items, ...additions];
		return additions.length;
	}

	replaceItems(next: ShelfItem[]): void {
		this.items = next;
	}

	setBusy(busy: boolean): void {
		this.busy = busy;
	}

	remove(key: string): void {
		this.items = this.items.filter((item) => item.key !== key);
		if (this.items.length === 0) this.open = false;
	}

	clear(): void {
		this.items = [];
		this.open = false;
	}

	resetForIdentitySwitch(): void {
		this.items = [];
		this.open = false;
		this.busy = false;
	}

	toggle(): void {
		this.open = this.items.length > 0 ? !this.open : false;
	}
}

export const shelfStore = new ShelfStore();
