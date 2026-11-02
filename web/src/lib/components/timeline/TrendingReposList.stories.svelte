<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { trending, trendingSkeleton } from "#lib/components/timeline/samples.ts";
	import TrendingReposList from "#lib/components/timeline/TrendingReposList.svelte";

	const { Story } = defineMeta({
		title: "Timeline/TrendingReposList",
		component: TrendingReposList,
		tags: ["autodocs"],
		args: { repos: trending }
	});
</script>

<Story name="Default" />

<Story name="Empty" args={{ repos: [] }} />

<Story name="Skeleton fixture" args={{ repos: trendingSkeleton }} />
