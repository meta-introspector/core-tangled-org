<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import IsoStack from "#lib/components/landing/hero/IsoStack.svelte";
	import { activity } from "#lib/components/landing/stories/fixtures.ts";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	// the hero's notification stack; `shown` deals the cards in
	const { Story } = defineMeta({
		title: "Landing/Visuals/IsoStack",
		component: IsoStack,
		tags: ["autodocs"],
		render: stage,
		decorators: [frame({ center: true })],
		parameters: { layout: "fullscreen" },
		args: { notifications: activity, shown: true }
	});
</script>

{#snippet stage(args: ComponentProps<typeof IsoStack>)}
	<div style="position: relative; width: 420px; height: 420px; margin-inline: auto">
		<IsoStack {...args} />
	</div>
{/snippet}

<Story name="Default" />
<Story name="Hidden" args={{ shown: false }} />
<Story name="Empty" args={{ notifications: [] }} />
