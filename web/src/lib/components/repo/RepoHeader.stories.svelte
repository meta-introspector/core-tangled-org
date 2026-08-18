<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import StoryAuthProvider from "../../../../.storybook/StoryAuthProvider.svelte";
	import MockAuthProvider from "$lib/components/testing/MockAuthProvider.svelte";
	import RepoHeader from "./RepoHeader.svelte";
	import { expect } from "storybook/test";
	import type { RepoInfo } from "./types";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	// a ButtonGroup draws the border its segments give up, so it used to stand 2px
	// taller than the bare star button next to it — signed out, that mismatch shows.
	const actionsShareAHeight = async ({ canvas }: PlayContext) => {
		const star = canvas.getAllByTitle("Starred by")[0];
		const forkGroup = canvas.getAllByRole("link", { name: "Fork" })[0].parentElement!;
		await expect(star.offsetHeight).toBe(forkGroup.offsetHeight);
	};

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
		defaultBranch: "main",
		source: { ownerHandle: "upstream", name: "tangled" }
	};
	const counts = { stars: 128, issues: 7, pulls: 3, forks: 12 };

	const { Story } = defineMeta({
		title: "Repo/RepoHeader",
		component: RepoHeader,
		tags: ["autodocs"]
	});
</script>

<Story name="Full metadata" asChild play={actionsShareAHeight}>
	<StoryAuthProvider>
		<RepoHeader {repo} {counts} />
	</StoryAuthProvider>
</Story>
<Story name="No description or website" asChild>
	<StoryAuthProvider>
		<RepoHeader
			repo={{ ...repo, description: undefined, website: undefined, topics: [] }}
			{counts}
		/>
	</StoryAuthProvider>
</Story>
<Story name="Not a fork" asChild>
	<StoryAuthProvider>
		<RepoHeader repo={{ ...repo, source: undefined }} {counts} />
	</StoryAuthProvider>
</Story>

<Story name="Large counts" asChild>
	<StoryAuthProvider>
		<RepoHeader {repo} counts={{ stars: 128_400, issues: 1_020, pulls: 3_400, forks: 9_870 }} />
	</StoryAuthProvider>
</Story>

<!-- signed in: star becomes a toggle group, so both action groups share a height -->
<Story name="Signed in" asChild play={groupsShareAHeight}>
	<MockAuthProvider>
		<RepoHeader {repo} {counts} viewerStarRkey={null} />
	</MockAuthProvider>
</Story>
<Story name="Signed in, starred" asChild>
	<MockAuthProvider>
		<RepoHeader
			{repo}
			counts={{ stars: 128_400, issues: 1_020, pulls: 3_400, forks: 9_870 }}
			viewerStarRkey="3jzstar"
		/>
	</MockAuthProvider>
</Story>
