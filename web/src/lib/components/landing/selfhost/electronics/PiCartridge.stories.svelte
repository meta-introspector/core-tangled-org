<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PiCartridge from "#lib/components/landing/selfhost/electronics/PiCartridge.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Visuals/PiCartridge",
		component: PiCartridge,
		tags: ["autodocs"],
		decorators: [frame({ center: true })],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" asChild>
	<div class="sh-stage">
		<PiCartridge />
	</div>
</Story>
