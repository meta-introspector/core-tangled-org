<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import RepoHeader from "$lib/components/repo/RepoHeader.svelte";
	import type { RepoInfo } from "$lib/components/repo/types";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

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
		ownerHandle: "dawn",
		repoDid: "did:plc:repo",
		knot: "knot1.tangled.sh",
		description: "social code collaboration for the at protocol",
		website: "https://tangled.org",
		topics: ["atproto", "git", "svelte"],
		defaultBranch: Promise.resolve("main"),
		source: { ownerHandle: "upstream", name: "tangled" }
	};
	const counts = { stars: 128, issues: 7, pulls: 3, forks: 12 };

	const signedOutStars = async ({
		canvas
	}: Pick<StoryContext<Record<string, unknown>>, "canvas">) => {
		const [star] = await canvas.findAllByRole("link", { name: "Star" });
		expect(star.getAttribute("href")).toContain("/login?return_url=");
		const [starredBy] = canvas.getAllByRole("link", { name: "128" });
		expect(starredBy.getAttribute("href")).toBe("/dawn/tangled/stars");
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
<Story name="No description or website" asChild>
	<RepoHeader
		repo={{ ...repo, description: undefined, website: undefined, topics: [] }}
		{counts}
	/>
</Story>
<Story name="Not a fork" asChild>
	<RepoHeader repo={{ ...repo, source: undefined }} {counts} />
</Story>

<Story name="Large counts" asChild>
	<RepoHeader {repo} counts={{ stars: 128_400, issues: 1_020, pulls: 3_400, forks: 9_870 }} />
</Story>

<!-- signed in the star segment toggles instead of linking to log in -->
<Story name="Signed in" asChild play={groupsShareAHeight} parameters={{ auth: true }}>
	<RepoHeader {repo} {counts} viewerStarRkey={null} />
</Story>
<Story name="Signed in, starred" asChild parameters={{ auth: true }}>
	<RepoHeader
		{repo}
		counts={{ stars: 128_400, issues: 1_020, pulls: 3_400, forks: 9_870 }}
		viewerStarRkey="3jzstar"
	/>
</Story>
<Story name="Signed out" asChild play={signedOutStars}>
	<RepoHeader {repo} {counts} />
</Story>
