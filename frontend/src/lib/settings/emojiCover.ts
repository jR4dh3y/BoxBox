import { patternLayouts, type EmojiCover } from '#lib/api/profile.js';

export const initialPattern: EmojiCover = {
	kind: 'emoji',
	emoji: ['🪐', '✨', '🌙', '🚀'],
	layout: 'scatter',
	color: 'auto',
	size: 5
};

export const patternPresets: { name: string; cover: EmojiCover }[] = [
	{ name: 'Stargazing', cover: { ...initialPattern, color: 'night', size: 8 } },
	{
		name: 'Bloom',
		cover: { ...initialPattern, emoji: ['🌸', '🍀', '✨'], layout: 'orbit', color: 'mint', size: 7 }
	},
	{
		name: 'Cherry pop',
		cover: { ...initialPattern, emoji: ['🍒', '❤️'], layout: 'wave', color: 'rose', size: 8 }
	}
];

export const emojiPalette = [
	'🪐',
	'✨',
	'🌙',
	'🚀',
	'☀️',
	'☁️',
	'⚡',
	'🌈',
	'🌸',
	'🍀',
	'🍒',
	'🍎',
	'🐱',
	'🐶',
	'❤️',
	'🎵'
];
export const palette = {
	auto: { name: 'Match accent', hue: 'var(--color-accent-base)' },
	violet: { name: 'Lavender', hue: '#a677ec' },
	rose: { name: 'Rose', hue: '#f376ae' },
	peach: { name: 'Peach', hue: '#ff9551' },
	mint: { name: 'Mint', hue: '#32be94' },
	night: { name: 'Midnight', hue: '#756ae8' },
	original: { name: 'Full color', hue: 'var(--color-accent-base)' }
};
export const layoutLabels = { grid: 'Grid', wave: 'Wave', scatter: 'Scatter', orbit: 'Orbit' };

export function shufflePattern(pattern: EmojiCover): EmojiCover {
	const options = emojiPalette.slice();
	const emoji = Array.from(
		{ length: 4 },
		() => options.splice(Math.floor(Math.random() * options.length), 1)[0]
	);
	const layouts = patternLayouts.filter((item) => item !== pattern.layout);
	return { ...pattern, emoji, layout: layouts[Math.floor(Math.random() * layouts.length)] };
}

const segmenter = new Intl.Segmenter();
const encoder = new TextEncoder();

export function splitEmoji(input: string): string[] {
	const glyphs = [];
	for (const { segment } of segmenter.segment(input)) {
		if (!segment.trim()) continue;
		if (
			!/[\p{Extended_Pictographic}\p{Regional_Indicator}]/u.test(segment) ||
			encoder.encode(segment).length > 64
		)
			return [];
		glyphs.push(segment);
		if (glyphs.length > 6) return [];
	}
	return glyphs;
}

// A repeating SVG tile keeps the glyph count independent of the banner width.
export function patternTile(cover: EmojiCover) {
	const step = 22 + 5 * cover.size;
	const glyphs = cover.emoji;
	if (cover.layout === 'orbit') {
		const center = 1.42 * step;
		const cells = Array.from({ length: 8 }, (_, i) => {
			const angle = (i * Math.PI) / 4;
			return {
				emoji: glyphs[i % glyphs.length],
				x: center + Math.cos(angle) * step,
				y: center + Math.sin(angle) * step,
				rotation: i * 45 + 90,
				size: step * 0.55
			};
		});
		cells.push({ emoji: glyphs[0], x: center, y: center, rotation: 0, size: step * 0.76 });
		return { width: center * 2, height: center * 2, cells };
	}
	const wave = cover.layout === 'wave';
	const scattered = cover.layout === 'scatter';
	const columns = wave ? 6 : 4;
	const rows = 4;
	const cells = Array.from({ length: columns * rows }, (_, i) => {
		const col = i % columns;
		const row = Math.floor(i / columns);
		const shift = columns % glyphs.length === 0 ? row : 0;
		let x = col + 0.5;
		let y = row + 0.5;
		if (wave) y += 0.23 * Math.sin((col * Math.PI) / 3);
		if (scattered) {
			x += [0.08, -0.09, 0.07, -0.07][(col + row) % 4];
			y += [0.12, -0.11, 0.04, -0.07][(col + 2 * row) % 4];
		}
		return {
			emoji: glyphs[(i + shift) % glyphs.length],
			x: x * step,
			y: y * step,
			rotation: scattered ? [-24, 14, -12, 28, 8, -20, 18][i % 7] : 0,
			size: step * (scattered && i % 3 === 1 ? 0.43 : 0.63)
		};
	});
	return { width: step * columns, height: step * rows, cells };
}
