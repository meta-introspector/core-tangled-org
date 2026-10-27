<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import RepoHeader from "#lib/components/repo/RepoHeader.svelte";
	import type { RepoInfo } from "#lib/components/repo/types.ts";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;
	type InteractionPlayContext = Pick<
		StoryContext<Record<string, unknown>>,
		"canvas" | "userEvent"
	>;

	// the star control is the same ButtonGroup signed in or out, so it always
	// stands exactly as tall as the fork group beside it
	const groupsShareAHeight = async ({ canvas }: PlayContext) => {
		const starGroup = canvas.getAllByTitle("Starred by")[0].parentElement!;
		const forkGroup = canvas.getAllByRole("link", { name: "Fork" })[0].parentElement!;
		await expect(starGroup.offsetHeight).toBe(forkGroup.offsetHeight);
	};

	const repo: RepoInfo = {
		uri: "at://did:plc:repo/sh.tangled.repo.repo/3jzrepo",
		rkey: "3jzrepo",
		name: "tangled",
		ownerDid: "did:plc:owner",
		ownerHandle: "alice",
		repoDid: "did:plc:repo",
		knot: "knot1.tangled.sh",
		description: "social code collaboration for the at protocol",
		website: "https://tangled.org",
		topics: ["atproto", "git", "svelte"],
		git: { defaultBranch: "main", isEmpty: false },
		source: { ownerHandle: "upstream", name: "tangled" }
	};
	const counts = { stars: 128, issues: 7, pulls: 3, forks: 12 };

	const topicsExpand = async ({ canvas, userEvent }: InteractionPlayContext) => {
		const summary = await canvas.findByText(/^\+\d+ more$/, { selector: "summary" });
		const details = summary.closest("details")!;
		await expect(details.open).toBe(false);
		await userEvent.click(summary);
		await expect(details.open).toBe(true);
	};

	const manyTopics = Array.from({ length: 20 }, (_, i) => `topic-${i + 1}`);

	const noPlaceholderWhenForked = async ({ canvas }: PlayContext) => {
		await canvas.findByText("forked from");
		expect(canvas.queryByText("This repository has no description")).toBe(null);
	};

	const placeholderWhenTrulyEmpty = async ({ canvas }: PlayContext) => {
		const placeholder = await canvas.findByText("This repository has no description");
		expect(placeholder).toBeTruthy();
	};

	const signedOutStars = async ({
		canvas
	}: Pick<StoryContext<Record<string, unknown>>, "canvas">) => {
		const [star] = await canvas.findAllByRole("link", { name: "Star" });
		expect(star.getAttribute("href")).toContain("/login?return_url=");
		const [starredBy] = canvas.getAllByRole("link", { name: "128" });
		expect(starredBy.getAttribute("href")).toBe("/alice/tangled/stars");
	};

	const { Story } = defineMeta({
		title: "Repo/RepoHeader",
		component: RepoHeader,
		tags: ["autodocs"],
		parameters: { auth: false }
	});
</script>

<Story name="Full metadata" asChild play={groupsShareAHeight}>
	<RepoHeader {repo} {counts} />
</Story>
<Story name="No description or website, still a fork" asChild play={noPlaceholderWhenForked}>
	<RepoHeader
		repo={{ ...repo, description: undefined, website: undefined, topics: [] }}
		{counts}
	/>
</Story>
<Story name="No metadata at all" asChild play={placeholderWhenTrulyEmpty}>
	<RepoHeader
		repo={{
			...repo,
			description: undefined,
			website: undefined,
			topics: [],
			source: undefined
		}}
		{counts}
	/>
</Story>
<Story name="Many topics" asChild play={topicsExpand}>
	<RepoHeader repo={{ ...repo, topics: manyTopics }} {counts} />
</Story>
<Story name="Not a fork" asChild>
	<RepoHeader repo={{ ...repo, source: undefined }} {counts} />
</Story>

<Story name="Long name" asChild>
	<RepoHeader
		repo={{
			...repo,
			ownerHandle: "qna2.tngl.sh",
			name: "cool-stuff-indeed-mate-its-pretty-fantastic-to-know-that-this-works-"
		}}
		{counts}
	/>
</Story>

<Story name="Large counts" asChild>
	<RepoHeader {repo} counts={{ stars: 128_400, issues: 1_020, pulls: 3_400, forks: 9_870 }} />
</Story>

<!-- signed in the star segment toggles instead of linking to log in -->
<Story name="Signed in" asChild play={groupsShareAHeight} parameters={{ auth: true }}>
	<RepoHeader {repo} {counts} viewerStarRkey={null} viewerSubscriptionRkey={null} />
</Story>
<Story name="Signed in, starred" asChild parameters={{ auth: true }}>
	<RepoHeader
		{repo}
		counts={{ stars: 128_400, issues: 1_020, pulls: 3_400, forks: 9_870 }}
		viewerStarRkey="3jzstar"
		viewerSubscriptionRkey="3lksub"
	/>
</Story>
<Story name="Signed out" asChild play={signedOutStars}>
	<RepoHeader {repo} {counts} />
</Story>
<Story name="Knot needs an upgrade" asChild>
	<RepoHeader {repo} {counts} knotInfo={{ needsUpgrade: "foster-knot" }} />
</Story>
<Story name="Knot needs an upgrade, long name" asChild>
	<RepoHeader
		repo={{ ...repo, name: "a-repository-name-long-enough-to-crowd-the-actions-out" }}
		{counts}
		knotInfo={{ needsUpgrade: "foster-knot" }}
	/>
</Story>
