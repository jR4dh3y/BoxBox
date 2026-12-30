import { apiRequest } from './client.js';
import { array, nonEmptyString, record, string } from './parse.js';

export const patternColors = [
	'auto',
	'violet',
	'rose',
	'peach',
	'mint',
	'night',
	'original'
] as const;
export const patternLayouts = ['grid', 'wave', 'scatter', 'orbit'] as const;
export type EmojiCover = {
	kind: 'emoji';
	emoji: string[];
	layout: (typeof patternLayouts)[number];
	color: (typeof patternColors)[number];
	size: number;
};

export type Cover = { kind: 'default' } | { kind: 'photo'; image: string } | EmojiCover;
export interface ProfileArt {
	photo: string;
	cover: Cover;
}

function photoURL(value: unknown): string {
	const src = string(value, 'photo');
	if (!src.startsWith('data:image/jpeg;base64,')) throw new Error('Invalid profile image');
	return src;
}

export function parseProfileArt(value: unknown): ProfileArt {
	const profile = record(value, 'profile');
	const photo = profile.photo === '' ? '' : photoURL(profile.photo);
	const cover = record(profile.cover, 'cover');
	const { kind, image, emoji, size } = cover;
	if (kind === 'default') return { photo, cover: { kind } };
	if (kind === 'photo') return { photo, cover: { kind, image: photoURL(image) } };
	if (
		kind === 'emoji' &&
		typeof size === 'number' &&
		Number.isInteger(size) &&
		size >= 1 &&
		size <= 9
	) {
		const layout = patternLayouts.find((option) => option === cover.layout);
		const color =
			patternColors.find((option) => option === cover.color) ??
			(cover.color === undefined ? 'auto' : undefined);
		const glyphs = array(emoji, 'emoji').map((item) => nonEmptyString(item, 'emoji'));
		if (
			layout &&
			color &&
			glyphs.length >= 1 &&
			glyphs.length <= 6 &&
			glyphs.every((s) => s.length <= 64)
		)
			return { photo, cover: { kind, emoji: glyphs, layout, size, color } };
	}
	throw new Error('Invalid profile cover');
}

export async function getProfileArt(signal: AbortSignal): Promise<ProfileArt> {
	return parseProfileArt(await apiRequest('/auth/me/profile', { signal }));
}

export function saveProfileArt(body: ProfileArt, signal: AbortSignal): Promise<void> {
	return apiRequest('/auth/me/profile', { method: 'PUT', body, signal });
}

export async function updateOwnProfile(
	body: { displayName?: string; avatar?: string },
	signal: AbortSignal
): Promise<{ displayName: string; avatar: string }> {
	const data = record(await apiRequest('/auth/me', { method: 'PATCH', body, signal }), 'profile');
	return {
		displayName: nonEmptyString(data.displayName, 'displayName'),
		avatar: string(data.avatar ?? '', 'avatar')
	};
}
