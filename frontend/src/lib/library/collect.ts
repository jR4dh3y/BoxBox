/** Adding items to collections and taking them out, from menus, the palette and dialogs. */
import type { FileInfo } from '#lib/api/files.js';
import {
	addToCollection,
	createCollection,
	removeFromCollection,
	type Collection
} from '#lib/api/library.js';
import { toastStore } from '#lib/stores/toast.svelte.js';
import { savedViews } from './saved.svelte.js';

/** The server takes up to 1,000 paths at once. */
const BATCH = 1000;

const message = (error: unknown, fallback: string) =>
	error instanceof Error ? error.message : fallback;

function batches(items: readonly FileInfo[]): string[][] {
	const paths = items.map((item) => item.path);
	const out: string[][] = [];
	for (let at = 0; at < paths.length; at += BATCH) out.push(paths.slice(at, at + BATCH));
	return out;
}

const count = (n: number) => (n === 1 ? '1 item' : `${n.toLocaleString('en-US')} items`);

export async function addItems(id: string, items: readonly FileInfo[]): Promise<boolean> {
	const name = savedViews.collection(id)?.name ?? 'the collection';
	try {
		let added = 0;
		for (const paths of batches(items)) added += await addToCollection(id, paths);
		toastStore.info(added === 0 ? `Already in ${name}` : `Added ${count(added)} to ${name}`);
		return true;
	} catch (error) {
		toastStore.error(message(error, `Could not add to ${name}`));
		return false;
	} finally {
		savedViews.edited();
	}
}

/** Makes a collection of the items; the first batch goes in with it. */
export async function createWith(
	name: string,
	items: readonly FileInfo[]
): Promise<Collection | null> {
	const [first = [], ...rest] = batches(items);
	try {
		const collection = await createCollection(name, first);
		for (const paths of rest) await addToCollection(collection.id, paths);
		toastStore.info(`Added ${count(items.length)} to ${collection.name}`);
		return collection;
	} catch (error) {
		toastStore.error(message(error, 'Could not make the collection'));
		return null;
	} finally {
		savedViews.edited();
	}
}

export async function removeItems(id: string, items: readonly FileInfo[]): Promise<void> {
	return removePaths(
		id,
		items.map((item) => item.path)
	);
}

/** Takes paths the collection can no longer open out of it. */
export async function removePaths(id: string, paths: readonly string[]): Promise<void> {
	try {
		for (let at = 0; at < paths.length; at += BATCH)
			await removeFromCollection(id, paths.slice(at, at + BATCH));
	} catch (error) {
		toastStore.error(message(error, 'Could not remove them from the collection'));
	} finally {
		savedViews.edited();
	}
}
