import type { SmartFolder } from '#lib/api/library.js';

/** A dialog of the Library page: naming, editing or deleting a smart folder or collection. */
export type SavedViewDialog =
	| { kind: 'new-collection' }
	| { kind: 'new-smart-folder' }
	| { kind: 'rename-collection'; id: string; name: string }
	| { kind: 'edit-smart-folder'; folder: SmartFolder }
	| { kind: 'delete'; target: 'collection' | 'smart-folder'; id: string; name: string };
