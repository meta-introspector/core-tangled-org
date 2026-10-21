<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { resolve } from "$app/paths";
	import ArrowUpRight from "$icon/arrow-up-right";
	import PanelHeader from "#lib/components/repo/PanelHeader.svelte";

	interface Props {
		title: string;
		href?: string;
		icon: Component<SvelteHTMLElements["svg"]>;
		count?: number;
		class?: string;
		bodyClass?: string;
		children: Snippet;
	}

	let { title, href, icon, count, class: className, bodyClass, children }: Props = $props();
</script>

<section class={["flex min-w-0 flex-col gap-xs p-md", className]}>
	<div class="flex items-center gap-xs">
		{#if href}
			<a
				href={resolve(href as "/")}
				class="group -mx-1.5 -my-2xs flex items-center rounded-md px-1.5 py-2xs no-underline hover:bg-background-subtle hover:no-underline focus-visible:outline-2 focus-visible:outline-border-default"
			>
				<PanelHeader {title} {icon} {count} />
				<span
					class="relative w-0 self-stretch transition-[width] duration-200 ease-out-strong group-hover:w-4.5 group-focus-visible:w-4.5 motion-reduce:transition-none"
				>
					<ArrowUpRight
						class="absolute top-1/2 left-2xs size-3.5 origin-bottom-left -translate-y-1/2 scale-50 text-foreground-muted opacity-0 transition-[scale,opacity] duration-200 ease-out-strong group-hover:scale-100 group-hover:opacity-100 group-focus-visible:scale-100 group-focus-visible:opacity-100 motion-reduce:scale-100 motion-reduce:transition-opacity"
						aria-hidden="true"
					/>
				</span>
			</a>
		{:else}
			<PanelHeader {title} {icon} {count} />
		{/if}
	</div>
	<div class={bodyClass}>
		{@render children()}
	</div>
</section>
