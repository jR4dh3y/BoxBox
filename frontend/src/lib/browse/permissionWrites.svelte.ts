import { toggleBit } from './permissions';

/**
 * Changes one item's mode click by click, as Nautilus and Thunar do. Writes run one at a
 * time and clicks made meanwhile fold into the next write, so a quick second click neither
 * starts from a stale mode nor lands before the first. Closing the dialog does not stop them;
 * a write that fails after it closed goes to `reportClosed`, since nothing shows `error`.
 */
export class PermissionWrites {
	/** The newest click while writes run, then the server's answer. */
	shown = $state(0);
	writing = $state(false);
	error = $state<string | null>(null);
	/** The server's last answer, which a failed write falls back to. */
	private confirmed: number;
	private next: number | null = null;
	private closed = false;
	private readonly write: (mode: number) => Promise<number>;
	private readonly reportClosed: (message: string) => void;

	/** `write` sends a mode and resolves to the mode the server reports afterwards. */
	constructor(
		mode: number,
		write: (mode: number) => Promise<number>,
		reportClosed: (message: string) => void
	) {
		this.shown = mode;
		this.confirmed = mode;
		this.write = write;
		this.reportClosed = reportClosed;
	}

	toggle(bit: number): void {
		this.shown = toggleBit(this.shown, bit);
		this.error = null;
		this.next = this.shown;
		if (!this.writing) void this.drain();
	}

	/** The dialog is gone: later failures are reported, not shown. */
	close(): void {
		this.closed = true;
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
			if (this.closed) this.reportClosed(message);
			else this.error = message;
		} finally {
			this.shown = this.confirmed;
			this.writing = false;
		}
	}
}
