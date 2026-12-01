<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import { accessFor } from "#lib/api/access.ts";
	import { renderInline } from "#lib/markup/inline.ts";
	import RepoHeader from "#lib/components/repo/RepoHeader.svelte";
	import { repo as baseRepo } from "#fixtures/repo.ts";
	import type { RepoHeaderInfo } from "#lib/components/repo/types.ts";
	import type { PlayContext } from "#storybook/play.ts";

	// the star control is the same ButtonGroup signed in or out, so it always
	// stands exactly as tall as the fork group beside it
	const groupsShareAHeight = async ({ canvas }: PlayContext) => {
		const starGroup = canvas.getAllByTitle("Starred by")[0].parentElement!;
		const forkGroup = canvas.getAllByRole("link", { name: "Fork" })[0].parentElement!;
		await expect(starGroup.offsetHeight).toBe(forkGroup.offsetHeight);
	};

	const description = "social code collaboration for the **at protocol**";
	const repo: RepoHeaderInfo = {
		...baseRepo,
		description,
		displayDescription: { html: renderInline(description), text: description },
		website: "https://tangled.org",
		topics: ["atproto", "git", "svelte"],
		source: { ownerHandle: "upstream", name: "tangled" }
	};
	const largeCounts = { stars: 128_400, issues: 1_020, pulls: 3_400, forks: 9_870 };

	const topicsExpand = async ({ canvas, userEvent }: PlayContext<"canvas" | "userEvent">) => {
		const summary = await canvas.findByText(/^\+\d+ more$/, { selector: "summary" });
		const details = summary.closest("details")!;
		await expect(details.open).toBe(false);
		await userEvent.click(summary);
		await expect(details.open).toBe(true);
	};

	const manyTopics = Array.from({ length: 20 }, (_, i) => `topic-${i + 1}`);

	const signedOutStars = async ({ canvas }: PlayContext) => {
		const [star] = await canvas.findAllByRole("link", { name: "Star" });
		expect(star.getAttribute("href")).toContain("/login?return_url=");
		const [starredBy] = canvas.getAllByRole("link", { name: "128" });
		expect(starredBy.getAttribute("href")).toBe("/alice.test/tangled/stars");
	};

	const offersNoPublicRecord = async ({ canvas }: PlayContext) => {
		await canvas.findByRole("link", { name: repo.name });
		await expect(canvas.queryAllByTitle("Starred by")).toEqual([]);
		await expect(canvas.queryAllByTestId("watch")).toEqual([]);
		await expect(canvas.queryAllByTitle("Forked by")).toEqual([]);
	};

	const privateWithoutFork = async (context: PlayContext) => {
		await offersNoPublicRecord(context);
		await expect(context.canvas.queryAllByRole("link", { name: "Fork" })).toEqual([]);
	};

	const privateWithFork = async (context: PlayContext) => {
		const [fork] = await context.canvas.findAllByRole("link", { name: "Fork" });
		await expect(fork).toHaveAttribute("href", "/alice.test/tangled/fork");
		await offersNoPublicRecord(context);
	};

	const fullMetadata = async (context: PlayContext) => {
		await groupsShareAHeight(context);
		await signedOutStars(context);
		await expect(context.canvas.getByText("at protocol", { selector: "strong" })).toBeVisible();
	};

	const { Story } = defineMeta({
		title: "Repo/RepoHeader",
		component: RepoHeader,
		tags: ["autodocs"],
		parameters: { auth: false },
		args: { repo, counts: { stars: 128, issues: 7, pulls: 3, forks: 12 } }
	});
</script>

<Story name="Full metadata" play={fullMetadata} />
<Story
	name="No description or website, still a fork"
	args={{ repo: { ...repo, displayDescription: null, website: undefined, topics: [] } }}
/>
<Story
	name="No metadata at all"
	args={{
		repo: {
			...repo,
			displayDescription: null,
			website: undefined,
			topics: [],
			source: undefined
		}
	}}
/>
<Story name="Many topics" args={{ repo: { ...repo, topics: manyTopics } }} play={topicsExpand} />
<Story name="Not a fork" args={{ repo: { ...repo, source: undefined } }} />

<Story
	name="Long name"
	args={{
		repo: {
			...repo,
			ownerHandle: "qna2.tngl.sh",
			name: "cool-stuff-indeed-mate-its-pretty-fantastic-to-know-that-this-works-"
		}
	}}
/>

<Story name="Large counts" args={{ counts: largeCounts }} />

<!-- signed in the star segment toggles instead of linking to log in -->
<Story
	name="Signed in"
	args={{ viewerStarRkey: null, viewerSubscriptionRkey: null }}
	play={groupsShareAHeight}
	parameters={{ auth: true }}
/>
<Story
	name="Signed in, starred"
	args={{ counts: largeCounts, viewerStarRkey: "3jzstar", viewerSubscriptionRkey: "3lksub" }}
	parameters={{ auth: true }}
/>
<Story
	name="Private, non-member"
	args={{ repo: { ...repo, private: true }, access: accessFor("none") }}
	parameters={{ auth: true }}
	play={privateWithoutFork}
/>
<Story
	name="Private, collaborator"
	args={{
		repo: { ...repo, private: true },
		access: Promise.resolve(accessFor("collaborator")),
		privateReposPreview: true
	}}
	parameters={{ auth: true }}
	play={privateWithFork}
/>
<Story
	name="Private, collaborator without the preview"
	args={{ repo: { ...repo, private: true }, access: accessFor("collaborator") }}
	parameters={{ auth: true }}
	play={privateWithoutFork}
/>
<Story
	name="Private, owner without git"
	args={{
		repo: { ...repo, private: true, git: undefined },
		access: accessFor("owner"),
		privateReposPreview: true
	}}
	parameters={{ auth: true }}
	play={privateWithoutFork}
/>
<Story name="Knot needs an upgrade" args={{ knotInfo: { needsUpgrade: "foster-knot" } }} />
<Story
	name="Knot needs an upgrade, long name"
	args={{
		repo: { ...repo, name: "a-repository-name-long-enough-to-crowd-the-actions-out" },
		knotInfo: { needsUpgrade: "foster-knot" }
	}}
/>
