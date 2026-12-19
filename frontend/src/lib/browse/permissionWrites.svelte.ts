import { toggleBit } from './permissions';

/** Sends `mode` and resolves to the mode the server reports afterwards. */
type Write = (mode: number, signal: AbortSignal) => Promise<number>;

/** Writes of the current session that are still running or held by an open dialog, by path. */
// eslint-disable-next-line svelte/prefer-svelte-reactivity -- Registry membership is not render state.
const active = new Map<string, PermissionWrites>();

/**
 * Changes one item's mode click by click, as Nautilus and Thunar do. Writes run one at a
 * time and clicks made meanwhile fold into the next write, so a quick second click neither
 * starts from a stale mode nor lands before the first. Closing the dialog does not stop them;
 * a write that fails after every dialog closed goes to `reportClosed`, since nothing shows
 * `error`. A path has one queue while it is busy, so a reopened dialog continues it.
 * The writes belong to the session they started in: when it ends, queued clicks are dropped
 * and the running write is aborted, so no click lands with another account's token.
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
	private readonly write: Write;
	private readonly reportClosed: (message: string) => void;
	private readonly session: AbortSignal;
	private readonly end = () => {
		this.next = null;
		this.drop();
	};

	private constructor(
		path: string,
		mode: number,
		write: Write,
		reportClosed: (message: string) => void,
		session: AbortSignal
	) {
		this.path = path;
		this.shown = mode;
		this.confirmed = mode;
		this.write = write;
		this.reportClosed = reportClosed;
		this.session = session;
		session.addEventListener('abort', this.end, { once: true });
	}

	/**
	 * The writes for a dialog on `path`: those still running for it, or new ones from `mode`,
	 * the server's answer. `session` is the signed-in session, which `write` is given so it
	 * aborts when the session ends. Call `close` when the dialog goes.
	 */
	static open(
		path: string,
		mode: number,
		write: Write,
		reportClosed: (message: string) => void,
		session: AbortSignal
	): PermissionWrites {
		let writes = active.get(path);
		if (writes?.session !== session) {
			writes = new PermissionWrites(path, mode, write, reportClosed, session);
			active.set(path, writes);
		}
		writes.dialogs++;
		return writes;
	}

	toggle(bit: number): void {
		if (this.session.aborted) return;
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
		if (this.dialogs === 0 && !this.writing) this.drop();
	}

	private drop(): void {
		this.session.removeEventListener('abort', this.end);
		if (active.get(this.path) === this) active.delete(this.path);
	}

	private async drain(): Promise<void> {
		this.writing = true;
		try {
			for (let mode = this.next; mode !== null; mode = this.next) {
				this.next = null;
				this.confirmed = await this.write(mode, this.session);
			}
		} catch (error) {
			// Later clicks built on the mode that failed.
			this.next = null;
			if (this.session.aborted) return;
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
