<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Features from "#lib/components/landing/features/Features.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Sections/Features",
		component: Features,
		decorators: [frame({ pad: false })],
		parameters: { layout: "fullscreen" }
	});
</script>

<!-- the beats one after another, copy and visual swapping sides each beat -->
<Story name="Default" />
<Story name="Mobile" globals={{ viewport: { value: "mobile1" } }} />
