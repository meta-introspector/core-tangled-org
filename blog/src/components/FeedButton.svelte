<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import CopyButton from "$lib/components/ui/CopyButton.svelte";
	import Rss from "~icons/lucide/rss";

	let { value }: { value: string } = $props();
</script>

<CopyButton
	{value}
	href={value}
	icon={Rss}
	label="Feed"
	aria-label="Copy feed link"
	showLabel
	class="shrink-0"
/>
