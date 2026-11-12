<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import { accessFor } from "#lib/api/access.ts";
	import RepoChrome from "#lib/components/repo/RepoChrome.svelte";
	import type { RepoInfo, RepoSource } from "#lib/components/repo/types.ts";
	import { chromeCounts, chromeRepo } from "#lib/components/repo/RepoChrome.samples.ts";

	const decoratedRepo: RepoInfo = {
		...chromeRepo,
		website: "https://tangled.org",
		topics: ["atproto", "git", "svelte"]
	};
	const source: RepoSource = { ownerHandle: "upstream", name: "tangled" };

	const { Story } = defineMeta({
		title: "Repo/RepoChrome",
		component: RepoChrome,
		tags: ["autodocs"],
		parameters: { auth: false, layout: "fullscreen" },
		args: {
			repo: chromeRepo,
			counts: chromeCounts,
			viewerStarRkey: null,
			viewerSubscriptionRkey: null,
			source: null,
			knotInfo: { needsUpgrade: null },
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
	args={{ repo: decoratedRepo, source: Promise.resolve(source) }}
	play={async ({ canvas }) => {
		const forked = await canvas.findByText("forked from");
		const metadata = forked.closest<HTMLElement>(".flex-wrap")!;
		const items = [...metadata.children].map((child) => child.getBoundingClientRect());
		await expect(Math.max(...items.map((item) => item.top))).toBeLessThan(
			Math.min(...items.map((item) => item.bottom))
		);
	}}
/>
