<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import { resolve } from "$app/paths";
	import Button from "$lib/components/ui/Button.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import ArrowRight from "~icons/lucide/arrow-right";
</script>

<Card padding="none" class="relative isolate mt-3xl flex flex-col items-center gap-lg px-lg py-2xl text-center bg-background-subtle/50 dark:bg-background-subtle">
	<div class="dots" aria-hidden="true"></div>
	<p class="typography-heading-4"><span class="text-foreground-subtle dark:text-foreground-muted">Your code, your network.</span><br/>Come build with us on Tangled.</p>
	<Button variant="primary" href={resolve("/signup")} icon={ArrowRight} iconSide="right">
		Sign up
	</Button>
</Card>

<style>
	.dots {
		--dot: 2px;
		--pitch: 8px;
		--dot-color: var(--color-border-default);
		position: absolute;
		inset: 0;
		z-index: -1;
		pointer-events: none;
		background-image:
			conic-gradient(at var(--dot) var(--dot), transparent 75%, var(--dot-color) 0),
			conic-gradient(at var(--dot) var(--dot), transparent 75%, var(--dot-color) 0);
		background-size: var(--pitch) var(--pitch);
		background-position:
			0 0,
			calc(var(--pitch) / 2) calc(var(--pitch) / 2);
		mask-image: linear-gradient(to bottom, transparent, black);
	}
</style>
