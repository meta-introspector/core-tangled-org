<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import ArrowRight from "$icon/arrow-right";

	/** "Learn more" under a beat's copy. */
	let { href, label = "Learn more" }: { href: string; label?: string } = $props();
</script>

<a
	// eslint-disable-next-line svelte/no-navigation-without-resolve -- external blog posts
	{href}
	target="_blank"
	rel="noopener noreferrer"
	class="inline-flex w-fit items-center gap-2xs border-b border-border-strong pb-0.5 whitespace-nowrap text-foreground-default hover:border-foreground-default"
>
	{label}
	<ArrowRight class="size-4" aria-hidden="true" />
</a>
