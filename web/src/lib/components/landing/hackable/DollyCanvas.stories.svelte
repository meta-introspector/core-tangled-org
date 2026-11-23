<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import DollyCanvas from "#lib/components/landing/hackable/DollyCanvas.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Visuals/DollyCanvas",
		component: DollyCanvas,
		tags: ["autodocs"],
		decorators: [frame({ center: true })],
		parameters: { layout: "fullscreen" },
		args: { class: "max-w-[456px]" }
	});
</script>

<!-- the editable logo: drag its anchors and handles -->
<Story name="Default" />
