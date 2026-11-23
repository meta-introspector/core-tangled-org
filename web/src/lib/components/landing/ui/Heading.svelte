<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { HTMLAttributes } from "svelte/elements";

	/**
	 * A display heading: the solid line, then a dimmed aside ("Everything a forge should be.
	 * And then some."). `size` picks the scale — `display` for the hero and CTA, `section` for
	 * the section titles; `stacked` puts the aside on its own line.
	 */
	interface Props extends HTMLAttributes<HTMLHeadingElement> {
		level?: 1 | 2 | 3;
		size?: "display" | "section";
		solid: string;
		dim?: string | Snippet;
		stacked?: boolean;
	}

	let {
		level = 2,
		size = "section",
		solid,
		dim,
		stacked = false,
		class: className,
		...rest
	}: Props = $props();
</script>

<svelte:element
	this={`h${level}`}
	{...rest}
	class={["l-heading", `l-heading-${size}`, stacked && "l-heading-break", className]}
	><span class="solid">{solid}</span>
	{#if typeof dim === "string"}<span class="dim">{dim}</span>{:else if dim}<span class="dim"
			>{@render dim()}</span
		>{/if}</svelte:element
>
