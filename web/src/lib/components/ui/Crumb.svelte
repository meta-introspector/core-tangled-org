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

<!-- one step of a breadcrumb trail: a place, so it shows a hover fill, never an underline -->
<a
	{href}
	class={cn(
		"-mx-1 rounded-sm px-1 no-underline transition-colors duration-150 hover:bg-background-inset hover:no-underline focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-border-focus",
		className
	)}
	{...rest}
>
	{@render children()}
</a>
