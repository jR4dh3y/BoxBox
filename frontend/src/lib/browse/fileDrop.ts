import { isLocalDesktop } from '#lib/api/desktop.js';
import { queueUploads } from '#lib/stores/uploadQueue.svelte.js';
import { toastStore } from '#lib/stores/toast.svelte.js';
import { browseRequests } from './requests.svelte';
import {
	canDropInto,
	draggedSources,
	dropOperation,
	fileDragKind,
	readFileDrag,
	readDroppedLocalFiles,
	type FileDropHandler
} from './fileDrag';
import type { TransferSource } from './transfers';
import type { useBrowsePaste } from './paste.svelte';
import type { BrowseData } from './data.svelte';
import { parseRemotePath } from '#lib/api/remotePaths.js';
import { mountOf } from './mounts';

/** A drop with Alt held asks what to do with the items, at the drop point. */
export interface DropQuestion {
	x: number;
	y: number;
	items: TransferSource[];
	destination: string;
	/** Moving is offered only within one server. */
	canMove: boolean;
	/** Linking is offered only within one mount. */
	linkRoots: BrowseData['roots'];
}

export function useFileDrop(
	data: BrowseData,
	paste: ReturnType<typeof useBrowsePaste>,
	ask: (question: DropQuestion) => void = () => {}
): FileDropHandler {
	function allowed(destination: string) {
		const source = parseRemotePath(destination);
		if (!destination || (source.kind === 'remote' && !source.path)) return false;
		const mount = mountOf(data.roots, destination);
		return !!mount && !mount.readOnly;
	}
	return {
		over(event, destination) {
			const kind = fileDragKind(event.dataTransfer);
			if (!kind || !allowed(destination)) return false;
			const sources = draggedSources();
			let operation = dropOperation(kind, event, destination);
			// Alt asks on drop, and into the items' own folder it can still offer Copy Here.
			if (event.altKey && !canDropInto(sources, destination, operation)) operation = 'copy';
			if (!canDropInto(sources, destination, operation)) return false;
			event.preventDefault();
			if (event.dataTransfer) event.dataTransfer.dropEffect = operation;
			return true;
		},
		drop(event, destination) {
			const transfer = event.dataTransfer;
			const kind = fileDragKind(transfer);
			event.preventDefault();
			event.stopPropagation();
			if (!transfer || !kind || !allowed(destination)) return;
			const items =
				kind === 'files'
					? readFileDrag(transfer)
					: isLocalDesktop()
						? readDroppedLocalFiles(transfer.getData('text/uri-list'))
						: [];
			const operation = dropOperation(kind, event, destination, items);
			if (items.length && event.altKey) {
				if (!canDropInto(items, destination, 'copy')) return;
				const canMove =
					dropOperation(kind, { ctrlKey: false }, destination, items) === 'move' &&
					canDropInto(items, destination, 'move');
				const linkRoots = kind === 'files' ? data.roots : [];
				ask({ x: event.clientX, y: event.clientY, items, destination, canMove, linkRoots });
				return;
			}
			if (!canDropInto(items, destination, operation)) return;
			if (items.length) {
				void paste.transfer(operation, items, destination);
				return;
			}
			if (kind === 'external') {
				// Capture drop entries synchronously before the drop event closes DataTransfer access.
				const roots = Array.from(transfer.items ?? [])
					.filter((item) => item.kind === 'file')
					.map((item) => item.webkitGetAsEntry?.())
					.filter((entry): entry is FileSystemEntry => Boolean(entry));
				const files = roots.length === 0 ? Array.from(transfer.files ?? []) : [];
				const signal = browseRequests.sessionSignal;
				void import('#lib/utils/uploadEntries.js')
					.then(({ entriesFromCapturedDrop }) => entriesFromCapturedDrop(roots, files))
					.then((entries) => {
						if (!signal.aborted && entries.length > 0) return queueUploads(entries, destination);
					})
					.catch(() => {
						if (!signal.aborted) toastStore.error('Unable to read the dropped items');
					});
			}
		}
	};
}
