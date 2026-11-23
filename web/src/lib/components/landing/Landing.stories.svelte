<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Landing from "#lib/components/landing/Landing.svelte";
	import { activity, updates } from "#lib/components/landing/stories/fixtures.ts";

	const { Story } = defineMeta({
		title: "Landing/Page",
		component: Landing,
		parameters: { layout: "fullscreen" },
		args: { activity, updates }
	});
</script>

<Story name="Default" />
<!-- both live sources down: the hero's stack shows the recorded snapshot and Recent updates is left out -->
<Story name="No live data" args={{ activity: null, updates: null }} />
<Story name="Mobile" globals={{ viewport: { value: "mobile1" } }} />
