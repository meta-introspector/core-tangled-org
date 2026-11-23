<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import Knot from "#lib/components/landing/thread/Knot.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	// placed by its centre in a positioned box, shown at 4× (it's ~8 × 23px on the page);
	// toggle `tied` in Controls to watch it tie
	const { Story } = defineMeta({
		title: "Landing/Visuals/Knot",
		component: Knot,
		tags: ["autodocs"],
		decorators: [frame()],
		argTypes: { angle: { control: { type: "range", min: -90, max: 90 } } },
		args: { x: 60, y: 60, tied: true, angle: 0, current: false, through: false }
	});
</script>

{#snippet box(args: ComponentProps<typeof Knot>)}
	<div style="position: relative; width: 120px; height: 120px; margin-inline: auto; scale: 4">
		<Knot {...args} />
	</div>
{/snippet}

<Story name="Tied" template={box} />
<Story name="Untied" args={{ tied: false }} template={box} />
<Story name="Through" args={{ through: true }} template={box} />
<Story name="Rail button" args={{ label: "Jump to Features", current: true }} template={box} />
