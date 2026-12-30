<script module lang="ts">
	let nextAvatarId = 0;
	const createAvatarId = () => `av-${++nextAvatarId}`;
</script>

<script lang="ts">
	import { avatarFor } from '#lib/onboarding/avatar.js';
	import AvatarCritters from './AvatarCritters.svelte';
	import AvatarWorlds from './AvatarWorlds.svelte';

	let {
		name,
		avatar,
		photo,
		size = 36
	}: { name: string; avatar?: string; photo?: string; size?: number } = $props();
	const face = $derived(avatarFor(name, avatar));
	const id = createAvatarId();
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
			{#if face.family === 'critters'}
				<AvatarCritters {face} {id} />
			{:else}
				<AvatarWorlds {face} {id} />
			{/if}
		</g>
	</svg>
{/if}

<style>
	:global(form:has(input[type='password']:focus)) .portrait :global(.eyes),
	:global([data-avatar-peek='true']) .portrait :global(.eyes) {
		transform-box: fill-box;
		transform-origin: center;
		animation: none;
		transform: scaleY(0.14);
	}

	@media (prefers-reduced-motion: no-preference) {
		.portrait :global(.head),
		.portrait :global(.eyes) {
			transform-box: fill-box;
			transform-origin: center;
		}
		.portrait :global(.eyes) {
			animation: blink 5.8s ease-in-out var(--phase) infinite;
		}
		.portrait :global(.head) {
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
