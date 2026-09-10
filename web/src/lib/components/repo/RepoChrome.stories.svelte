<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import { accessFor } from "$lib/api/access";
	import repoRepochromeSkeletonFixture from "$lib/bones/repo-repochrome--skeleton-fixture.bones.json";
	import RepoChrome from "$lib/components/repo/RepoChrome.svelte";
	import type { RepoCounts, RepoInfo, RepoSource } from "$lib/components/repo/types";

	const repo: RepoInfo = {
		uri: "at://did:plc:repo/sh.tangled.repo.repo/3jzrepo",
		rkey: "3jzrepo",
		name: "tangled",
		ownerDid: "did:plc:owner",
		ownerHandle: "dawn",
		repoDid: "did:plc:repo",
		knot: "knot1.tangled.sh",
		description: "community maintained docker config for the knot server",
		topics: [],
		defaultBranch: Promise.resolve("main")
	};
	const decoratedRepo: RepoInfo = {
		...repo,
		website: "https://tangled.org",
		topics: ["atproto", "git", "svelte"]
	};
	const counts: RepoCounts = { stars: 128, issues: 7, pulls: 17, forks: 12 };
	const source: RepoSource = { ownerHandle: "upstream", name: "tangled" };

	const { Story } = defineMeta({
		title: "Repo/RepoChrome",
		component: RepoChrome,
		tags: ["autodocs"],
		parameters: { auth: false, layout: "fullscreen" },
		args: {
			repo,
			counts,
			viewerStarRkey: null,
			source: null,
			access: accessFor("owner"),
			activeTab: "overview"
		}
	});
</script>

<Story
	name="Skeleton fixture"
	play={async ({ canvas }) => {
		for (const label of ["Overview", "Issues", "Pulls", "Pipelines", "Settings"]) {
			await expect(canvas.getByRole("link", { name: new RegExp(`^${label}`) })).toBeVisible();
		}
	}}
/>

<Story
	name="With optional metadata"
	args={{ repo: decoratedRepo, source }}
	play={async ({ canvasElement }) => {
		await expect(canvasElement.getBoundingClientRect().height).toBe(
			repoRepochromeSkeletonFixture.breakpoints["1024"].height - 1
		);
		const metadata = canvasElement.querySelector<HTMLElement>(".overflow-x-auto.h-5");
		await expect(metadata?.getBoundingClientRect().height).toBe(20);
	}}
/>
