<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import { renderInline } from "#lib/markup/inline.ts";
	import { accessFor } from "#lib/api/access.ts";
	import repoRepochromeSkeletonFixture from "#lib/bones/repo-repochrome--skeleton-fixture.bones.json";
	import RepoChrome from "#lib/components/repo/RepoChrome.svelte";
	import type { RepoCounts, RepoHeaderInfo, RepoSource } from "#lib/components/repo/types.ts";

	const description = "community maintained docker config for the knot server";
	const repo: RepoHeaderInfo = {
		uri: "at://did:plc:repo/sh.tangled.repo.repo/3jzrepo",
		rkey: "3jzrepo",
		name: "tangled",
		ownerDid: "did:plc:owner",
		ownerHandle: "alice.test",
		repoDid: "did:plc:repo",
		knot: "knot1.tangled.sh",
		private: false,
		description,
		displayDescription: { html: renderInline(description), text: description },
		topics: [],
		git: { defaultBranch: "main", isEmpty: false }
	};
	const decoratedRepo: RepoHeaderInfo = {
		...repo,
		website: "https://tangled.org",
		topics: ["atproto", "git", "svelte"]
	};
	const counts: RepoCounts = { stars: 128, issues: 7, pulls: 17, forks: 12 };
	const secret: RepoHeaderInfo = { ...repo, private: true };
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
	play={async ({ canvas, canvasElement }) => {
		const forked = await canvas.findByText("forked from");
		const metadata = forked.closest<HTMLElement>(".flex-wrap")!;
		await expect(metadata.getBoundingClientRect().height).toBeCloseTo(
			parseFloat(getComputedStyle(metadata).lineHeight),
			2
		);
		const topicList = canvas.getAllByText("atproto")[0].closest<HTMLElement>(".relative")!;
		const topicRow =
			topicList.getBoundingClientRect().height +
			parseFloat(getComputedStyle(topicList.parentElement!).rowGap);
		await expect(canvasElement.getBoundingClientRect().height - topicRow).toBe(
			repoRepochromeSkeletonFixture.breakpoints["1024"].height
		);
	}}
/>

<Story
	name="Private, still syncing"
	args={{ repo: secret, syncing: Promise.resolve(true) }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByRole("status")).toHaveTextContent(/still syncing/i);
		await expect(canvas.getByRole("link", { name: /^Issues/ })).toBeVisible();
	}}
/>

<Story
	name="Private, synced"
	args={{ repo: secret, syncing: false }}
	play={async ({ canvas }) => {
		await canvas.findByRole("link", { name: /^Issues/ });
		await expect(canvas.queryByRole("status")).toBeNull();
	}}
/>
