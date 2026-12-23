/**
 * The file and sidebar hover cards. Their code loads when the pointer first reaches an item, so
 * a page that is only clicked through never downloads it; until it arrives, this keeps where the
 * pointer is.
 */
import type { FileInfo } from '#lib/api/files.js';
import type {
	DriveHover,
	DriveHoverOptions,
	HoverCard,
	HoverCardOptions,
	PlaceHover,
	PlaceHoverOptions
} from './hoverCard.svelte.js';
import type { HoverPoint, HoverTarget, SidebarHover } from './hoverPoint.js';

export type Resting = { kind: 'file'; item: FileInfo; at: HoverPoint } | SidebarHover;

export type HoverCardsOptions = HoverCardOptions &
	Pick<DriveHoverOptions, 'stats'> &
	Pick<PlaceHoverOptions, 'roots'>;

/** The cards of one view (`createCards`), which show one at a time. */
export interface Cards {
	file: HoverCard;
	drive: DriveHover;
	place: PlaceHover;
	/** Whether any of them shows, so the view loads where they are drawn. */
	readonly shown: boolean;
	/** The card for what the pointer rests on, the others hidden. */
	show(resting: Resting): void;
	hide(): void;
}

export class HoverCards {
	cards = $state.raw<Cards>();
	/** The cards' code would not download; views keep their native tooltips instead. */
	failed = $state(false);
	private resting: Resting | null = null;
	private readonly options: HoverCardsOptions;

	constructor(options: HoverCardsOptions) {
		this.options = options;
	}

	/** What rows and tiles report to. */
	readonly files: HoverTarget = {
		rest: (item, at) => this.point({ kind: 'file', item, at }),
		hide: () => this.point(null)
	};

	/** The pointer left, pressed, or a menu, drag or dialog covered what it rested on. */
	hide(): void {
		this.point(null);
	}

	/** What the pointer rests on, such as a sidebar row, or null once it is gone. */
	readonly point = (resting: Resting | null): void => {
		this.resting = resting;
		if (!resting) return this.cards?.hide();
		if (this.cards) return this.cards.show(resting);
		if (this.failed || resting.at.touch || !this.options.enabled()) return;
		import('./hoverCard.svelte.js').then(
			({ createCards }) => {
				this.cards ??= createCards(this.options);
				// The pointer may have left while the code loaded.
				if (this.resting) this.cards.show(this.resting);
			},
			// A browser keeps a failed import, so trying again before a reload would not help.
			() => (this.failed = true)
		);
	};
}
