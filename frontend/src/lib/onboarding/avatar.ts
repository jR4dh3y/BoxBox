const colors = [
	['#8becff', '#4471fc', '#5d39cf'],
	['#bbafff', '#9d61ed', '#5d36aa'],
	['#ffdc91', '#ff8b63', '#dc415f'],
	['#95f7d1', '#17c6ad', '#1162aa'],
	['#ffb8e8', '#ef6098', '#a940db'],
	['#9ae4ff', '#4fa9ff', '#4454d9'],
	['#daff9f', '#69ce7b', '#0a9375'],
	['#ffe9a0', '#ffb644', '#f26947']
];

// A login keeps its colors and animation timing through list changes.
export function avatarFor(name: string) {
	let seed = 0;
	for (const char of name) seed = (Math.imul(seed, 31) + char.charCodeAt(0)) >>> 0;
	const [light, mid, shade] = colors[seed % colors.length];
	return { light, mid, shade, phase: (seed % 997) / 100 };
}
