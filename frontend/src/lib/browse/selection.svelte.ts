import { untrack } from 'svelte';
import { SvelteSet } from 'svelte/reactivity';

/** Combined size of the selected files; folders have no size until they are measured. */
export function selectedFileBytes(
	items: readonly { path: string; isDir: boolean; size: number }[],
	paths: ReadonlySet<string>
): number {
	let total = 0;
	for (const item of items) if (!item.isDir && paths.has(item.path)) total += item.size;
	return total;
}

/** Paths selected in the current folder or its search results. */
export function useBrowseSelection() {
	let paths = $state.raw<Set<string>>(new SvelteSet());
	let revealPath = $state<string | null>(null);

	return {
		get paths() {
			return paths;
		},
		get count() {
			return paths.size;
		},
		set(next: Set<string>) {
			revealPath = null;
			paths = next;
		},
		/** Reveal only an explicit jump. Ordinary selection must not steal focus or scroll. */
		reveal(path: string) {
			paths = new SvelteSet([path]);
			revealPath = path;
		},
		get revealPath() {
			return revealPath && paths.has(revealPath) ? revealPath : null;
		},
		revealed() {
			revealPath = null;
		},
		/**
		 * Prune missing children only in the confirmed folder, including hidden files. Without a
		 * folder, as for Recent, every selected path must be listed.
		 */
		retain(items: readonly { path: string }[], folder?: string) {
			untrack(() => {
				if (paths.size === 0) return;
				// eslint-disable-next-line svelte/prefer-svelte-reactivity -- This index lives only during reconciliation.
				const existing = new Set(items.map((item) => item.path));
				const next = [...paths].filter(
					(path) =>
						existing.has(path) ||
						(folder !== undefined && path.slice(0, Math.max(0, path.lastIndexOf('/'))) !== folder)
				);
				if (next.length !== paths.size) paths = new SvelteSet(next);
			});
		},
		clear() {
			revealPath = null;
			paths = new SvelteSet();
		}
	};
}

export type BrowseSelection = ReturnType<typeof useBrowseSelection>;
