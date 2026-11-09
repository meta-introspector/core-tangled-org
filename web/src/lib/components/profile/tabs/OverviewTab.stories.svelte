<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
	import type {
		ActivityCommitRepo,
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
			forked: index % 3 === 2
		}));
	const issueRefs = (monthsAgo: number, count: number): ActivityIssue[] =>
		Array.from({ length: count }, (_, index) => ({
			uri: `at://did:plc:alice/sh.tangled.repo.issue/3mi${monthsAgo}${index}`,
			rkey: `3mi${monthsAgo}${index}`,
			title: [
				"Pipeline logs truncate on reconnect",
				"Knot mirror drops refs after force push",
				"Profile activity chart overflows on mobile",
				"Spindle workflow cache is never evicted",
				"OAuth session refresh races on slow networks"
			][index % 5],
			state: index % 3 === 0 ? ("closed" as const) : ("open" as const),
			repo: {
				repoDid: "did:plc:core",
				ownerDid: "did:plc:tangled",
				ownerHandle: "tangled.org",
				name: "core"
			},
			commentCount: (monthsAgo * 5 + index * 3) % 11,
			createdAt: new Date(Date.UTC(2026, 9 - monthsAgo, 24 - index * 3, 10)).toISOString()
		}));
	const pullRefs = (monthsAgo: number, count: number): ActivityPull[] =>
		Array.from({ length: count }, (_, index) => ({
			uri: `at://did:plc:alice/sh.tangled.repo.pull/3mp${monthsAgo}${index}`,
			rkey: `3mp${monthsAgo}${index}`,
			title: [
				"Share form primitives across creation flows",
				"Add org profile page",
				"Normalize organization tabs in the shared layout",
				"Derive activity geometry from measured width",
				"Reuse pinned repository grid across profiles"
			][index % 5],
			state: index % 4 === 3 ? ("open" as const) : ("merged" as const),
			repo: {
				repoDid: "did:plc:core",
				ownerDid: "did:plc:tangled",
				ownerHandle: "tangled.org",
				name: "core"
			},
			commentCount: (monthsAgo * 2 + index * index) % 14,
			createdAt: new Date(Date.UTC(2026, 9 - monthsAgo, 25 - index * 2, 15)).toISOString()
		}));
	const commitSubjects = [
		"Fix knot mirror ref pruning after force push",
		"Stream spindle logs over the event socket",
		"Cache repo language stats per ref",
		"Normalize committer emails before counting"
	];
	const commitRepos = (monthsAgo: number, total: number): ActivityCommitRepo[] =>
		[Math.ceil(total * 0.7), Math.floor(total * 0.3)]
			.filter((commits) => commits > 0)
			.map((commits, index) => ({
				repo: {
					repoDid: `did:plc:commits-${index}`,
					ownerDid: "did:plc:tangled",
					ownerHandle: "tangled.org",
					name: ["core", "spindle"][index]
				},
				commits,
				recent: Array.from({ length: Math.min(commits, 4 - index) }, (_, n) => ({
					sha: `${monthsAgo}${index}${n}`.padEnd(40, "a"),
					subject: commitSubjects[(monthsAgo + index + n) % commitSubjects.length],
					committedAt: new Date(
						Date.UTC(2026, 9 - monthsAgo, 27 - n * 3, 14)
					).toISOString()
				}))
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
				commitRepos: commitRepos(monthsAgo, month.commits),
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
	play={async ({ canvasElement }) => {
		const current = (metric: string) =>
			canvasElement.querySelector(`[data-metric="${metric}"][data-month="5"]`);
		await expect(current("commits")).toHaveTextContent("523 commits");
		await expect(current("repos")).toHaveTextContent("1 new repository");
		await expect(current("issues")).toHaveTextContent("3 issues");
		await expect(current("pulls")).toHaveTextContent("14 pull requests");
	}}
/>
