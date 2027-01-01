<svelte:options namespace="svg" />

<script lang="ts">
	import type { AvatarPreset } from '#lib/onboarding/avatar.js';

	let { face, id }: { face: AvatarPreset; id: string } = $props();
</script>

{#snippet eyes(y: number, spread: number, radius: number, color = 'url(#' + id + '-glass)')}
	<g class="eyes">
		{#each [40 - spread, 40 + spread] as x (x)}
			<ellipse cx={x} cy={y} rx={radius} ry={radius * 1.2} fill={color} />
			<circle cx={x - radius * 0.31} cy={y - radius * 0.44} r={radius * 0.38} fill="white" />
			<circle cx={x + radius * 0.4} cy={y + radius * 0.42} r={radius * 0.16} fill="#bfeaff" />
		{/each}
	</g>
{/snippet}

{#snippet cheeks(y: number, spread: number)}
	<g fill="#ff6888" opacity=".6">
		<ellipse cx={40 - spread} cy={y} rx="4.4" ry="2.4" />
		<ellipse cx={40 + spread} cy={y} rx="4.4" ry="2.4" />
	</g>
{/snippet}

{#snippet sparkle(x: number, y: number, size: number, color = 'white')}
	<path
		transform="translate({x} {y}) scale({size})"
		fill={color}
		d="M0 -1Q.14 -.12 .85 0Q.14 .12 0 1Q-.14 .12 -.85 0Q-.14 -.12 0 -1"
	/>
{/snippet}

{#if face.id === 'owl'}
	<!-- Cozy owl: swept feathered ear tufts, soft heart-shaped facial disc, balanced eyes & golden beak -->
	<path d="M16 33Q10 21 13 12Q18 11 29 22Z" />
	<path d="M64 33Q70 21 67 12Q62 11 51 22Z" />
	<path d="M16 17L24 23L18 28ZM64 17L56 23L62 28Z" fill={face.shade} opacity=".75" />
	<path d="M11 46C11 28 22 19 40 19S69 28 69 46Q69 69 40 69Q11 69 11 46Z" />
	<!-- Soft heart-shaped facial disc -->
	<path
		d="M16 42C16 28 28 24 40 33C52 24 64 28 64 42C64 54 53 60 40 62C27 60 16 54 16 42Z"
		fill="url(#{id}-cream)"
	/>
	<!-- Gentle feathered brow V giving warm owl expression -->
	<path d="M21 29Q32 27 40 34Q48 27 59 29Q50 23 40 27Q30 23 21 29Z" fill={face.light} />
	<!-- Soft cream eye circles (subtle, no harsh rings) -->
	<circle cx="27" cy="42" r="9.2" fill="#fffdf7" />
	<circle cx="53" cy="42" r="9.2" fill="#fffdf7" />
	{@render eyes(42, 13, 5.4)}
	{@render cheeks(51, 18.5)}
	<!-- Neat sculpted golden diamond beak -->
	<path d="M35.5 47.5Q40 43.5 44.5 47.5L40 54.5Z" fill="#e87e1e" />
	<path d="M35.5 47.5Q40 43.5 44.5 47.5L40 49.5Z" fill="#ffd24d" />
	<!-- Soft chest plumage scallops on lower belly -->
	<path d="M25 60Q40 57 55 60Q51 68.5 40 69Q29 68.5 25 60Z" fill="url(#{id}-cream)" opacity=".88" />
	<path
		d="M30 62.5Q33 65.5 36 62.5M37 64Q40 67 43 64M44 62.5Q47 65.5 50 62.5"
		fill="none"
		stroke={face.dark}
		stroke-width="1.9"
		stroke-linecap="round"
		opacity=".75"
	/>
{:else if face.id === 'penguin'}
	<!-- Clean, crisp penguin: smooth glossy dome, soft snow-white face mask, neat tucked flippers & golden beak -->
	<path d="M15 44Q7 48 9 57Q12 61 18 56Z" fill={face.dark} />
	<path d="M65 44Q73 48 71 57Q68 61 62 56Z" fill={face.dark} />
	<path d="M12 46C12 24 23 15 40 15S68 24 68 46Q68 70 40 70Q12 70 12 46Z" />
	<!-- Subtle glossy dome highlight -->
	<path
		d="M23 24Q29 19 38 19"
		fill="none"
		stroke="white"
		stroke-width="3"
		stroke-linecap="round"
		opacity=".32"
	/>
	<!-- Classic snow-white penguin face mask -->
	<path
		d="M17 45C17 30 28 24 40 32C52 24 63 30 63 45C63 59 54 68 40 68S17 59 17 45Z"
		fill="#fafcff"
	/>
	<path d="M20 57Q40 65 60 57Q55 68 40 68Q25 68 20 57Z" fill="#e6effc" opacity=".6" />
	{@render eyes(42, 12, 5.2)}
	{@render cheeks(50, 17)}
	<!-- Plump rounded golden penguin beak -->
	<path d="M33 49Q40 43.5 47 49Q46 56.5 40 56.5Q34 56.5 33 49Z" fill="#eb821c" />
	<path d="M33 49Q40 43.5 47 49Q40 51.5 33 49Z" fill="#ffd24d" />
	<path
		d="M37 47.2Q40 46.2 42.5 47.2"
		fill="none"
		stroke="#fff4be"
		stroke-width="1.6"
		stroke-linecap="round"
	/>
{:else if face.id === 'duck'}
	<path
		d="M32 20Q24 14 28 9Q33 13 38 12Q37 6 43 5Q42 12 54 12Q52 16 48 18C61 20 70 32 70 47C70 76 10 76 10 47Q10 25 32 20"
	/>
	<path
		d="M18 34Q21 25 31 24"
		fill="none"
		stroke="#fffce0"
		stroke-width="4"
		stroke-linecap="round"
	/>
	<circle cx="17" cy="39" r="1.8" fill="white" />
	{@render eyes(40, 13, 5.6)}
	{@render cheeks(49, 21)}
	<path d="M25 52Q40 45 55 52Q53 61 40 61Q27 61 25 52" fill="#df6224" />
	<path d="M23 51C32 49 33 45 40 45S48 49 57 51Q60 56 40 56T23 51" fill="#ff9a22" />
	<path
		d="M35 49Q39 47 42 48"
		fill="none"
		stroke="#ffe693"
		stroke-width="2.5"
		stroke-linecap="round"
	/>
{:else if face.id === 'octopus'}
	<path
		d="M14 43C10 8 66 2 66 40Q66 55 74 51C79 61 66 66 61 60C61 70 52 72 47 65Q40 76 33 65C27 72 18 69 19 60C11 66 2 59 6 51Q14 55 14 43"
	/>
	<path
		d="M11 57Q17 61 22 55Q20 65 28 64M34 61Q40 71 46 61M52 64Q60 65 58 55Q63 61 69 57"
		fill="none"
		stroke="#ffafc9"
		stroke-width="3.2"
		stroke-linecap="round"
	/>
	<path
		d="M24 27Q28 21 37 21"
		fill="none"
		stroke="#ffe4ee"
		stroke-width="4"
		stroke-linecap="round"
	/>
	<g fill={face.shade} opacity=".55">
		<circle cx="53" cy="26" r="3" /><circle cx="48" cy="21" r="1.8" /><circle
			cx="57"
			cy="31"
			r="1.3"
		/>
	</g>
	{@render eyes(40, 12, 5.6)}
	<path d="M20 49h5M55 49h5" stroke="#ffc1bc" stroke-width="4.5" stroke-linecap="round" />
	<ellipse cx="40" cy="49" rx="5.6" ry="6.2" fill="#712451" stroke="#ffacc7" stroke-width="3.3" />
{:else if face.id === 'axolotl'}
	{#each [1, -1] as side (side)}
		<g transform="translate(40 0) scale({side} 1)">
			<path
				d="M-18 53Q-39 60 -36 48L-26 44Q-40 41 -37 30Q-35 26 -23 34Q-35 17 -29 13Q-23 10 -14 31Z"
				fill="#eb4c81"
			/>
			<path
				d="M-19 36L-27 20M-21 41L-33 34M-22 46L-32 50"
				fill="none"
				stroke="#ffa7b9"
				stroke-width="3"
				stroke-linecap="round"
			/>
		</g>
	{/each}
	<path d="M12 47C12 31 24 20 40 20S68 31 68 47Q68 67 40 67T12 47" />
	<path
		d="M23 32Q26 27 34 26"
		fill="none"
		stroke="#fff4fc"
		stroke-width="4"
		stroke-linecap="round"
	/>
	<ellipse cx="40" cy="57" rx="17" ry="8" fill="#ffe3ed" opacity=".72" />
	{@render eyes(43, 13, 5.7)}
	{@render cheeks(51, 18)}
	<path
		d="M32 52Q40 61 48 52"
		fill="none"
		stroke="#71314e"
		stroke-width="2.3"
		stroke-linecap="round"
	/>
	<path d="M37 46h.1M43 46h.1" stroke={face.shade} stroke-width="2" stroke-linecap="round" />
{:else if face.id === 'bot'}
	<path d="M40 27V12" stroke={face.shade} stroke-width="5" />
	<circle cx="40" cy="12" r="7" />
	<circle cx="38" cy="10" r="2" fill="white" />
	<rect x="3" y="35" width="74" height="19" rx="6" fill={face.shade} />
	<rect x="8" y="19" width="64" height="51" rx="19" />
	<rect
		x="13"
		y="27"
		width="54"
		height="35"
		rx="15"
		fill="url(#{id}-glass)"
		stroke="#ceeaff"
		stroke-width="1.6"
	/>
	<path
		d="M19 41Q19 32 29 32H46"
		stroke="white"
		stroke-width="3"
		fill="none"
		stroke-linecap="round"
		opacity=".25"
	/>
	<g class="eyes">
		{#each [26, 54] as x (x)}
			<ellipse cx={x} cy="43" rx="4.5" ry="7.5" fill="#7efaff" />
			<circle cx={x - 1.7} cy="40" r="2.3" fill="white" />
		{/each}
	</g>
	<path
		d="M36 50Q40 55 44 50"
		stroke="#7efaff"
		stroke-width="2.4"
		fill="none"
		stroke-linecap="round"
	/>
{:else if face.id === 'astro'}
	<!-- Sleek space helmet: compact metallic side comm pods, sculpted neck ring & starlit curved visor -->
	<!-- Compact metallic comm pods -->
	<rect x="8" y="31" width="9" height="17" rx="4.5" fill="#5e7299" />
	<rect x="63" y="31" width="9" height="17" rx="4.5" fill="#5e7299" />
	<circle cx="11.5" cy="39.5" r="2" fill="#ffb84d" />
	<circle cx="68.5" cy="39.5" r="2" fill="#ffb84d" />
	<!-- Sculpted spacesuit neck ring -->
	<path d="M21 59Q40 66 59 59L57 67Q40 72 23 67Z" fill="#52658a" />
	<path
		d="M26 64Q40 68 54 64"
		fill="none"
		stroke="#ff9d42"
		stroke-width="2.6"
		stroke-linecap="round"
	/>
	<!-- Pearlescent helmet dome -->
	<circle cx="40" cy="39" r="28" />
	<path
		d="M21 24Q29 14.5 43 15.5"
		fill="none"
		stroke="white"
		stroke-width="3.6"
		stroke-linecap="round"
		opacity=".9"
	/>
	<!-- Deep-space curved glass visor -->
	<path
		d="M16 42C16 26.5 26 21 40 21S64 26.5 64 42C64 55 54 60.5 40 60.5S16 55 16 42Z"
		fill="url(#{id}-glass)"
		stroke="#8ba2cc"
		stroke-width="1.8"
	/>
	<!-- Subtle glass reflection band -->
	<path d="M20 39Q23 25 42 25L27 52Q20 48 20 39Z" fill="#8fdcff" opacity=".18" />
	<path
		d="M22 35Q24 29 31 27"
		fill="none"
		stroke="white"
		stroke-width="2.6"
		stroke-linecap="round"
		opacity=".68"
	/>
	{@render sparkle(53, 29, 3.4, '#fff7cc')}
	{@render sparkle(58, 34, 2, '#99e9ff')}
	<!-- Expressive glowing LED visor eyes & cheerful smile -->
	<g class="eyes">
		{#each [29.5, 50.5] as x (x)}
			<rect x={x - 3.6} y="36.5" width="7.2" height="10.5" rx="3.6" fill="#8ef7ff" />
			<circle cx={x - 1} cy="39.3" r="1.8" fill="white" />
		{/each}
	</g>
	<path
		d="M36 50.5Q40 54.5 44 50.5"
		fill="none"
		stroke="#8ef7ff"
		stroke-width="2.2"
		stroke-linecap="round"
	/>
{:else if face.id === 'alien'}
	<path
		d="M28 25Q26 16 18 12M52 25Q54 16 62 12"
		fill="none"
		stroke={face.shade}
		stroke-width="3.5"
	/>
	{#each [17, 63] as x (x)}
		<circle cx={x} cy="12" r="5.5" /><circle cx={x - 1} cy="10" r="1.8" fill="white" />
	{/each}
	<path d="M9 39C9 24 22 16 40 16S71 24 71 39C71 53 50 70 40 70S9 53 9 39" />
	<path
		d="M20 29Q26 22 35 22"
		fill="none"
		stroke="#efffdc"
		stroke-width="4"
		stroke-linecap="round"
		opacity=".8"
	/>
	<path d="M36 30L40 24L44 30L40 33Z" fill={face.shade} opacity=".65" />
	<g class="eyes">
		{#each [1, -1] as side (side)}
			<g transform="translate(40 0) scale({side} 1)">
				<path d="M-23 34Q-8 32 -5 50Q-23 53 -23 34" fill="url(#{id}-glass)" />
				<circle cx="-17" cy="39.5" r="2.9" fill="#fff" />
				<circle cx="-12" cy="45" r="1.5" fill="#a3ffcb" />
			</g>
		{/each}
	</g>
	{@render cheeks(52, 15)}
	<path
		d="M35 55Q40 59 45 55"
		stroke="#174430"
		stroke-width="2.4"
		fill="none"
		stroke-linecap="round"
	/>
{:else if face.id === 'catbot'}
	<path d="M9 42L10 12Q11 6 16 9L32 21H48L64 9Q69 6 70 12L71 42Z" />
	<path d="M15 16L16 32L27 25ZM65 16L64 32L53 25Z" fill="#ff96dc" />
	<rect x="4" y="34" width="72" height="20" rx="6" fill={face.shade} />
	<rect x="9" y="21" width="62" height="47" rx="20" />
	<path
		d="M14 45Q14 28 31 30L40 32L49 30Q66 28 66 45Q66 61 48 61H32Q14 61 14 45"
		fill="url(#{id}-glass)"
		stroke="#efb8ff"
		stroke-width="1.7"
	/>
	<path d="M33 24L40 21L47 24L40 28Z" fill="#a9f8ff" />
	<g class="eyes" fill="#ffb4ee">
		{#each [27, 53] as x (x)}
			<rect x={x - 4} y="37" width="8" height="13" rx="4" />
			<circle cx={x - 1} cy="40" r="2" fill="#fff" />
		{/each}
	</g>
	<path
		d="M34 51Q37 55 40 50Q43 55 46 51M12 47L6 45M13 51L6 53M68 47L74 45M67 51L74 53"
		fill="none"
		stroke="#8efbff"
		stroke-width="2.1"
		stroke-linecap="round"
	/>
{/if}
