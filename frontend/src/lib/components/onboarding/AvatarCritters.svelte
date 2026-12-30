<script lang="ts">
	import type { AvatarPreset } from '#lib/onboarding/avatar.js';

	let { face, id }: { face: AvatarPreset; id: string } = $props();
</script>

{#if face.id === 'cat'}
	<path d="M10 44Q4 -2 17 8L40 26L63 8Q76 -2 70 44Z" />
	<path d="M15 16L17 35L30 27ZM65 16L63 35L50 27Z" fill={face.shade} />
	<path d="M17 21L19 34L27 28ZM63 21L61 34L53 28Z" fill="#ffc4b7" />
	<path d="M8 48C8 30 19 19 40 19S72 30 72 48Q72 70 40 70Q8 70 8 48" />
	<path
		d="M32 21L35 28M40 21V31M48 21L45 28M10 42L15 44M70 42L65 44"
		fill="none"
		stroke={face.shade}
		stroke-width="4"
		stroke-linecap="round"
	/>
	<path
		d="M16 54L5 52M16 58L7 61M64 54L75 52M64 58L73 61"
		stroke="#fff7fb"
		stroke-width="2"
		stroke-linecap="round"
	/>
	<path
		d="M16 52H22M58 52H64"
		stroke="#ff627a"
		stroke-width="5"
		stroke-linecap="round"
		opacity=".63"
	/>
	<g class="eyes">
		{#each [26, 54] as x (x)}
			<ellipse cx={x} cy="43" rx="6" ry="7.5" fill="url(#{id}-glass)" />
			<circle cx={x - 1.7} cy="40" r="2.3" fill="white" />
		{/each}
	</g>
	<path d="M34 50Q40 47 46 50Q45 55 40 55Q35 55 34 50" fill="#33243a" />
	<path
		d="M40 55Q37 61 33 57M40 55Q43 61 47 57"
		fill="none"
		stroke="#392238"
		stroke-width="2"
		stroke-linecap="round"
	/>
{:else if face.id === 'bear'}
	{#each [18, 62] as x (x)}
		<circle cx={x} cy="24" r="14" />
		<circle cx={x} cy="24" r="8" fill={face.shade} />
		<circle cx={x} cy="26" r="6" fill={face.light} />
	{/each}
	<path d="M8 48C8 30 19 19 40 19S72 30 72 48Q72 70 40 70Q8 70 8 48" />
	<ellipse cx="40" cy="55" rx="16" ry="12" fill="url(#{id}-cream)" />
	<path
		d="M16 52H22M58 52H64"
		stroke="#ff627a"
		stroke-width="5"
		stroke-linecap="round"
		opacity=".63"
	/>
	<g class="eyes">
		{#each [26, 54] as x (x)}
			<ellipse cx={x} cy="43" rx="6" ry="7.5" fill="url(#{id}-glass)" />
			<circle cx={x - 1.7} cy="40" r="2.3" fill="white" />
		{/each}
	</g>
	<path d="M34 50Q40 47 46 50Q45 55 40 55Q35 55 34 50" fill="#33243a" />
	<path
		d="M40 55Q37 61 33 57M40 55Q43 61 47 57"
		fill="none"
		stroke="#392238"
		stroke-width="2"
		stroke-linecap="round"
	/>
{:else if face.id === 'fox'}
	<path d="M10 44Q4 -2 17 8L40 26L63 8Q76 -2 70 44Z" />
	<path d="M15 16L17 35L30 27ZM65 16L63 35L50 27Z" fill={face.shade} />
	<path d="M17 21L19 34L27 28ZM63 21L61 34L53 28Z" fill="#ffc4b7" />
	<path d="M8 48C8 30 19 19 40 19S72 30 72 48Q72 70 40 70Q8 70 8 48" />
	<path d="M6 43Q23 42 40 55Q57 42 74 43Q68 68 40 70Q12 68 6 43" fill="url(#{id}-cream)" />
	<path d="M32 20L40 33L48 20Q40 18 32 20" fill="#ffe6b4" />
	<path
		d="M16 52H22M58 52H64"
		stroke="#ff627a"
		stroke-width="5"
		stroke-linecap="round"
		opacity=".63"
	/>
	<g class="eyes">
		{#each [26, 54] as x (x)}
			<ellipse cx={x} cy="43" rx="6" ry="7.5" fill="url(#{id}-glass)" />
			<circle cx={x - 1.7} cy="40" r="2.3" fill="white" />
		{/each}
	</g>
	<path d="M34 50Q40 47 46 50Q45 55 40 55Q35 55 34 50" fill="#33243a" />
	<path
		d="M40 55Q37 61 33 57M40 55Q43 61 47 57"
		fill="none"
		stroke="#392238"
		stroke-width="2"
		stroke-linecap="round"
	/>
{:else if face.id === 'bunny'}
	<path d="M24 37C-8 3 28-16 34 31L45 30C56-15 86 9 56 38Z" />
	<path
		d="M17 12L27 29M62 12L53 29"
		fill="none"
		stroke="#fef1fa"
		stroke-width="7"
		stroke-linecap="round"
		opacity=".8"
	/>
	<path d="M8 48C8 30 19 19 40 19S72 30 72 48Q72 70 40 70Q8 70 8 48" />
	<ellipse cx="40" cy="55" rx="16" ry="12" fill="url(#{id}-cream)" />
	<path
		d="M16 52H22M58 52H64"
		stroke="#ff627a"
		stroke-width="5"
		stroke-linecap="round"
		opacity=".63"
	/>
	<g class="eyes">
		{#each [26, 54] as x (x)}
			<ellipse cx={x} cy="43" rx="6" ry="7.5" fill="url(#{id}-glass)" />
			<circle cx={x - 1.7} cy="40" r="2.3" fill="white" />
		{/each}
	</g>
	<path d="M34 50Q40 47 46 50Q45 55 40 55Q35 55 34 50" fill="#33243a" />
	<path
		d="M40 55Q37 61 33 57M40 55Q43 61 47 57"
		fill="none"
		stroke="#392238"
		stroke-width="2"
		stroke-linecap="round"
	/>
{:else if face.id === 'frog'}
	<circle cx="24" cy="30" r="17" /><circle cx="56" cy="30" r="17" />
	<path d="M8 48C8 30 19 19 40 19S72 30 72 48Q72 70 40 70Q8 70 8 48" />
	<ellipse cx="40" cy="60" rx="21" ry="9" fill="#e3ffa4" />
	<path
		d="M16 52H22M58 52H64"
		stroke="#ff627a"
		stroke-width="5"
		stroke-linecap="round"
		opacity=".63"
	/>
	<g class="eyes">
		{#each [26, 54] as x (x)}
			<circle cx={x} cy="33" r="11" fill="#f6fff1" />
			<ellipse cx={x} cy="33" rx="6" ry="7.5" fill="url(#{id}-glass)" />
			<circle cx={x - 1.7} cy="30" r="2.3" fill="white" />
		{/each}
	</g>
	<path
		d="M28 49Q40 61 52 49"
		stroke="#254240"
		fill="none"
		stroke-linecap="round"
		stroke-width="3"
	/>
{:else if face.id === 'panda'}
	<!-- Giant panda: glossy dark round ears + tilted dark eye patches -->
	{#each [17, 63] as x (x)}
		<circle cx={x} cy="22" r="13" fill="#252a38" />
		<circle cx={x} cy="21" r="6" fill="#3f4659" opacity=".55" />
	{/each}
	<path d="M8 47C8 29 20 18 40 18S72 29 72 47Q72 70 40 70Q8 70 8 47" />
	<ellipse cx="25" cy="43" rx="11.5" ry="9.5" transform="rotate(-18 25 43)" fill="#252a38" />
	<ellipse cx="55" cy="43" rx="11.5" ry="9.5" transform="rotate(18 55 43)" fill="#252a38" />
	<path
		d="M15 54H21M59 54H65"
		stroke="#ff7a92"
		stroke-width="4.5"
		stroke-linecap="round"
		opacity=".55"
	/>
	<g class="eyes">
		{#each [26, 54] as x (x)}
			<ellipse cx={x} cy="43" rx="4.6" ry="5.6" fill="#10121c" />
			<circle cx={x - 1.4} cy="40.8" r="2.1" fill="white" />
			<circle cx={x + 1.5} cy="45" r="1" fill="white" opacity=".7" />
		{/each}
	</g>
	<ellipse cx="40" cy="51.5" rx="5.5" ry="3.6" fill="#252a38" />
	<path
		d="M40 55Q37 60 33 57M40 55Q43 60 47 57"
		fill="none"
		stroke="#252a38"
		stroke-width="2.2"
		stroke-linecap="round"
	/>
{:else if face.id === 'shiba'}
	<!-- Shiba Inu: perked triangle ears, cream mask cheeks, iconic cream eyebrow dots -->
	<path d="M11 40L15 8Q22 6 33 23Z" />
	<path d="M69 40L65 8Q58 6 47 23Z" />
	<path d="M16 33L18 15L28 25ZM64 33L62 15L52 25Z" fill="#fff2db" />
	<path d="M9 47C9 29 20 19 40 19S71 29 71 47Q71 70 40 70Q9 70 9 47" />
	<path
		d="M10 47Q24 44 33 50Q40 43 47 50Q56 44 70 47Q69 70 40 70Q11 70 10 47"
		fill="url(#{id}-cream)"
	/>
	<ellipse cx="28" cy="34" rx="4" ry="2.4" fill="#fff8e8" />
	<ellipse cx="52" cy="34" rx="4" ry="2.4" fill="#fff8e8" />
	<path
		d="M16 53H22M58 53H64"
		stroke="#ff6f7d"
		stroke-width="4.5"
		stroke-linecap="round"
		opacity=".58"
	/>
	<g class="eyes">
		{#each [26, 54] as x (x)}
			<ellipse cx={x} cy="43" rx="5.2" ry="6.4" fill="url(#{id}-glass)" />
			<circle cx={x - 1.5} cy="40.5" r="2.1" fill="white" />
		{/each}
	</g>
	<path d="M35 49.5Q40 47 45 49.5Q44 54.5 40 54.5Q36 54.5 35 49.5" fill="#2c1d24" />
	<path
		d="M40 54.5Q36.5 60 32.5 56.5M40 54.5Q43.5 60 47.5 56.5"
		fill="none"
		stroke="#3b2226"
		stroke-width="2.1"
		stroke-linecap="round"
	/>
{:else if face.id === 'koala'}
	<!-- Koala: big fluffy round ears tucked safely inside the 80x80 frame & signature dark oval nose -->
	{#each [18, 62] as x (x)}
		<circle cx={x} cy="32" r="13.5" />
		<circle cx={x === 18 ? 19 : 61} cy="33" r="8.5" fill="#eef3fa" opacity=".9" />
	{/each}
	<path d="M16 47C16 30 25 21 40 21S64 30 64 47Q64 68 40 68Q16 68 16 47" />
	<ellipse cx="40" cy="59.5" rx="16.5" ry="7.5" fill="#e8eef7" opacity=".62" />
	<path
		d="M21 52H25.5M54.5 52H59"
		stroke="#ff7a92"
		stroke-width="4.2"
		stroke-linecap="round"
		opacity=".55"
	/>
	<g class="eyes">
		{#each [27.5, 52.5] as x (x)}
			<ellipse cx={x} cy="43.5" rx="4.9" ry="5.9" fill="url(#{id}-glass)" />
			<circle cx={x - 1.4} cy="41.4" r="1.9" fill="white" />
		{/each}
	</g>
	<rect x="35" y="42.5" width="10" height="14" rx="5" fill="#2a3140" />
	<ellipse cx="38.4" cy="46.2" rx="1.6" ry="2.7" fill="#6b7790" opacity=".55" />
	<path
		d="M35.5 59.5Q40 62.8 44.5 59.5"
		fill="none"
		stroke="#2a3140"
		stroke-width="2.1"
		stroke-linecap="round"
	/>
{:else if face.id === 'tiger'}
	<!-- Tiger: rounded ears, bold dark forehead/cheek stripes & plush cream snout -->
	{#each [18, 62] as x (x)}
		<circle cx={x} cy="23" r="12" />
		<circle cx={x} cy="23" r="6.5" fill="#2c1f24" />
		<circle cx={x} cy="24.5" r="4" fill="#ffe1c4" />
	{/each}
	<path d="M8 48C8 30 19 19 40 19S72 30 72 48Q72 70 40 70Q8 70 8 48" />
	<path d="M12 52Q25 47 40 49Q55 47 68 52Q65 70 40 70Q15 70 12 52" fill="url(#{id}-cream)" />
	<path
		d="M33 21L35.5 29M40 20V31M47 21L44.5 29M10 38L19 41M9 45L17 46M70 38L61 41M71 45L63 46"
		fill="none"
		stroke="#361c14"
		stroke-width="3.6"
		stroke-linecap="round"
	/>
	<g class="eyes">
		{#each [26, 54] as x (x)}
			<ellipse cx={x} cy="43" rx="5.8" ry="7" fill="url(#{id}-glass)" />
			<circle cx={x - 1.6} cy="40.3" r="2.2" fill="white" />
		{/each}
	</g>
	<path d="M34 50Q40 47.5 46 50Q44.5 55.5 40 55.5Q35.5 55.5 34 50" fill="#d44d5c" />
	<path
		d="M40 55.5Q36.5 61 32 57.5M40 55.5Q43.5 61 48 57.5"
		fill="none"
		stroke="#361c14"
		stroke-width="2.2"
		stroke-linecap="round"
	/>
{:else if face.id === 'wolf'}
	<!-- Wolf/Husky: tall pointed ears, sleek silver-white mask & cool icy eyes -->
	<path d="M12 42L14 6Q23 6 35 24Z" />
	<path d="M68 42L66 6Q57 6 45 24Z" />
	<path d="M17 34L18 14L29 25ZM63 34L62 14L51 25Z" fill="#dce9f7" />
	<path d="M9 47C9 29 20 19 40 19S71 29 71 47Q71 70 40 70Q9 70 9 47" />
	<path
		d="M13 47Q18 33 29 35Q36 37 40 44Q44 37 51 35Q62 33 67 47Q65 70 40 70Q15 70 13 47"
		fill="#edf4fc"
	/>
	<path d="M35 20L40 33L45 20" fill="#dce9f7" opacity=".75" />
	<g class="eyes">
		{#each [26, 54] as x (x)}
			<ellipse cx={x} cy="43" rx="5.5" ry="6.8" fill="url(#{id}-glass)" />
			<ellipse cx={x} cy="44" rx="3.4" ry="4.2" fill="#7fd8ff" opacity=".8" />
			<circle cx={x - 1.5} cy="40.5" r="2.1" fill="white" />
		{/each}
	</g>
	<path d="M35 50.5Q40 48 45 50.5Q44 55 40 55Q36 55 35 50.5" fill="#232c3d" />
	<path
		d="M40 55Q37 60.5 33 57.5M40 55Q43 60.5 47 57.5"
		fill="none"
		stroke="#232c3d"
		stroke-width="2"
		stroke-linecap="round"
	/>
{:else if face.id === 'deer'}
	<!-- Fawn/Deer: warm antlers, leafy ears, cream forehead spots & sweet muzzle -->
	<path
		d="M27 23C25 14 21 10 17 7M24 15L29 11M53 23C55 14 59 10 63 7M56 15L51 11"
		fill="none"
		stroke="#7d4a2b"
		stroke-width="4"
		stroke-linecap="round"
	/>
	<path d="M18 33Q4 25 8 38Q12 45 21 40Z" />
	<path d="M62 33Q76 25 72 38Q68 45 59 40Z" />
	<path d="M12 48C12 31 22 21 40 21S68 31 68 48Q68 70 40 70Q12 70 12 48" />
	<circle cx="31" cy="29" r="2.3" fill="#fff2dc" opacity=".85" />
	<circle cx="40" cy="26.5" r="2.8" fill="#fff2dc" opacity=".85" />
	<circle cx="49" cy="29" r="2.3" fill="#fff2dc" opacity=".85" />
	<ellipse cx="40" cy="57" rx="15" ry="10.5" fill="url(#{id}-cream)" />
	<path
		d="M19 52H24M56 52H61"
		stroke="#ff7a8a"
		stroke-width="4.5"
		stroke-linecap="round"
		opacity=".55"
	/>
	<g class="eyes">
		{#each [27, 53] as x (x)}
			<ellipse cx={x} cy="44" rx="5.5" ry="7" fill="url(#{id}-glass)" />
			<circle cx={x - 1.6} cy="41.2" r="2.2" fill="white" />
		{/each}
	</g>
	<ellipse cx="40" cy="51.5" rx="4.8" ry="3.3" fill="#3a231c" />
	<path
		d="M35.5 58Q40 62 44.5 58"
		fill="none"
		stroke="#3a231c"
		stroke-width="2"
		stroke-linecap="round"
	/>
{:else if face.id === 'otter'}
	<!-- River Otter: tiny side ears, soft plush cream cheeks & neat whiskers -->
	<circle cx="14" cy="37" r="8" /><circle cx="66" cy="37" r="8" />
	<path d="M11 47C11 29 22 20 40 20S69 29 69 47Q69 70 40 70Q11 70 11 47" />
	<path
		d="M14 48C14 35 24 28 40 28S66 35 66 48Q66 69 40 69Q14 69 14 48"
		fill="url(#{id}-cream)"
		opacity=".92"
	/>
	<circle cx="33" cy="55" r="8.5" fill="#fff7ec" />
	<circle cx="47" cy="55" r="8.5" fill="#fff7ec" />
	<path
		d="M19 54L10 53M19 58L11 60M61 54L70 53M61 58L69 60"
		stroke="#7d533d"
		stroke-width="2"
		stroke-linecap="round"
		opacity=".65"
	/>
	<g class="eyes">
		{#each [27, 53] as x (x)}
			<ellipse cx={x} cy="42" rx="5.2" ry="6.2" fill="url(#{id}-glass)" />
			<circle cx={x - 1.5} cy="39.8" r="2" fill="white" />
		{/each}
	</g>
	<path d="M34 49.5Q40 46.5 46 49.5Q45 55 40 55Q35 55 34 49.5" fill="#3b241c" />
	<path
		d="M36 59Q40 62 44 59"
		fill="none"
		stroke="#3b241c"
		stroke-width="2"
		stroke-linecap="round"
	/>
{:else if face.id === 'dragon'}
	<!-- Baby Dragon: golden curved horns, crest spikes, playful snout & bright eyes -->
	<path d="M24 26Q17 11 26 8Q29 14 31 23Z" fill="#ffd466" />
	<path d="M56 26Q63 11 54 8Q51 14 49 23Z" fill="#ffd466" />
	<path d="M37 21L40 12L43 21Z" fill="#ffb84d" />
	<path d="M11 40Q4 35 7 44Q10 49 16 46Z" />
	<path d="M69 40Q76 35 73 44Q70 49 64 46Z" />
	<path d="M10 48C10 30 21 20 40 20S70 30 70 48Q70 70 40 70Q10 70 10 48" />
	<ellipse cx="40" cy="59" rx="20" ry="10" fill="#d9ffd6" />
	<path
		d="M20 53H25M55 53H60"
		stroke="#ff7a8a"
		stroke-width="4"
		stroke-linecap="round"
		opacity=".5"
	/>
	<g class="eyes">
		{#each [26, 54] as x (x)}
			<ellipse cx={x} cy="42" rx="6" ry="7.2" fill="#172b28" />
			<ellipse cx={x} cy="43" rx="3.4" ry="4.4" fill="#ffe169" />
			<ellipse cx={x} cy="43" rx="1.6" ry="3.4" fill="#172b28" />
			<circle cx={x - 1.8} cy="39.5" r="2.1" fill="white" />
		{/each}
	</g>
	<circle cx="35" cy="51.5" r="1.6" fill="#0d593e" />
	<circle cx="45" cy="51.5" r="1.6" fill="#0d593e" />
	<path
		d="M32 58Q40 63 48 58"
		fill="none"
		stroke="#0d593e"
		stroke-width="2.4"
		stroke-linecap="round"
	/>
{:else if face.id === 'unicorn'}
	<!-- Unicorn: pearlescent pony silhouette, flowing pastel mane, sculpted spiral horn & soft muzzle -->
	<!-- Side mane tuft behind ears -->
	<path d="M51 22Q67 21 69 38Q65 48 58 46Q62 34 51 28Z" fill="#b48cff" />
	<path d="M54 27Q64 28 65 39Q61 42 57 38Z" fill="#8be8ff" opacity=".75" />
	<!-- Graceful pointed pony ears -->
	<path d="M16 38Q13 18 22 14Q28 19 32 28Z" />
	<path d="M64 38Q67 18 58 14Q52 19 48 28Z" />
	<path d="M19 32Q18 21 22.5 18.5Q26 22 28 28ZM61 32Q62 21 57.5 18.5Q54 22 52 28Z" fill="#ffc4e2" />
	<!-- Golden spiral horn -->
	<path d="M35.5 25L40 4.5L44.5 25Q40 27 35.5 25Z" fill="#ffcf54" />
	<path
		d="M36.5 21L43.5 18.5M37.5 15.5L42.6 13.5M38.6 10.5L41.5 9.3"
		stroke="#e58c17"
		stroke-width="1.7"
		stroke-linecap="round"
	/>
	<path
		d="M38.5 7.5L40 6L41 19"
		fill="none"
		stroke="#fff7cc"
		stroke-width="1.2"
		stroke-linecap="round"
		opacity=".8"
	/>
	<!-- Tapered pony head (wider cheeks, gentle pony muzzle) -->
	<path d="M14 45C14 29 24 22 40 22S66 29 66 45C66 56 59 69 40 69S14 56 14 45Z" />
	<!-- Soft blush pony snout blended cleanly at the lower jaw -->
	<path d="M23 55Q40 50 57 55Q55 68 40 69Q25 68 23 55Z" fill="#ffeaf5" />
	<!-- Flowing layered pastel forelock across the forehead -->
	<path d="M21 31Q29 19 43 22Q54 21 60 32Q51 28 44 33Q36 27 28 34Q24 34 21 31Z" fill="#ff8ec7" />
	<path d="M34 23Q44 21 53 28Q46 27 41 31Q37 26 34 23Z" fill="#b48cff" opacity=".85" />
	<path
		d="M25 29Q32 23 39 26"
		fill="none"
		stroke="#ffd8ee"
		stroke-width="2"
		stroke-linecap="round"
	/>
	<!-- Rosy cheeks -->
	<ellipse cx="21.5" cy="51" rx="4" ry="2.2" fill="#ff7ab8" opacity=".52" />
	<ellipse cx="58.5" cy="51" rx="4" ry="2.2" fill="#ff7ab8" opacity=".52" />
	<!-- Dreamy sparkling eyes with delicate lashes -->
	<g class="eyes">
		{#each [27, 53] as x (x)}
			<path
				d={x < 40 ? 'M21 40Q23 37 26 38' : 'M59 40Q57 37 54 38'}
				fill="none"
				stroke="#5b3478"
				stroke-width="1.8"
				stroke-linecap="round"
			/>
			<ellipse cx={x} cy="43.5" rx="5.2" ry="6.4" fill="url(#{id}-glass)" />
			<circle cx={x - 1.6} cy="41.2" r="2.1" fill="white" />
			<circle cx={x + 1.5} cy="45.8" r="1.1" fill="#ffd6f5" />
		{/each}
	</g>
	<!-- Cute pony nostrils & sweet smile -->
	<ellipse cx="34.5" cy="56.5" rx="1.6" ry="2.3" transform="rotate(-24 34.5 56.5)" fill="#c985b3" />
	<ellipse cx="45.5" cy="56.5" rx="1.6" ry="2.3" transform="rotate(24 45.5 56.5)" fill="#c985b3" />
	<path
		d="M36 62Q40 65.2 44 62"
		fill="none"
		stroke="#7d4a8f"
		stroke-width="2"
		stroke-linecap="round"
	/>
	<!-- Tiny star glint by horn -->
	<path d="M51 9Q51.5 11.5 54 12Q51.5 12.5 51 15Q50.5 12.5 48 12Q50.5 11.5 51 9Z" fill="#fff4a8" />
{:else}
	<!-- Toadstool/Mushroom: big spotted crimson cap with cozy cream stem face -->
	<path d="M22 46H58V58Q58 70 40 70Q22 70 22 58Z" fill="url(#{id}-cream)" />
	<path d="M7 46C7 22 21 12 40 12S73 22 73 46Q56 50 40 50Q24 50 7 46Z" />
	<circle cx="23" cy="31" r="6.5" fill="#fff7f0" opacity=".92" />
	<circle cx="43" cy="22" r="5.5" fill="#fff7f0" opacity=".92" />
	<circle cx="59" cy="33" r="6" fill="#fff7f0" opacity=".92" />
	<circle cx="34" cy="38" r="3.5" fill="#fff7f0" opacity=".88" />
	<path
		d="M25 58H29M51 58H55"
		stroke="#ff7a8a"
		stroke-width="4"
		stroke-linecap="round"
		opacity=".55"
	/>
	<g class="eyes">
		{#each [32, 48] as x (x)}
			<ellipse cx={x} cy="54" rx="3.4" ry="4.4" fill="url(#{id}-glass)" />
			<circle cx={x - 1} cy="52.4" r="1.3" fill="white" />
		{/each}
	</g>
	<path
		d="M36.5 60.5Q40 63.5 43.5 60.5"
		fill="none"
		stroke="#52332c"
		stroke-width="2"
		stroke-linecap="round"
	/>
{/if}
