<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->
<svelte:options namespace="svg" />

<script lang="ts">
	import type { Pt } from "#lib/components/landing/selfhost/electronics/iso.ts";

	interface Props {
		from: Pt;
		to: Pt;
	}

	let { from, to }: Props = $props();
</script>

<line
	x1={from[0]}
	y1={from[1]}
	x2={to[0]}
	y2={to[1]}
	class="stroke-drawing-accent"
	stroke-width="2"
	stroke-linecap="round"
	stroke-dasharray="4 5"
/>
