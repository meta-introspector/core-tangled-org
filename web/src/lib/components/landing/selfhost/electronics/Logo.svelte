<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->
<svelte:options namespace="svg" />

<script lang="ts">
	import { DOLLY } from "#lib/components/landing/hackable/dolly.ts";

	interface Props {
		transform: string;
	}

	let { transform }: Props = $props();
</script>

<path d={DOLLY} {transform} class="fill-drawing-accent-edge" stroke="none" />
