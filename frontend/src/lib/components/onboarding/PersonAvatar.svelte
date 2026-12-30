<script lang="ts">
	import { avatarFor } from '#lib/onboarding/avatar.js';

	let {
		name,
		avatar,
		photo,
		size = 36
	}: { name: string; avatar?: string; photo?: string; size?: number } = $props();
	const face = $derived(avatarFor(name, avatar));
	const id = $props.id();
	const bot = $derived(face.id === 'bot');
	const frog = $derived(face.id === 'frog');
</script>

{#if photo}
	<img alt="" src={photo} width={size} height={size} class="shrink-0 rounded-full object-cover" />
{:else}
	<svg
		aria-hidden="true"
		width={size}
		height={size}
		viewBox="0 0 80 80"
		class="portrait shrink-0"
		style:--phase={`-${face.phase}s`}
	>
		<defs>
			<radialGradient {id} cx=".38" cy=".22" r=".8">
				<stop stop-color={face.light} />
				<stop offset=".72" stop-color={face.dark} />
				<stop offset="1" stop-color={face.shade} />
			</radialGradient>
			<linearGradient id="{id}-cream" x2=".2" y2="1">
				<stop stop-color="#fffef3" /><stop offset="1" stop-color="#ffdbbd" />
			</linearGradient>
			<linearGradient id="{id}-glass" x2=".4" y2="1">
				<stop stop-color="#48548e" /><stop offset=".55" stop-color="#232041" /><stop
					offset="1"
					stop-color="#101124"
				/>
			</linearGradient>
		</defs>
		<circle cx="40" cy="40" r="39" fill={face.dark} opacity=".19" />
		<ellipse cx="40" cy="69" rx="25" ry="5" fill={face.shade} opacity=".3" />
		<g class="head" fill="url(#{id})">
			{#if face.id === 'bunny'}
				<path d="M24 37C-8 3 28-16 34 31L45 30C56-15 86 9 56 38Z" />
				<path
					d="M17 12L27 29M62 12L53 29"
					fill="none"
					stroke="#fef1fa"
					stroke-width="7"
					stroke-linecap="round"
					opacity=".8"
				/>
			{:else if face.id === 'bear'}
				{#each [18, 62] as x (x)}
					<circle cx={x} cy="24" r="14" />
					<circle cx={x} cy="24" r="8" fill={face.shade} />
					<circle cx={x} cy="26" r="6" fill={face.light} />
				{/each}
			{:else if bot}
				<path
					d="M40 26V13M7 42V51M73 42V51"
					stroke={face.shade}
					stroke-width="9"
					stroke-linecap="round"
				/>
				<circle cx="40" cy="12" r="8" /><circle cx="38" cy="10" r="3" fill="#fff" />
			{:else if frog}
				<circle cx="24" cy="30" r="17" /><circle cx="56" cy="30" r="17" />
			{:else}
				<path d="M10 44Q4 -2 17 8L40 26L63 8Q76 -2 70 44Z" />
				<path d="M15 16L17 35L30 27ZM65 16L63 35L50 27Z" fill={face.shade} />
				<path d="M17 21L19 34L27 28ZM63 21L61 34L53 28Z" fill="#ffc4b7" />
			{/if}
			{#if bot}
				<rect x="7" y="20" width="66" height="49" rx="19" />
				<rect
					x="13"
					y="27"
					width="54"
					height="34"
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
			{:else}
				<path d="M8 48C8 30 19 19 40 19S72 30 72 48Q72 70 40 70Q8 70 8 48" />
				{#if face.id === 'fox'}
					<path d="M6 43Q23 42 40 55Q57 42 74 43Q68 68 40 70Q12 68 6 43" fill="url(#{id}-cream)" />
					<path d="M32 20L40 33L48 20Q40 18 32 20" fill="#ffe6b4" />
				{:else if face.id === 'cat'}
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
				{:else if frog}
					<ellipse cx="40" cy="60" rx="21" ry="9" fill="#e3ffa4" />
				{:else}
					<ellipse cx="40" cy="55" rx="16" ry="12" fill="url(#{id}-cream)" />
				{/if}
				<path
					d="M16 52H22M58 52H64"
					stroke="#ff627a"
					stroke-width="5"
					stroke-linecap="round"
					opacity=".63"
				/>
			{/if}
			<g class="eyes">
				{#each [26, 54] as x (x)}
					{#if frog}<circle cx={x} cy="33" r="11" fill="#f6fff1" />{/if}
					<ellipse
						cx={x}
						cy={frog ? 33 : 43}
						rx={bot ? 4.5 : 6}
						ry="7.5"
						fill={bot ? '#7efaff' : 'url(#' + id + '-glass)'}
					/>
					<circle cx={x - 1.7} cy={frog ? 30 : 40} r="2.3" fill="white" />
				{/each}
			</g>
			{#if !bot && !frog}
				<path d="M34 50Q40 47 46 50Q45 55 40 55Q35 55 34 50" fill="#33243a" />
				<path
					d="M40 55Q37 61 33 57M40 55Q43 61 47 57"
					fill="none"
					stroke="#392238"
					stroke-width="2"
					stroke-linecap="round"
				/>
			{:else}
				<path
					d={frog ? 'M28 49Q40 61 52 49' : 'M36 50Q40 55 44 50'}
					stroke={bot ? '#7efaff' : '#254240'}
					fill="none"
					stroke-linecap="round"
					stroke-width="3"
				/>
			{/if}
		</g>
	</svg>
{/if}

<style>
	:global(form:has(input[type='password']:focus)) .eyes {
		transform-box: fill-box;
		transform-origin: center;
		animation: none;
		transform: scaleY(0.14);
	}

	@media (prefers-reduced-motion: no-preference) {
		.head,
		.eyes {
			transform-box: fill-box;
			transform-origin: center;
		}
		.eyes {
			animation: blink 5.8s ease-in-out var(--phase) infinite;
		}
		.head {
			animation: nod 8s ease-in-out var(--phase) infinite;
		}
		@keyframes blink {
			0%,
			32%,
			36%,
			100% {
				transform: scaleY(1);
			}
			34% {
				transform: scaleY(0.08);
			}
			60%,
			75% {
				transform: translateX(2px);
			}
		}
		@keyframes nod {
			0%,
			38%,
			100% {
				transform: translateY(0);
			}
			20%,
			65% {
				transform: translateY(-1.6px) rotate(5deg);
			}
		}
	}
</style>
