<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import MobileMenu from "#lib/components/landing/shell/MobileMenu.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Shell/MobileMenu",
		component: MobileMenu,
		tags: ["autodocs"],
		decorators: [frame({ pad: false })],
		parameters: { layout: "fullscreen" },
		args: { id: "landing-menu", open: true }
	});
</script>

<!-- a modal dialog: it opens over the canvas; close it and flip `open` in Controls to reopen -->
<Story name="Open" globals={{ viewport: { value: "mobile1" } }} />
