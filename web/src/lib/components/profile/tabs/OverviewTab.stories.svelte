<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import { activityCommitRepos } from "#storybook/activityCommitRepos.ts";
	import { activityDate } from "#storybook/activityDate.ts";
	import { installFetch } from "#storybook/installFetch.ts";
	import { ticketPreview, ticketPreviewPage } from "#storybook/ticketPreview.ts";
	import OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
	import type {
		ActivityIssue,
		ActivityPull,
		ActivityRepo,
		ProfileActivityData,
		RepoCardData
	} from "#lib/components/profile/types.ts";
	const pinned: RepoCardData[] = Array.from({ length: 6 }, (_, index) => ({
		name: `pinned-${index}`,
		repoDid: `did:plc:repo${index}`,
		ownerHandle: "alice.tngl.sh",
		description: "A representative pinned repository description.",
		createdAt: "2026-08-19T12:00:00Z",
		language: index % 2 === 0 ? "Rust" : "TypeScript",
		stars: 10 + index
	}));
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const repoRefs = (monthsAgo: number, count: number): ActivityRepo[] =>
		Array.from({ length: count }, (_, index) => ({
			repoDid: `did:plc:repo-${monthsAgo}-${index}`,
			ownerDid: "did:plc:alice",
			ownerHandle: "alice.tngl.sh",
			name: `${["knot", "spindle", "bobbin", "loom"][index % 4]}-${monthsAgo}${index}`,
			forked: index % 3 === 2,
			createdAt: activityDate(monthsAgo, index)
		}));
	const issueRefs = (monthsAgo: number, count: number): ActivityIssue[] =>
		Array.from({ length: count }, (_, index) => ({
			uri: `at://did:plc:alice/sh.tangled.repo.issue/${monthsAgo * 100 + index + 1}`,
			rkey: `${monthsAgo * 100 + index + 1}`,
			title: [
				"Pipeline logs truncate on reconnect",
				"Knot mirror drops refs after force push",
				"Profile activity chart overflows on mobile",
				"Spindle workflow cache is never evicted",
				"OAuth session refresh races on slow networks"
			][index % 5],
			state: index % 3 === 0 ? ("closed" as const) : ("open" as const),
			createdAt: activityDate(monthsAgo, index + 1),
			repo: {
				repoDid: "did:plc:core",
				ownerDid: "did:plc:tangled",
				ownerHandle: "tangled.org",
				name: "core"
			}
		}));
	const pullRefs = (monthsAgo: number, count: number): ActivityPull[] =>
		Array.from({ length: count }, (_, index) => ({
			uri: `at://did:plc:alice/sh.tangled.repo.pull/${monthsAgo * 100 + index + 1}`,
			rkey: `${monthsAgo * 100 + index + 1}`,
			title: [
				"Share form primitives across creation flows",
				"Add org profile page",
				"Normalize organization tabs in the shared layout",
				"Derive activity geometry from measured width",
				"Reuse pinned repository grid across profiles"
			][index % 5],
			state: index % 4 === 3 ? ("open" as const) : ("merged" as const),
			createdAt: activityDate(monthsAgo, index + 2),
			repo: {
				repoDid: "did:plc:core",
				ownerDid: "did:plc:tangled",
				ownerHandle: "tangled.org",
				name: "core"
			}
		}));
	const activityShape = [
		{ commits: 341, repos: 2, issues: 4, pulls: 9 },
		{ commits: 187, repos: 0, issues: 2, pulls: 5 },
		{ commits: 412, repos: 1, issues: 6, pulls: 11 },
		{ commits: 96, repos: 0, issues: 1, pulls: 3 },
		{ commits: 268, repos: 3, issues: 5, pulls: 7 },
		{ commits: 523, repos: 1, issues: 3, pulls: 14 }
	];
	const activity: ProfileActivityData = {
		months: activityShape.map((month, index) => {
			const monthsAgo = 5 - index;
			return {
				monthsAgo,
				commits: month.commits,
				commitRepos: activityCommitRepos(monthsAgo, month.commits),
				repos: repoRefs(monthsAgo, month.repos),
				issues: issueRefs(monthsAgo, month.issues),
				pulls: pullRefs(monthsAgo, month.pulls)
			};
		}),
		truncated: true
	};
	const { Story } = defineMeta({
		title: "Profile/OverviewTab",
		component: OverviewTab,
		tags: ["autodocs"],
		args: { pinned, activity, handle: "wren.tngl.sh" }
	});
</script>

<Story
	name="Skeleton fixture"
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("link", { name: "alice.tngl.sh/pinned-0" })).toBeVisible();
	}}
/>

<Story
	name="Own profile"
	args={{ handle: "alice.tngl.sh" }}
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("link", { name: "pinned-0" })).toBeVisible();
		await expect(canvas.queryByRole("link", { name: "alice.tngl.sh/pinned-0" })).toBeNull();
	}}
/>

<Story
	name="Activity integration"
	parameters={ticketPreviewPage}
	beforeEach={() => installFetch(ticketPreview)}
	play={async ({ canvasElement }) => {
		const current = (metric: string) =>
			canvasElement.querySelector(`[data-metric="${metric}"][data-month="5"]`);
		await expect(current("commits")).toHaveTextContent("523 commits");
		await expect(current("repos")).toHaveTextContent("1 new repository");
		await expect(current("issues")).toHaveTextContent("3 issues");
		await expect(current("pulls")).toHaveTextContent("14 pull requests");
	}}
/>
