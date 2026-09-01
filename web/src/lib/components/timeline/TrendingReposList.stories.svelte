<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { trending, trendingSkeleton } from "$fixtures/timeline";
	import TrendingReposList from "./TrendingReposList.svelte";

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
