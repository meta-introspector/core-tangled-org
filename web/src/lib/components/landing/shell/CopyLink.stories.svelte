<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import CopyLink from "#lib/components/landing/shell/CopyLink.svelte";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	const { Story } = defineMeta({
		title: "Landing/Shell/CopyLink",
		component: CopyLink,
		tags: ["autodocs"],
		decorators: [frame({ center: true })],
		parameters: { layout: "fullscreen" },
		args: {
			link: { label: "Contact", href: "mailto:team@tangled.org", copy: "team@tangled.org" },
			text: "Contact"
		}
	});
</script>

<!-- with a mouse, clicking copies the address; touch follows the mailto link -->
<Story name="Default" />
