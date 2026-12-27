export const avatarPresets = [
	{ id: 'cat', hue: -69, light: '#c2b6ff', dark: '#8562ea' },
	{ id: 'bear', hue: 23, light: '#ffd28c', dark: '#f39a50' },
	{ id: 'bot', hue: -105, light: '#9cddff', dark: '#5492ed' },
	{ id: 'frog', hue: 104, light: '#b1f3c1', dark: '#54c894' },
	{ id: 'bunny', hue: -26, light: '#ffc4d8', dark: '#ef83ad' },
	{ id: 'fox', hue: 0, light: '#ffb38b', dark: '#fe6d56' }
];

export function avatarFor(name: string, preset?: string) {
	let seed = 0;
	for (const char of name) seed = (Math.imul(seed, 31) + char.charCodeAt(0)) >>> 0;
	return {
		...(avatarPresets.find((option) => option.id === preset) ??
			avatarPresets[seed % avatarPresets.length]),
		phase: (seed % 997) / 100
	};
}
