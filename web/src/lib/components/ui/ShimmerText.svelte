<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const shimmerText = tv({
		// the sweep is sized by the text rather than by the column
		base: "inline-block w-fit",
		variants: {
			color: {
				inherit: "",
				default: "text-foreground-default",
				muted: "text-foreground-muted",
				subtle: "text-foreground-subtle",
				success: "text-foreground-success",
				danger: "text-foreground-danger",
				warning: "text-foreground-warning",
				info: "text-foreground-info"
			}
		},
		defaultVariants: {
			color: "inherit"
		}
	});

	export type ShimmerTextVariants = VariantProps<typeof shimmerText>;
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { HTMLAttributes } from "svelte/elements";

	// text whose own color is swept by a lighter highlight in light mode, or a darker highlight
	// in dark mode. it suits pending states such as "cloning", "running", or "waiting for a
	// runner". this component started as a port of spelte.dev/docs/shimmer-text, with the
	// JavaScript animation replaced by plain CSS and the palette replaced by our semantic tokens.
	interface Props extends Omit<HTMLAttributes<HTMLSpanElement>, "class" | "children"> {
		color?: ShimmerTextVariants["color"];
		/** seconds for one full cycle. the sweep takes half of it, then the text rests */
		duration?: number;
		/** seconds to wait before the first sweep, so several lines can start one after another */
		delay?: number;
		class?: string;
		children: Snippet;
	}

	let {
		color = "inherit",
		duration = 3,
		delay = 0,
		class: className,
		children,
		...rest
	}: Props = $props();

	const classes = $derived(shimmerText({ color, class: className }));
</script>

<span
	class="shimmer {classes}"
	style:--shimmer-duration="{duration}s"
	style:--shimmer-delay="{delay}s"
	{...rest}
>
	{@render children()}
</span>

<style>
	@keyframes shimmer {
		from {
			background-position-x: -100%;
		}
		50%,
		to {
			background-position-x: 250%;
		}
	}

	.shimmer {
		/* the highlight color mixes toward the page color. this lightens it in light mode and
		   darkens it in dark mode, so no dark: override is needed. override the custom property
		   when the text sits on a non-default surface. */
		--shimmer-highlight: color-mix(in srgb, currentColor 40%, var(--color-background-default));

		background-color: currentColor;
		background-image: linear-gradient(
			to right,
			currentColor 0%,
			var(--shimmer-highlight) 40%,
			var(--shimmer-highlight) 60%,
			currentColor 100%
		);
		background-repeat: no-repeat;
		background-size: 50% 200%;
		background-position-x: -100%;
		background-clip: text;
		-webkit-text-fill-color: transparent;

		animation: shimmer var(--shimmer-duration) linear var(--shimmer-delay) infinite;
	}

	/* with the animation off, the background stays at its start position on the left. the
	   gradient never shows, so the flat background-color paints the text in its own color */
	@media (prefers-reduced-motion: reduce) {
		.shimmer {
			animation: none;
		}
	}
</style>
