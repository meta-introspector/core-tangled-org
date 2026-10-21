<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import LanguageList from "#lib/components/repo/LanguageList.svelte";

	const languages = [
		{ name: "TypeScript", size: 238387, percentage: 58, share: 58.2 },
		{ name: "Svelte", size: 125747, percentage: 31, share: 30.7 },
		{ name: "CSS", size: 41370, percentage: 10, share: 10.1 },
		{ name: "Other", size: 1638, percentage: 0, share: 0.4 }
	];

	const manyLanguages = [
		{ name: "TypeScript", size: 168755, percentage: 41, share: 41.2 },
		{ name: "Svelte", size: 91750, percentage: 22, share: 22.4 },
		{ name: "Go", size: 57754, percentage: 14, share: 14.1 },
		{ name: "CSS", size: 38093, percentage: 9, share: 9.3 },
		{ name: "Nix", size: 25395, percentage: 6, share: 6.2 },
		{ name: "Shell", size: 16794, percentage: 4, share: 4.1 },
		{ name: "HTML", size: 9421, percentage: 2, share: 2.3 },
		{ name: "Other", size: 1638, percentage: 0, share: 0.4 }
	];

	const { Story } = defineMeta({
		title: "Repo/LanguageList",
		component: LanguageList,
		tags: ["autodocs"],
		args: { languages }
	});
</script>

<Story name="Few languages" />
<Story
	name="Past the limit"
	args={{ languages: manyLanguages }}
	play={async ({ canvas }) => {
		await expect(canvas.getAllByRole("listitem")).toHaveLength(6);
		await expect(canvas.queryByText("HTML")).toBeNull();
		await expect(canvas.getByText("3 more languages")).toBeVisible();
	}}
/>
<Story
	name="Sub-percent slice"
	args={{ languages: [{ name: "Other", size: 1638, percentage: 0, share: 0.4 }] }}
/>
