<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const colorBall = tv({
		base: "shrink-0 rounded-full",
		variants: {
			size: {
				small: "size-2",
				regular: "size-4",
				large: "size-8"
			}
		},
		// the language dot is the frequent case, so the smallest size is the default here
		defaultVariants: {
			size: "small"
		}
	});

	export type ColorBallVariants = VariantProps<typeof colorBall>;
</script>

<script lang="ts">
	interface Props {
		/** any CSS color, for example a language color or a label's hex value */
		color: string;
		size?: ColorBallVariants["size"];
		class?: string;
	}

	let { color, size = "small", class: className }: Props = $props();

	const classes = $derived(colorBall({ size, class: className }));
	const sphere = $derived(
		`radial-gradient(circle at 35% 35%, color-mix(in srgb, ${color} 70%, white), ${color} 30%, color-mix(in srgb, ${color} 85%, black))`
	);
</script>

<div class={classes} style:background={sphere}></div>
