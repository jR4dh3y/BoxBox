/** Walking the server's folders to pick one, from the drives down. */
import { listDirectory, listRoots, type MountPoint } from '#lib/api/files.js';
import { visibleByDefault } from '#lib/browse/sortFiles.js';

export interface FolderEntry {
	name: string;
	path: string;
}

export class FolderBrowser {
	/** '' for the drives. */
	path = $state('');
	entries = $state.raw<FolderEntry[]>([]);
	loading = $state(false);
	error = $state<string | null>(null);
	private roots: MountPoint[] = [];
	private reads = 0;

	constructor(private readonly showHidden: () => boolean) {}

	/** The path's parts, each with the path it opens. */
	get crumbs(): FolderEntry[] {
		const parts = this.path ? this.path.split('/') : [];
		return parts.map((name, index) => {
			const path = parts.slice(0, index + 1).join('/');
			const root = index === 0 ? this.roots.find((entry) => entry.name === name) : undefined;
			return { name: root?.label ?? name, path };
		});
	}

	async open(path: string): Promise<void> {
		const read = ++this.reads;
		this.path = path;
		this.loading = true;
		this.error = null;
		try {
			let entries: FolderEntry[];
			if (path === '') {
				this.roots = (await listRoots()).roots;
				entries = this.roots.map((root) => ({ name: root.label ?? root.name, path: root.name }));
			} else {
				const listing = await listDirectory(path);
				entries = visibleByDefault(
					listing.items.filter((item) => item.isDir),
					this.showHidden()
				).map((item) => ({ name: item.name, path: item.path }));
			}
			if (read === this.reads) this.entries = entries;
		} catch (error) {
			if (read !== this.reads) return;
			this.entries = [];
			this.error = error instanceof Error ? error.message : 'This folder could not be opened.';
		} finally {
			if (read === this.reads) this.loading = false;
		}
	}
}
