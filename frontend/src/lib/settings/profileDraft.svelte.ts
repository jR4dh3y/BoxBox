import {
	saveProfileArt,
	updateOwnProfile,
	type ProfileArt,
	type Cover,
	type EmojiCover
} from '#lib/api/profile.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { initialPattern, shufflePattern, splitEmoji } from './emojiCover.js';
import { preparePhoto } from './profilePhoto.js';

export class ProfileDraft {
	displayName = $state('');
	avatar = $state('');
	photo = $state('');
	cover = $state.raw<Cover>({ kind: 'default' });
	pattern = $state.raw<EmojiCover>(initialPattern);
	text = $state('');
	busy = $state<'photo' | 'cover' | 'saving' | null>(null);
	error = $state('');
	#initialDisplayName: string;
	#initialAvatar: string;
	readonly #session = settingsStore.sessionSignal;

	constructor(art: ProfileArt, displayName: string, avatar = '') {
		this.#initialDisplayName = displayName.trim();
		this.#initialAvatar = avatar;
		this.displayName = displayName;
		this.avatar = avatar;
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

	chooseAvatar(id: string) {
		this.avatar = id;
		this.photo = '';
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

	async save(onsaved: (saved: { art: ProfileArt; displayName: string; avatar: string }) => void) {
		if (this.busy || this.invalidEmoji || this.invalidName) return;
		const art = { photo: this.photo, cover: this.cover };
		const nextName = this.displayName.trim();
		const nameChanged = nextName !== this.#initialDisplayName;
		const avatarChanged = this.avatar !== this.#initialAvatar;
		this.busy = 'saving';
		this.error = '';
		try {
			let savedName = nextName;
			let savedAvatar = this.avatar;
			if (nameChanged || avatarChanged) {
				const updated = await updateOwnProfile(
					{
						...(nameChanged ? { displayName: nextName } : {}),
						...(avatarChanged ? { avatar: this.avatar } : {})
					},
					this.#session
				);
				savedName = updated.displayName;
				savedAvatar = updated.avatar;
				this.#initialDisplayName = savedName;
				this.#initialAvatar = savedAvatar;
			}
			await saveProfileArt(art, this.#session);
			if (!this.#session.aborted) onsaved({ art, displayName: savedName, avatar: savedAvatar });
		} catch (error) {
			this.error = error instanceof Error ? error.message : 'Could not save your profile.';
		} finally {
			this.busy = null;
		}
	}
}
