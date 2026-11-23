<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import { onMount } from "svelte";
	import Lightbox from "$lib/components/ui/Lightbox.svelte";
	import { lightbox, zoomMarkupImages } from "$lib/lightbox.svelte";

	onMount(zoomMarkupImages);
</script>

{#if lightbox.images.length > 0}
	<Lightbox
		open={lightbox.open}
		images={lightbox.images}
		bind:index={lightbox.index}
		onClose={() => lightbox.close()}
		onExited={() => lightbox.clear()}
	/>
{/if}
