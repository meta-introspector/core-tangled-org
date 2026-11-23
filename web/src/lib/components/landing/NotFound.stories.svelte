<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import NotFound from "#lib/components/landing/NotFound.svelte";

	const { Story } = defineMeta({
		title: "Landing/NotFound",
		component: NotFound,
		parameters: { layout: "fullscreen" },
		args: { navbar: true }
	});
</script>

<Story name="Default" />
<Story name="Without navbar" args={{ navbar: false }} />
<Story name="Mobile" globals={{ viewport: { value: "mobile1" } }} />
