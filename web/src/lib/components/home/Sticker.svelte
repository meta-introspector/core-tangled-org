<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const sticker = tv({
		base: [
			"relative z-0 inline-flex rotate-(--sticker-tilt) items-center justify-center border-4 border-background-canvas bg-clip-padding px-md py-1 text-2xl font-bold whitespace-nowrap transition-[rotate,scale] duration-500 ease-spring hover:z-20 hover:scale-110 hover:rotate-0 motion-reduce:transition-none md:text-4xl",
			"[--sticker-from:color-mix(in_oklch,var(--sticker-brand),white_15%)] [--sticker-highlight:color-mix(in_oklch,var(--sticker-brand),white_30%)]",
			"bg-(--sticker-highlight) bg-linear-to-b from-(--sticker-from) to-(--sticker-brand)",
			"shadow-[inset_0_1px_0_0_var(--sticker-highlight),0_1px_2px_0_rgb(0_0_0/0.05)]"
		],
		variants: {
			tone: {
				deep: "text-inverse-foreground [--sticker-brand:var(--color-inverse-background)]",
				soft: "text-foreground-default [--sticker-brand:var(--color-background-muted)]",
				accent: "text-white [--sticker-brand:var(--color-background-info-emphasis)]",
				paper: "text-foreground-default [--sticker-brand:var(--color-background-default)]"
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
