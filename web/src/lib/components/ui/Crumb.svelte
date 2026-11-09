<script lang="ts">
	import type { ResolvedPathname } from "$app/types";
	import type { Snippet } from "svelte";
	import type { HTMLAnchorAttributes } from "svelte/elements";
	import { cn } from "tailwind-variants";

	interface Props extends Omit<HTMLAnchorAttributes, "href" | "class" | "children"> {
		href: ResolvedPathname;
		class?: string;
		children: Snippet;
	}

	let { href, class: className, children, ...rest }: Props = $props();
</script>

<!-- one step of a breadcrumb trail: a place, so it shows a hover fill, never an underline.
     the fill reaches 0.3em past the glyphs on every side, counting the room the line
     height already leaves above and below, and the negative margins keep the trail's
     spacing as it was -->
<a
	{href}
	class={cn(
		"mx-[-0.3em] -my-[max(0px,calc(0.3em-(1lh-1em)/2))] rounded-sm px-[0.3em] py-[max(0px,calc(0.3em-(1lh-1em)/2))] no-underline transition-colors duration-150 ease-out-strong hover:bg-alpha-dark-10 hover:text-foreground-default hover:no-underline focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-border-focus motion-reduce:transition-none",
		className
	)}
	{...rest}
>
	{@render children()}
</a>
