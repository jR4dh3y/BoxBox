import {
	saveProfileArt,
	updateOwnDisplayName,
	type ProfileArt,
	type Cover,
	type EmojiCover
} from '#lib/api/profile.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { initialPattern, shufflePattern, splitEmoji } from './emojiCover.js';
import { preparePhoto } from './profilePhoto.js';

export class ProfileDraft {
	displayName = $state('');
	photo = $state('');
	cover = $state.raw<Cover>({ kind: 'default' });
	pattern = $state.raw<EmojiCover>(initialPattern);
	text = $state('');
	busy = $state<'photo' | 'cover' | 'saving' | null>(null);
	error = $state('');
	readonly #initialDisplayName: string;
	readonly #session = settingsStore.sessionSignal;

	constructor(art: ProfileArt, displayName: string) {
		this.#initialDisplayName = displayName.trim();
		this.displayName = displayName;
		this.photo = art.photo;
		this.cover = art.cover;
		if (art.cover.kind === 'emoji') this.pattern = art.cover;
		this.text = this.pattern.emoji.join('');
	}

	get invalidName() {
		const trimmed = this.displayName.trim();
		return !trimmed || [...trimmed].length > 80;
	}

	get invalidEmoji() {
		return this.cover.kind === 'emoji' && !splitEmoji(this.text).length;
	}

	setEmoji(text: string) {
		this.text = text;
		const emoji = splitEmoji(text);
		if (emoji.length) this.updatePattern({ emoji });
	}

	toggleEmoji(glyph: string) {
		const glyphs = splitEmoji(this.text);
		this.setEmoji(
			(glyphs.includes(glyph) ? glyphs.filter((e) => e !== glyph) : [...glyphs, glyph]).join('')
		);
	}

	shuffle() {
		this.choosePattern(shufflePattern(this.pattern));
	}

	choosePattern(pattern: EmojiCover) {
		this.cover = this.pattern = pattern;
		this.text = this.pattern.emoji.join('');
	}

	updatePattern(change: Partial<EmojiCover>) {
		this.cover = this.pattern = { ...this.pattern, ...change };
	}

	async upload(target: 'photo' | 'cover', input: HTMLInputElement) {
		const file = input.files?.[0];
		input.value = '';
		if (!file || this.busy) return;
		this.busy = target;
		this.error = '';
		try {
			const image = await preparePhoto(file, target);
			if (target === 'photo') this.photo = image;
			else this.cover = { kind: 'photo', image };
		} catch (error) {
			this.error = error instanceof Error ? error.message : 'Could not open this photo.';
		} finally {
			this.busy = null;
		}
	}

	async save(onsaved: (saved: { art: ProfileArt; displayName: string }) => void) {
		if (this.busy || this.invalidEmoji || this.invalidName) return;
		const art = { photo: this.photo, cover: this.cover };
		const nextName = this.displayName.trim();
		const nameChanged = nextName !== this.#initialDisplayName;
		this.busy = 'saving';
		this.error = '';
		try {
			const savedName = nameChanged
				? await updateOwnDisplayName(nextName, this.#session)
				: nextName;
			await saveProfileArt(art, this.#session);
			if (!this.#session.aborted) onsaved({ art, displayName: savedName });
		} catch (error) {
			this.error = error instanceof Error ? error.message : 'Could not save your profile.';
		} finally {
			this.busy = null;
		}
	}
}
