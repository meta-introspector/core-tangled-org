<script lang="ts">
	import Check from "$icon/check";
	import { DRAW_DURATION, DRAW_EASING } from "#lib/motion/spring.ts";

	let { shown, class: className }: { shown: boolean; class?: string } = $props();
</script>

<span class={className} aria-hidden="true">
	<span
		class="glyph"
		class:shown
		style:--draw-duration={DRAW_DURATION + "ms"}
		style:--draw-ease={DRAW_EASING}
	>
		<Check class="size-full" />
	</span>
</span>

<style>
	.glyph {
		display: block;
		width: 100%;
		height: 100%;
		clip-path: inset(0 100% 0 0);
		transition: clip-path var(--draw-duration) var(--draw-ease);
	}

	.glyph.shown {
		clip-path: inset(0);
	}

	@media (prefers-reduced-motion: reduce) {
		.glyph {
			transition: none;
		}
	}
</style>
