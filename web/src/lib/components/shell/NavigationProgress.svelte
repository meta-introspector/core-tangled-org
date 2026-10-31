<script lang="ts">
	import { navigating } from "$app/state";

	const DELAY_MS = 150;

	let visible = $state(false);

	$effect(() => {
		if (!navigating.to) {
			visible = false;
			return;
		}
		const timer = setTimeout(() => (visible = true), DELAY_MS);
		return () => clearTimeout(timer);
	});
</script>

{#if visible}
	<div
		role="progressbar"
		aria-label="Loading page"
		class="pointer-events-none fixed inset-x-0 top-0 z-50 h-0.5 overflow-hidden"
	>
		<div class="slider h-full w-1/3 bg-background-info-emphasis"></div>
	</div>
{/if}

<style>
	.slider {
		animation: slide 1s ease-in-out infinite;
	}

	@keyframes slide {
		from {
			transform: translateX(-100%);
		}
		to {
			transform: translateX(300%);
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.slider {
			width: 100%;
			animation: none;
		}
	}
</style>
