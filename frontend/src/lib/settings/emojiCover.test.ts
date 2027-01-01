import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseProfileArt } from '#lib/api/profile.js';
import { initialPattern, patternTile, shufflePattern, splitEmoji } from './emojiCover.js';

test('emoji covers count whole glyphs, including joined emoji, skin tones and flags', () => {
	assert.deepEqual(splitEmoji('👩🏽‍💻 🌙🇮🇳❤️'), ['👩🏽‍💻', '🌙', '🇮🇳', '❤️']);
	for (const invalid of ['', 'a🌟', '🌙🌙🌙🌙🌙🌙🌙']) assert.deepEqual(splitEmoji(invalid), []);
});

test('every layout includes all selected emoji and scales the tile', () => {
	for (const layout of ['grid', 'scatter', 'wave', 'orbit'] as const) {
		for (let count = 1; count <= 6; count++) {
			const emoji = splitEmoji('🌻🌟🐝🌞🌙🍀').slice(0, count);
			const tile = patternTile({ ...initialPattern, emoji, layout });
			assert.deepEqual(new Set(tile.cells.map((c) => c.emoji)), new Set(emoji));
			assert.ok(patternTile({ ...initialPattern, emoji, layout, size: 9 }).width > tile.width);
		}
	}
});

test('profile responses only accept supported covers and embedded photos', () => {
	const art = { photo: '', cover: initialPattern };
	assert.deepEqual(parseProfileArt(art), art);
	assert.throws(() => parseProfileArt({ ...art, photo: 'https://example.com/photo' }));
	for (const cover of [
		{ kind: 'photo', image: 'https://example.org/cover' },
		{ ...initialPattern, size: 0 },
		{ ...initialPattern, size: 10 },
		{ ...initialPattern, color: 'unknown' },
		{ ...initialPattern, emoji: [] },
		{ ...initialPattern, layout: 'unknown' }
	]) {
		assert.throws(() => parseProfileArt({ ...art, cover }));
	}
});

test('shuffle changes the arrangement while keeping the chosen color and scale', () => {
	const next = shufflePattern(initialPattern);
	assert.notEqual(next.layout, initialPattern.layout);
	assert.equal(next.color, initialPattern.color);
	assert.equal(next.size, initialPattern.size);
	assert.equal(new Set(next.emoji).size, 4);
	assert.deepEqual(splitEmoji(next.emoji.join('')), next.emoji);
});
