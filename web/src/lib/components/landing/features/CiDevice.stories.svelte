<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import CiDevice from "#lib/components/landing/features/CiDevice.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Visuals/CiDevice",
		component: CiDevice,
		tags: ["autodocs"],
		decorators: [frame({ center: true })],
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Default" />
