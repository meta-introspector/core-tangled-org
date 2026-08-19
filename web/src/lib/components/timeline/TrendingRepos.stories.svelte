<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TrendingRepos from "./TrendingRepos.svelte";
	import type { RepoCardData } from "$lib/components/profile/types";

	const repos: RepoCardData[] = [
		{
			name: "core",
			repoDid: "did:plc:3p7ejjxnufohsygt5vbyxb2i",
			ownerHandle: "tangled.org",
			description: "The knot server, appview, and everything that makes tangled tick.",
			createdAt: "2025-06-01T10:30:00Z",
			stars: 1234
		},
		{
			name: "spindle",
			repoDid: "did:plc:oky5czdrnfjpqslsw2a5iclo",
			ownerHandle: "alice.tngl.sh",
			description: "A tiny CI runner that speaks the pipeline lexicon.",
			createdAt: "2025-05-20T08:00:00Z",
			stars: 87
		},
		{
			name: "dotfiles",
			repoDid: "did:plc:6qtmvlpvcgwuemcxjbfvnpxg",
			ownerHandle: "someone-with-a-rather-long-handle.example.com",
			createdAt: "2025-05-18T08:00:00Z",
			stars: 9
		}
	];

	const { Story } = defineMeta({
		title: "Timeline/TrendingRepos",
		component: TrendingRepos,
		tags: ["autodocs"],
		args: { repos }
	});
</script>

<Story name="Default" />

<Story name="Empty" args={{ repos: [] }} />
