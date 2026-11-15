<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Logo from "#lib/components/ui/Logo.svelte";

	const { Story } = defineMeta({
		title: "UI/Logo",
		component: Logo,
		tags: ["autodocs"],
		argTypes: {
			wordmark: { control: "boolean" }
		},
		args: {
			wordmark: false
		}
	});
</script>

<Story name="Icon" />
<Story name="Wordmark" args={{ wordmark: true }} />

<Story name="Colors" asChild>
	<div class="flex flex-col items-start gap-md">
		<Logo class="text-foreground-muted" />
		<Logo class="text-foreground-success" />
		<Logo class="text-foreground-danger" />
		<Logo class="text-foreground-info" />
		<Logo class="text-foreground-warning" />
	</div>
</Story>

<Story name="Wordmark colors" asChild>
	<div class="flex flex-col items-start gap-md">
		<Logo wordmark class="text-foreground-muted" />
		<Logo wordmark class="text-foreground-success" />
		<Logo wordmark class="text-foreground-info" />
	</div>
</Story>

<Story name="On emphasis" asChild>
	<div class="flex flex-col items-start gap-md rounded-md bg-background-success-emphasis p-md">
		<Logo class="text-foreground-on-emphasis" />
		<Logo wordmark class="text-foreground-on-emphasis" />
	</div>
</Story>
