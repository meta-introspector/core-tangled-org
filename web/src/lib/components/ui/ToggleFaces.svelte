<script lang="ts">
	import type { Snippet } from "svelte";
	import { buttonIcon, type ButtonIconVariants } from "$lib/components/ui/Button.svelte";
	import { CROSSFADE_DURATION, CROSSFADE_EASING } from "$lib/motion/spring";

	interface Props {
		on: boolean;
		failed?: boolean;
		size?: ButtonIconVariants["size"];
		offLabel: string;
		onLabel: string;
		labelClass?: string;
		off: Snippet<[string]>;
		onIcon: Snippet<[string]>;
		err: Snippet<[string]>;
	}

	let {
		on,
		failed = false,
		size = "small",
		offLabel,
		onLabel,
		labelClass,
		off,
		onIcon,
		err
	}: Props = $props();

	const icon = $derived(buttonIcon({ size }));
	const face = $derived(failed ? "err" : on ? "on" : "off");
</script>

<span class="contents" style="--swap: {CROSSFADE_DURATION}ms; --swap-ease: {CROSSFADE_EASING}">
	<span class={["faces grid", icon]} data-face={face} aria-hidden="true">
		{@render off(`face off ${icon}`)}
		{@render onIcon(`face on ${icon}`)}
		{@render err(`face err ${icon}`)}
	</span>
	<span class={["labels", labelClass]} data-on={on} aria-hidden="true">
		<span class="label off">{offLabel}</span>
		<span class="label on">{onLabel}</span>
	</span>
	<span class="sr-only">{on ? onLabel : offLabel}</span>
</span>

<style>
	.faces :global(.face) {
		grid-column: 1;
		grid-row: 1;
		opacity: 0;
		scale: 0.25;
		filter: blur(4px);
		transition:
			opacity var(--swap) var(--swap-ease),
			scale var(--swap) var(--swap-ease),
			filter var(--swap) var(--swap-ease);
	}

	.faces[data-face="off"] :global(.off),
	.faces[data-face="on"] :global(.on),
	.faces[data-face="err"] :global(.err) {
		opacity: 1;
		scale: 1;
		filter: blur(0);
	}

	.labels {
		display: grid;
	}

	.label {
		grid-area: 1 / 1;
		white-space: nowrap;
		opacity: 0;
		filter: blur(1px);
		transition:
			opacity var(--swap) var(--swap-ease),
			filter var(--swap) var(--swap-ease);
	}

	.labels[data-on="false"] .off,
	.labels[data-on="true"] .on {
		opacity: 1;
		filter: blur(0);
	}

	@media (prefers-reduced-motion: reduce) {
		.faces :global(.face),
		.label {
			scale: 1;
			filter: none;
		}
	}
</style>
