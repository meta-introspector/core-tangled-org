<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { prefersReducedMotion } from "svelte/motion";
	import { bonesShot, type BonesCapture } from "#lib/components/ui/Bones.svelte";
	import LayerCard from "#lib/components/ui/LayerCard.svelte";
	import LayerCardPrimary from "#lib/components/ui/LayerCardPrimary.svelte";
	import LayerCardSecondary from "#lib/components/ui/LayerCardSecondary.svelte";
	import { CROSSFADE_DURATION, CROSSFADE_EASING } from "#lib/motion/spring.ts";

	interface Props {
		title: string;
		icon: Component<SvelteHTMLElements["svg"]>;
		/** an unresolved app path; when set the heading itself links, as the
		 * notifications card does */
		href?: string;
		/** trailing content in the header row, e.g. a "view all" link */
		action?: Snippet;
		skeleton?: BonesCapture;
		children: Snippet;
	}

	let { title, icon, href, action, skeleton, children }: Props = $props();

	const floor = $derived(skeleton ? (bonesShot(skeleton)?.height ?? 0) : 0);

	const Icon = $derived(icon);

	let height = $state<number | null>(null);
	let mounted = $state(false);

	$effect(() => {
		if (height !== null && !mounted) mounted = true;
	});

	const bodyStyle = $derived(
		[
			height === null ? "" : `height: ${height}px;`,
			mounted && !prefersReducedMotion.current
				? `transition: height ${CROSSFADE_DURATION}ms ${CROSSFADE_EASING};`
				: ""
		].join(" ")
	);

	function measure(node: HTMLElement) {
		const observer = new ResizeObserver(() => {
			height = node.offsetHeight;
		});
		observer.observe(node);
		height = node.offsetHeight;
		return {
			destroy() {
				observer.disconnect();
			}
		};
	}
</script>

{#snippet heading()}
	<h3 class="flex items-center gap-xs text-black dark:text-white">
		<Icon class="size-4 shrink-0" aria-hidden="true" />
		{title}
	</h3>
{/snippet}

<LayerCard>
	<LayerCardSecondary class="min-h-[calc(2.5rem-2*var(--layer-gap))] justify-between py-0 pr-0">
		{#if href}
			<!-- 
			<a
				href={resolve(href as "/")}
				class="flex flex-1 items-center px-sm py-xs no-underline hover:no-underline"
			>
			</a> 
			-->
			{@render heading()}
		{:else}
			{@render heading()}
		{/if}
		{@render action?.()}
	</LayerCardSecondary>
	<LayerCardPrimary padding="none" style={bodyStyle}>
		<div use:measure class="flex flex-col" style="min-height: {floor}px;">
			{@render children()}
		</div>
	</LayerCardPrimary>
</LayerCard>
