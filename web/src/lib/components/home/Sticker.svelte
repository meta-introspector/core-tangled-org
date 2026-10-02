<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const sticker = tv({
		base: "relative z-0 inline-flex rotate-(--sticker-tilt) items-center justify-center border-4 border-background-canvas bg-linear-to-b bg-clip-padding px-md py-1 text-2xl font-bold whitespace-nowrap transition-[rotate,scale] duration-500 ease-spring hover:z-20 hover:scale-110 hover:rotate-0 motion-reduce:transition-none md:text-4xl",
		variants: {
			tone: {
				deep: [
					"from-inverse-border to-inverse-shadow-inner text-inverse-foreground dark:from-inverse-background",
					"shadow-[inset_0_-2px_0_0_var(--color-alpha-dark-25),inset_0_1px_0_0_var(--color-alpha-light-20)] dark:shadow-[inset_0_-2px_0_0_var(--color-alpha-light-25),inset_0_1px_0_0_var(--color-alpha-dark-20)]"
				],
				soft: [
					"from-background-inset to-background-muted text-foreground-default border border-border-default dark:from-background-strong dark:to-background-muted",
					"shadow-[inset_0_-2px_0_0_var(--color-shadow-inner-strong)]"
				],
				accent: [
					"from-background-info-emphasis to-background-info-emphasis-hover text-foreground-on-emphasis dark:from-background-info-emphasis-hover dark:to-background-info-emphasis",
					"shadow-[inset_0_-2px_0_0_var(--color-alpha-dark-25),inset_0_1px_0_0_var(--color-alpha-light-20)] dark:shadow-[inset_0_-2px_0_0_var(--color-alpha-light-25),inset_0_1px_0_0_var(--color-alpha-dark-20)]"
				],
				paper: [
					"from-background-default to-background-muted text-foreground-default dark:from-background-muted dark:to-background-default",
					"shadow-[inset_0_-2px_0_0_var(--color-shadow-inner-subtle)]"
				]
			},
			round: {
				true: "aspect-square rounded-full px-sm",
				false: "rounded-xl"
			}
		},
		defaultVariants: { tone: "paper", round: false }
	});

	export type StickerVariants = VariantProps<typeof sticker>;
</script>

<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		tone?: StickerVariants["tone"];
		round?: boolean;
		rotate?: number;
		class?: string;
		children: Snippet;
	}

	let { tone, round = false, rotate = 0, class: className, children }: Props = $props();
</script>

<span class={sticker({ tone, round, class: className })} style:--sticker-tilt="{rotate}deg">
	{@render children()}
</span>
