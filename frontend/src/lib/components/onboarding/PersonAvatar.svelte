<script lang="ts">
	import { avatarFor } from '#lib/onboarding/avatar.js';

	let { name, avatar, size = 36 }: { name: string; avatar?: string; size?: number } = $props();
	const face = $derived(avatarFor(name, avatar));
	const gradient = $props.id();
</script>

<svg
	aria-hidden="true"
	width={size}
	height={size}
	viewBox="0 0 64 64"
	class="portrait shrink-0"
	style:--phase={`-${face.phase}s`}
>
	<defs>
		<linearGradient id={gradient} x2=".25" y2="1">
			<stop stop-color={face.light} />
			<stop offset="1" stop-color={face.dark} />
		</linearGradient>
	</defs>
	<circle cx="32" cy="32" r="31" fill={face.dark} fill-opacity=".16" />
	<g class="head" fill="url(#{gradient})">
		{#if face.id === 'bunny'}
			<path d="M18 34C.5 -4 24 -6 29 28L35 28C37 -6 63 -2 46 34Z" />
			<path
				d="M18 12L23 26M46 12L41 26"
				stroke="#fff"
				stroke-opacity=".6"
				stroke-width="4"
				stroke-linecap="round"
			/>
		{:else if face.id === 'cat' || face.id === 'fox'}
			<path d="M9 34L10 12Q10 6 15 9L31 20L49 9Q54 6 54 12L55 34Z" />
			<path d="M14 15L15 28L25 22ZM50 15L49 28L39 22Z" fill="#fff" opacity=".5" />
		{:else if face.id === 'bot'}
			<path
				d="M32 9V24M7 33V42M57 33V42"
				stroke={face.dark}
				stroke-width="6"
				stroke-linecap="round"
			/>
			<circle cx="32" cy="10" r="6" />
		{:else if face.id === 'bear'}
			<circle cx="15" cy="20" r="11" /><circle cx="49" cy="20" r="11" />
			<circle cx="15" cy="20" r="6" fill={face.dark} /><circle
				cx="49"
				cy="20"
				r="6"
				fill={face.dark}
			/>
		{:else}
			<circle cx="19" cy="22" r="12" /><circle cx="45" cy="22" r="12" />
		{/if}
		<rect
			x="7"
			y={face.id === 'bunny' ? 23 : 18}
			width="50"
			height={face.id === 'bunny' ? 34 : 39}
			rx={face.id === 'bot' ? 13 : 19}
		/>
		{#if face.id === 'fox'}
			<path d="M8 38Q21 34 32 46Q43 34 56 38Q56 56 32 57Q8 56 8 38Z" fill="#fff3df" />
		{:else if face.id === 'bot'}
			<rect x="13" y="25" width="38" height="24" rx="9" fill="#182541" />
		{:else if face.id === 'bear'}
			<ellipse cx="32" cy="44" rx="11" ry="9" fill="#fff0d7" />
		{:else if face.id === 'cat'}
			<path
				d="M26 19L27 24M32 19V26M38 19L37 24"
				stroke={face.dark}
				stroke-width="3"
				stroke-linecap="round"
			/>
		{/if}
		<g class="eyes" fill={face.id === 'bot' ? '#98ecff' : '#201d33'}>
			<rect x="19" y="31" width="6" height="9" rx="3" />
			<rect x="39" y="31" width="6" height="9" rx="3" />
		</g>
		{#if face.id !== 'bot'}
			<path
				d="M15 41H19M45 41H49"
				stroke="#ec5581"
				stroke-opacity=".55"
				stroke-width="3.5"
				stroke-linecap="round"
			/>
			{#if face.id === 'fox' || face.id === 'bear'}
				<path d="M28 41Q32 39 36 41Q36 45 32 46Q28 45 28 41" fill="#282034" />
			{:else}
				<path
					d="M28 42Q32 47 36 42"
					fill="none"
					stroke="#201d33"
					stroke-width="2.6"
					stroke-linecap="round"
				/>
			{/if}
		{/if}
	</g>
</svg>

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
		.portrait {
			transition: transform 0.22s ease;
		}
		.portrait:hover {
			transform: translateY(-2px) rotate(-7deg);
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
