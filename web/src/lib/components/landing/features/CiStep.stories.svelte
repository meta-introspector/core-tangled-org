<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import CiStep from "#lib/components/landing/features/CiStep.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Visuals/CiStep",
		component: CiStep,
		tags: ["autodocs"],
		decorators: [frame({ width: 320 })],
		argTypes: { state: { control: { type: "inline-radio" }, options: ["", "run", "ok"] } },
		args: { name: "nix build", state: "" }
	});
</script>

<Story name="Waiting" />
<Story name="Running" args={{ state: "run" }} />
<Story name="Done" args={{ state: "ok" }} />

<Story name="Workflow">
	{#snippet template()}
		<div style="display: grid; gap: 12px">
			<CiStep name="checkout" state="ok" i={0} />
			<CiStep name="nix build" state="ok" i={1} />
			<CiStep name="cargo test" state="run" i={2} />
			<CiStep name="deploy" state="" i={3} />
		</div>
	{/snippet}
</Story>
