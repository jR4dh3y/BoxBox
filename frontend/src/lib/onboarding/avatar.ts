export type AvatarGroup = 'critters' | 'sky-sea' | 'cosmic' | 'cozy';

export interface AvatarPreset {
	id: string;
	label: string;
	group: AvatarGroup;
	family: 'critters' | 'worlds';
	shade: string;
	light: string;
	dark: string;
}

export const avatarGroups: readonly { id: AvatarGroup; label: string }[] = [
	{ id: 'critters', label: 'Critters' },
	{ id: 'sky-sea', label: 'Sky & Sea' },
	{ id: 'cosmic', label: 'Tech & Cosmic' },
	{ id: 'cozy', label: 'Fantasy & Cozy' }
];

export const avatarPresets: readonly AvatarPreset[] = [
	// Critters (12) — rendered by AvatarCritters.svelte
	{
		id: 'cat',
		label: 'Cat',
		group: 'critters',
		family: 'critters',
		shade: '#5337ab',
		light: '#c2b6ff',
		dark: '#8562ea'
	},
	{
		id: 'bear',
		label: 'Bear',
		group: 'critters',
		family: 'critters',
		shade: '#9d462b',
		light: '#ffd28c',
		dark: '#f39a50'
	},
	{
		id: 'fox',
		label: 'Fox',
		group: 'critters',
		family: 'critters',
		shade: '#c23a30',
		light: '#ffb38b',
		dark: '#fe6d56'
	},
	{
		id: 'bunny',
		label: 'Bunny',
		group: 'critters',
		family: 'critters',
		shade: '#c54e8a',
		light: '#ffc4d8',
		dark: '#ef83ad'
	},
	{
		id: 'frog',
		label: 'Frog',
		group: 'critters',
		family: 'critters',
		shade: '#109175',
		light: '#b1f3c1',
		dark: '#54c894'
	},
	{
		id: 'panda',
		label: 'Panda',
		group: 'critters',
		family: 'critters',
		shade: '#2a3040',
		light: '#ffffff',
		dark: '#e4e8f2'
	},
	{
		id: 'shiba',
		label: 'Shiba',
		group: 'critters',
		family: 'critters',
		shade: '#b55b1e',
		light: '#ffe09c',
		dark: '#f29c46'
	},
	{
		id: 'koala',
		label: 'Koala',
		group: 'critters',
		family: 'critters',
		shade: '#4c5870',
		light: '#cfd9ea',
		dark: '#8b99b3'
	},
	{
		id: 'tiger',
		label: 'Tiger',
		group: 'critters',
		family: 'critters',
		shade: '#b84214',
		light: '#ffc86e',
		dark: '#f9812a'
	},
	{
		id: 'wolf',
		label: 'Wolf',
		group: 'critters',
		family: 'critters',
		shade: '#334669',
		light: '#b9cde8',
		dark: '#6d87b0'
	},
	{
		id: 'deer',
		label: 'Deer',
		group: 'critters',
		family: 'critters',
		shade: '#8d4c2a',
		light: '#f4c798',
		dark: '#d68a52'
	},
	{
		id: 'otter',
		label: 'Otter',
		group: 'critters',
		family: 'critters',
		shade: '#633c29',
		light: '#dfb493',
		dark: '#a97352'
	},

	// Sky & Sea (5) — rendered by AvatarWorlds.svelte
	{
		id: 'owl',
		label: 'Owl',
		group: 'sky-sea',
		family: 'worlds',
		shade: '#4c2f80',
		light: '#d8c4ff',
		dark: '#8860cf'
	},
	{
		id: 'penguin',
		label: 'Penguin',
		group: 'sky-sea',
		family: 'worlds',
		shade: '#1c2742',
		light: '#6d84b0',
		dark: '#384c75'
	},
	{
		id: 'duck',
		label: 'Duck',
		group: 'sky-sea',
		family: 'worlds',
		shade: '#c7830e',
		light: '#fff29c',
		dark: '#ffd043'
	},
	{
		id: 'octopus',
		label: 'Octopus',
		group: 'sky-sea',
		family: 'worlds',
		shade: '#a62666',
		light: '#ff9cc8',
		dark: '#eb4f96'
	},
	{
		id: 'axolotl',
		label: 'Axolotl',
		group: 'sky-sea',
		family: 'worlds',
		shade: '#c44b78',
		light: '#ffd4e6',
		dark: '#ff9ec2'
	},

	// Tech & Cosmic (4) — rendered by AvatarWorlds.svelte
	{
		id: 'bot',
		label: 'Bot',
		group: 'cosmic',
		family: 'worlds',
		shade: '#3654a9',
		light: '#9cddff',
		dark: '#5492ed'
	},
	{
		id: 'astro',
		label: 'Astro',
		group: 'cosmic',
		family: 'worlds',
		shade: '#3d5075',
		light: '#f7fbff',
		dark: '#ccd9ee'
	},
	{
		id: 'alien',
		label: 'Alien',
		group: 'cosmic',
		family: 'worlds',
		shade: '#1e8c3a',
		light: '#c3ff8f',
		dark: '#5edb62'
	},
	{
		id: 'catbot',
		label: 'Catbot',
		group: 'cosmic',
		family: 'worlds',
		shade: '#4c268c',
		light: '#d09eff',
		dark: '#8d52f5'
	},

	// Fantasy & Cozy (3) — rendered by AvatarCritters.svelte
	{
		id: 'dragon',
		label: 'Dragon',
		group: 'cozy',
		family: 'critters',
		shade: '#0d7552',
		light: '#9bf5bd',
		dark: '#34b87c'
	},
	{
		id: 'unicorn',
		label: 'Unicorn',
		group: 'cozy',
		family: 'critters',
		shade: '#9d72d6',
		light: '#ffffff',
		dark: '#efe3ff'
	},
	{
		id: 'mushroom',
		label: 'Toadstool',
		group: 'cozy',
		family: 'critters',
		shade: '#9e232e',
		light: '#ff8a80',
		dark: '#e3424b'
	}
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
