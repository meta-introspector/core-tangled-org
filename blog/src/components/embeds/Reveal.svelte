<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import { onMount, type Snippet } from "svelte";

	/*
	 * The hint of motion the post's app sketches share: once one is well in view, the
	 * elements `items` picks inside it rise in one after another. Static until armed on
	 * hydration, so it reads the same without javascript or with reduced motion.
	 */
	interface Props {
		/** a selector for the elements to stagger, inside the embed */
		items: string;
		class?: string;
		children: Snippet;
	}

	let { items, class: className, children }: Props = $props();

	let root: HTMLElement;
	let armed = $state(false);
	let playing = $state(false);

	onMount(() => {
		if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
		root.querySelectorAll<HTMLElement>(items).forEach((element, i) => {
			element.dataset.reveal = "";
			element.style.setProperty("--i", String(i));
		});
		armed = true;
		const io = new IntersectionObserver(
			([entry]) => {
				if (!entry.isIntersecting) return;
				playing = true;
				io.disconnect();
			},
			{ threshold: 0.5 }
		);
		io.observe(root);
		return () => io.disconnect();
	});
</script>

<div bind:this={root} class={["reveal", armed && "armed", playing && "playing", className]}>
	{@render children()}
</div>

<style>
	.reveal {
		margin-block: 2rem;
	}
	.armed :global([data-reveal]) {
		opacity: 0;
		translate: 0 0.5rem;
	}
	.playing :global([data-reveal]) {
		animation: reveal-in 0.45s cubic-bezier(0.2, 0.8, 0.2, 1) calc(var(--i) * 90ms) both;
	}
	@keyframes reveal-in {
		from {
			opacity: 0;
			translate: 0 0.5rem;
		}
		to {
			opacity: 1;
			translate: 0 0;
		}
	}
</style>
