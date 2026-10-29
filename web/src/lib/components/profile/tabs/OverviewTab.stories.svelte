<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
	import type { ProfileActivityData, RepoCardData } from "#lib/components/profile/types.ts";
	import { activityDays } from "#fixtures/profileActivity.ts";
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

	const repoRefs = (monthsAgo: number, count: number) =>
		Array.from({ length: count }, (_, index) => ({
			repoDid: `did:plc:repo-${monthsAgo}-${index}`,
			ownerHandle: "alice.tngl.sh",
			name: `${["knot", "spindle", "bobbin", "loom"][index % 4]}-${monthsAgo}${index}`,
			forked: index % 3 === 2
		}));
	const issueRefs = (monthsAgo: number, count: number) =>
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
			repo: { repoDid: "did:plc:core", ownerHandle: "tangled.org", name: "core" }
		}));
	const pullRefs = (monthsAgo: number, count: number) =>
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
			repo: { repoDid: "did:plc:core", ownerHandle: "tangled.org", name: "core" }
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
				repos: repoRefs(monthsAgo, month.repos),
				issues: issueRefs(monthsAgo, month.issues),
				pulls: pullRefs(monthsAgo, month.pulls),
				days: activityDays(month, monthsAgo)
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
	play={async ({ canvas, canvasElement }) => {
		await userEvent.click(canvas.getByRole("radio", { name: "Punchcard" }));
		await waitFor(() => expect(canvasElement.querySelector("[data-metric]")).toBeNull());
		const months = canvasElement.querySelectorAll("section ul.sr-only li");
		await expect(months).toHaveLength(6);
		await expect(months[5]).toHaveTextContent(
			"523 commits, 14 pull requests, 3 issues, 1 new repository"
		);
		const today = new Date().toISOString().slice(0, 10);
		const active = activityDays(activityShape[5], 0).map(
			({ day }) => `${today.slice(0, 8)}${String(day).padStart(2, "0")}`
		);
		const dots = [...canvasElement.querySelectorAll<SVGCircleElement>("circle[data-day]")];
		await expect(
			dots
				.filter((dot) => dot.getAttribute("fill")!.includes("success"))
				.map((dot) => dot.dataset.day)
				.filter((day) => day!.startsWith(today.slice(0, 8)))
		).toEqual(active);
		localStorage.removeItem("tangled.activityView");
	}}
/>
