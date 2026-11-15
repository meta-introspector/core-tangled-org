<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { HTMLAttributes } from "svelte/elements";

	/**
	 * A page section: the vertical rhythm (--section-y) and an anchor id. Width is the
	 * Container's job; a section usually wraps one.
	 */
	interface Props extends HTMLAttributes<HTMLElement> {
		children: Snippet;
	}

	let { children, class: className, ...rest }: Props = $props();
</script>

<section {...rest} class={["l-section", className]}>
	{@render children()}
</section>

<style>
	.l-section {
		position: relative;
		padding-block: var(--section-y);
	}
</style>
