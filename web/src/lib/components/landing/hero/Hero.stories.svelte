<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Hero from "#lib/components/landing/hero/Hero.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";
	import { activity } from "#lib/components/landing/stories/fixtures.ts";

	const { Story } = defineMeta({
		title: "Landing/Sections/Hero",
		component: Hero,
		decorators: [frame({ pad: false })],
		parameters: { layout: "fullscreen" },
		args: { activity }
	});
</script>

<Story name="With activity" />
<!-- the timeline could not be reached: the stack falls back to the recorded snapshot -->
<Story name="No activity" args={{ activity: null }} />
<Story name="Mobile" globals={{ viewport: { value: "mobile1" } }} />
