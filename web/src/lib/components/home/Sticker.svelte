<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const sticker = tv({
		base: "inline-flex rotate-(--sticker-tilt) items-center justify-center border-4 border-background-canvas px-md py-1 text-2xl font-bold whitespace-nowrap transition-[rotate,scale] duration-500 ease-spring hover:scale-110 hover:rotate-0 motion-reduce:transition-none md:text-4xl",
		variants: {
			tone: {
				deep: "bg-inverse-background text-inverse-foreground",
				soft: "bg-background-muted text-foreground-default",
				accent: "bg-background-info-emphasis text-foreground-on-emphasis",
				paper: "bg-background-default text-foreground-default"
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
