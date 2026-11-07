<script lang="ts">
	import type { ResolvedPathname } from "$app/types";
	import type { Snippet } from "svelte";
	import type { HTMLAnchorAttributes } from "svelte/elements";
	import { cn } from "tailwind-variants";
	import { externalLinkAttrs, type ExternalHref } from "#lib/safeHref.ts";

	interface Props extends Omit<HTMLAnchorAttributes, "href" | "class" | "children"> {
		href: ResolvedPathname | ExternalHref;
		class?: string;
		children: Snippet;
	}

	let { href, class: className, children, ...rest }: Props = $props();
</script>

<!-- the title of a row or card that carries rowLink: the row's one real link, never
     underlined. the row draws the focus ring, so the link itself draws none -->
<!-- eslint-disable svelte/no-navigation-without-resolve -- href is resolved by the caller or an ExternalHref -->
<a
	{href}
	data-row-link
	class={cn("text-foreground-default no-underline outline-none hover:no-underline", className)}
	{...rest}
	{...externalLinkAttrs(href, rest.rel)}
>
	{@render children()}
</a>
<!-- eslint-enable svelte/no-navigation-without-resolve -->
