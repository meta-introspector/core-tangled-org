<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import LanguageStats from "#lib/components/repo/LanguageStats.svelte";

	const languages = [
		{ name: "TypeScript", size: 412_000, percentage: 41, share: 41.2 },
		{ name: "Svelte", size: 224_000, percentage: 22, share: 22.4 },
		{ name: "Go", size: 141_000, percentage: 14, share: 14.1 },
		{ name: "CSS", size: 93_000, percentage: 9, share: 9.3 },
		{ name: "Nix", size: 62_000, percentage: 6, share: 6.2 },
		{ name: "Shell", size: 41_000, percentage: 4, share: 4.1 },
		{ name: "HTML", size: 23_000, percentage: 3, share: 2.3 },
		{ name: "Other", size: 4_000, percentage: 1, share: 0.4 }
	];

	const { Story } = defineMeta({
		title: "Repo/LanguageStats",
		component: LanguageStats,
		tags: ["autodocs"],
		args: { languages }
	});
</script>

<Story
	name="Many languages"
	play={async ({ canvas }) => {
		await expect(canvas.getByText("8")).toBeVisible();
		await expect(canvas.getByText("1.0 MB")).toBeVisible();
		await expect(canvas.getAllByRole("row")).toHaveLength(9);
	}}
/>
<Story name="No languages" args={{ languages: [] }} />
