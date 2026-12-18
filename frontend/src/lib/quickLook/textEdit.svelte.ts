/** Where an edited text file stands, for controls drawn outside its editor. */
export type SaveStatus =
	| { kind: 'clean' }
	| { kind: 'dirty' }
	| { kind: 'saving' }
	| { kind: 'saved' }
	| { kind: 'failed'; message: string };

/**
 * The editor's save state and its Save, so Quick Look's band can show them instead of a bar
 * of the editor's own. The editor writes the state and registers its save.
 */
export class TextEdit {
	status = $state.raw<SaveStatus>({ kind: 'clean' });
	canSave = $state(false);
	private saver: (() => Promise<void>) | null = null;

	/** Registers the editor's save; the returned function drops it. */
	attach(save: () => Promise<void>): () => void {
		this.saver = save;
		return () => {
			if (this.saver === save) this.saver = null;
		};
	}

	save(): void {
		if (this.canSave) void this.saver?.();
	}
}

export const SAVE_LABELS: Record<Exclude<SaveStatus['kind'], 'failed'>, string> = {
	clean: '',
	dirty: 'Unsaved changes',
	saving: 'Saving…',
	saved: 'Saved'
};
