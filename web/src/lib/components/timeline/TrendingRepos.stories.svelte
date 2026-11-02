<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { trending } from "#lib/components/timeline/samples.ts";
	import TrendingRepos from "#lib/components/timeline/TrendingRepos.svelte";

	const { Story } = defineMeta({
		title: "Timeline/TrendingRepos",
		component: TrendingRepos,
		tags: ["autodocs"],
		args: { repos: trending }
	});
</script>

<Story name="Default" />

<Story name="Empty" args={{ repos: [] }} />
