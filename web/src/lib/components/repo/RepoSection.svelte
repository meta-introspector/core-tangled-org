<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { resolve } from "$app/paths";
	import PanelHeader from "#lib/components/repo/PanelHeader.svelte";
	import Button from "#lib/components/ui/Button.svelte";

	interface Props {
		title: string;
		href?: string;
		icon: Component<SvelteHTMLElements["svg"]>;
		count?: number;
		class?: string;
		headerClass?: string;
		bodyClass?: string;
		clamp?: boolean;
		children: Snippet;
	}

	let {
		title,
		href,
		icon,
		count,
		class: className,
		headerClass,
		bodyClass,
		clamp = false,
		children
	}: Props = $props();

	let expanded = $state(false);
	let overflowing = $state(false);
	let body = $state<HTMLDivElement>();
	const clamped = $derived(clamp && !expanded);

	$effect(() => {
		if (!clamped || !body) return;
		const el = body;
		const measure = () => (overflowing = el.scrollHeight > el.clientHeight);
		const observer = new ResizeObserver(measure);
		observer.observe(el);
		observer.observe(el.firstElementChild!);
		return () => observer.disconnect();
	});
</script>

<section
	class={["flex min-w-0 flex-col gap-sm p-md", clamped && "md:h-0 md:min-h-full", className]}
>
	<div class={["flex items-center gap-xs", headerClass]}>
		{#if href}
			<a
				href={resolve(href as "/")}
				class="group no-underline hover:no-underline focus-visible:outline-2 focus-visible:outline-border-focus"
			>
				<PanelHeader {title} {icon} {count} />
			</a>
		{:else}
			<PanelHeader {title} {icon} {count} />
		{/if}
	</div>
	<div bind:this={body} class={[clamped && "relative min-h-0 flex-1 overflow-hidden", bodyClass]}>
		<div>{@render children()}</div>
		{#if clamped && overflowing}
			<div
				class="pointer-events-none absolute inset-x-0 bottom-0 flex h-24 items-end justify-center bg-linear-to-t from-background-default from-25% to-transparent"
			>
				<Button size="small" class="pointer-events-auto" onclick={() => (expanded = true)}>
					Expand all
				</Button>
			</div>
		{/if}
	</div>
	{#if clamp && expanded}
		<Button size="small" class="self-center" onclick={() => (expanded = false)}>Collapse</Button>
	{/if}
</section>
