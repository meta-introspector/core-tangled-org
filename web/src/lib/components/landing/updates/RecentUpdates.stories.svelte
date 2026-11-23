<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RecentUpdates from "#lib/components/landing/updates/RecentUpdates.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";
	import { updates } from "#lib/components/landing/stories/fixtures.ts";

	const { Story } = defineMeta({
		title: "Landing/Sections/RecentUpdates",
		component: RecentUpdates,
		decorators: [frame({ pad: false })],
		parameters: { layout: "fullscreen" },
		args: { updates }
	});
</script>

<Story name="Default" />
<Story name="Single update" args={{ updates: updates.slice(0, 1) }} />
<Story name="Mobile" globals={{ viewport: { value: "mobile1" } }} />
