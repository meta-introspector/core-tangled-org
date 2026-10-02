<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const layerCard = tv({
		base: "flex flex-col gap-(--layer-gap) rounded-[calc(var(--radius-md)+var(--layer-gap)+1px)] border border-border-default bg-background-subtle p-(--layer-gap) [--layer-gap:3px] dark:bg-background-canvas"
	});
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { HTMLAttributes } from "svelte/elements";

	interface Props extends Omit<HTMLAttributes<HTMLElement>, "class" | "children"> {
		as?: string;
		class?: string;
		children?: Snippet;
	}

	let { as = "div", class: className, children, ...rest }: Props = $props();
</script>

<svelte:element this={as} class={layerCard({ class: className })} {...rest}>
	{@render children?.()}
</svelte:element>
