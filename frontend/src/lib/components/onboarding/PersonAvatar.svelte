<script lang="ts">
	import { avatarFor } from '#lib/onboarding/avatar.js';

	let { name }: { name: string } = $props();
	const orb = $derived(avatarFor(name));
</script>

<span
	aria-hidden="true"
	class="orb relative inline-grid size-8 shrink-0 place-items-center overflow-hidden rounded-full"
	style:--light={orb.light}
	style:--mid={orb.mid}
	style:--shade={orb.shade}
	style:--phase={`-${orb.phase}s`}
>
	<span class="eyes"></span>
</span>

<style>
	.orb {
		background: var(--mid);
		box-shadow: 0 1px 3px #0002;
		isolation: isolate;
	}
	.orb::before,
	.orb::after {
		content: '';
		position: absolute;
		z-index: -1;
		inset: 0;
	}
	.orb::before {
		inset: -22%;
		background:
			radial-gradient(ellipse at 28% 27%, var(--light) 10%, transparent 55%),
			radial-gradient(ellipse at 77% 64%, var(--shade) 3%, transparent 57%),
			radial-gradient(ellipse at 36% 92%, var(--light), transparent 44%);
	}
	.orb::after {
		border-radius: inherit;
		background: radial-gradient(ellipse at 42% 24%, #fff7, transparent 58%);
		box-shadow:
			inset 0 1px 1px #fffa,
			inset 0 -2px 3px #24155226,
			inset 0 0 0 1px #ffffff40;
	}
	.eyes {
		width: 3px;
		height: 7px;
		border-radius: 4px;
		color: #141729;
		box-shadow:
			-4px 0,
			4px 0;
	}
	@media (prefers-reduced-motion: no-preference) {
		.orb::before {
			animation: swirl 11s linear var(--phase) infinite;
		}
		.eyes {
			animation: look 7s ease-in-out var(--phase) infinite;
		}
		.orb {
			transition: transform 220ms ease;
		}
		.orb:hover {
			transform: translateY(-2px) rotate(6deg);
		}
		@keyframes swirl {
			to {
				transform: rotate(1turn);
			}
		}
		@keyframes look {
			0%,
			34%,
			38%,
			100% {
				transform: translate(0, 0);
			}
			36% {
				transform: scaleY(0.1);
			}
			58%,
			72% {
				transform: translate(2px, -1px);
			}
		}
	}
</style>
