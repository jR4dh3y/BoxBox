import { toggleBit } from './permissions';

/** Writes that are still running or held by an open dialog, by path. */
// eslint-disable-next-line svelte/prefer-svelte-reactivity -- Registry membership is not render state.
const active = new Map<string, PermissionWrites>();

/**
 * Changes one item's mode click by click, as Nautilus and Thunar do. Writes run one at a
 * time and clicks made meanwhile fold into the next write, so a quick second click neither
 * starts from a stale mode nor lands before the first. Closing the dialog does not stop them;
 * a write that fails after every dialog closed goes to `reportClosed`, since nothing shows
 * `error`. A path has one queue while it is busy, so a reopened dialog continues it.
 */
export class PermissionWrites {
	/** The newest click while writes run, then the server's answer. */
	shown = $state(0);
	writing = $state(false);
	error = $state<string | null>(null);
	/** The server's last answer, which a failed write falls back to. */
	private confirmed: number;
	private next: number | null = null;
	/** Open dialogs showing these writes. */
	private dialogs = 0;
	private readonly path: string;
	private readonly write: (mode: number) => Promise<number>;
	private readonly reportClosed: (message: string) => void;

	private constructor(
		path: string,
		mode: number,
		write: (mode: number) => Promise<number>,
		reportClosed: (message: string) => void
	) {
		this.path = path;
		this.shown = mode;
		this.confirmed = mode;
		this.write = write;
		this.reportClosed = reportClosed;
	}

	/**
	 * The writes for a dialog on `path`: those still running for it, or new ones from `mode`,
	 * the server's answer. `write` sends a mode and resolves to the mode the server reports
	 * afterwards. Call `close` when the dialog goes.
	 */
	static open(
		path: string,
		mode: number,
		write: (mode: number) => Promise<number>,
		reportClosed: (message: string) => void
	): PermissionWrites {
		let writes = active.get(path);
		if (!writes) {
			writes = new PermissionWrites(path, mode, write, reportClosed);
			active.set(path, writes);
		}
		writes.dialogs++;
		return writes;
	}

	toggle(bit: number): void {
		this.shown = toggleBit(this.shown, bit);
		this.error = null;
		this.next = this.shown;
		if (!this.writing) void this.drain();
	}

	/** The dialog is gone: later failures are reported, not shown. */
	close(): void {
		this.dialogs--;
		this.dropIfIdle();
	}

	private dropIfIdle(): void {
		if (this.dialogs === 0 && !this.writing && active.get(this.path) === this) {
			active.delete(this.path);
		}
	}

	private async drain(): Promise<void> {
		this.writing = true;
		try {
			for (let mode = this.next; mode !== null; mode = this.next) {
				this.next = null;
				this.confirmed = await this.write(mode);
			}
		} catch (error) {
			// Later clicks built on the mode that failed.
			this.next = null;
			const message = error instanceof Error ? error.message : 'Could not change the permissions';
			if (this.dialogs === 0) this.reportClosed(message);
			else this.error = message;
		} finally {
			this.shown = this.confirmed;
			this.writing = false;
			this.dropIfIdle();
		}
	}
}
