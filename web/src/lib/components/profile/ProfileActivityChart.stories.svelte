<script module lang="ts">
	import { activityDate } from "#storybook/activityDate.ts";
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, within } from "storybook/test";
	import ProfileActivityChart from "#lib/components/profile/ProfileActivityChart.svelte";
	import { worstCaseActivity } from "#lib/components/profile/ProfileActivityChart.samples.ts";
	import { installFetch } from "#storybook/installFetch.ts";
	import { ticketPreview, ticketPreviewPage } from "#storybook/ticketPreview.ts";
	import type { ProfileActivityData } from "#lib/components/profile/types.ts";

	const owners = {
		tangled: { ownerDid: "did:plc:tangled", ownerHandle: "tangled.org" },
		alice: { ownerDid: "did:plc:alice", ownerHandle: "alice.tngl.sh" },
		eti: { ownerDid: "did:plc:eti", ownerHandle: "eti.tf" },
		oppili: { ownerDid: "did:plc:oppili", ownerHandle: "oppi.li" }
	};
	const repos = [
		{ repoDid: "did:plc:core", ...owners.tangled, name: "core" },
		{ repoDid: "did:plc:spindle", ...owners.tangled, name: "spindle" },
		{ repoDid: "did:plc:hop", ...owners.eti, name: "hop" },
		{ repoDid: "did:plc:watcher", ...owners.eti, name: "watcher" },
		{ repoDid: "did:plc:knot-docker", ...owners.oppili, name: "knot-docker" }
	];
	const issueTitles = [
		"Pipeline logs truncate on reconnect",
		"Knot mirror drops refs after a force push",
		"Activity chart overflows on narrow screens",
		"Spindle workflow cache is never evicted",
		"OAuth session refresh races on slow networks",
		"Blob view loses scroll position on back navigation",
		"Watcher misses pushes to protected branches",
		"Label picker ignores keyboard focus"
	];
	const pullTitles = [
		"Add org profile page",
		"Share form primitives across creation flows",
		"Normalize organization tabs in the shared layout",
		"Derive activity geometry from the measured width",
		"Reuse the pinned repository grid across profiles",
		"Stream spindle logs over server-sent events",
		"Retry knot handshakes with exponential backoff",
		"Render markdown tables with sticky headers",
		"Cache avatar lookups per session",
		"Support signed commits in the commit view"
	];
	const newRepos = ["dotfiles", "tangled-cli", "lexicon-viewer", "knot-docker", "blog"];
	const commitSubjects = [
		"Fix ref sync when the default branch is renamed",
		"Batch avatar lookups in the profile hovercard",
		"Bump jacquard to 0.9 and regenerate lexicons",
		"Drop the legacy knotserver handshake",
		"Render empty states for repos without commits",
		"Use the shared Tag component in the branch table",
		"Cache commit stats per actor for thirty seconds",
		"Handle force pushes in the mirror resync",
		"Move pipeline log streaming onto server-sent events",
		"Tighten the activity chart hit areas",
		"Add a retry budget to spindle workflow runs",
		"Normalize committer emails before counting",
		"Show signed commit badges in the log",
		"Split the repo settings form into sections",
		"Escape markdown in issue titles",
		"Prune seen commits older than two years"
	];
	const sha = (seed: number) => {
		let state = (seed * 2654435761) >>> 0;
		return Array.from({ length: 40 }, () => {
			state = (state * 1664525 + 1013904223) >>> 0;
			return (state >>> 28).toString(16);
		}).join("");
	};
	const commitRepos = (monthsAgo: number, total: number) => {
		const counts = [Math.round(total * 0.62), Math.round(total * 0.27), 3];
		counts.push(total - counts.reduce((sum, count) => sum + count, 0));
		const shown = [8, 5, 3, 4];
		return counts.map((commits, n) => ({
			repo: pick(repos, monthsAgo + n),
			commits,
			recent: Array.from({ length: Math.min(commits, shown[n]) }, (_, k) => ({
				sha: sha(monthsAgo * 1000 + n * 100 + k + 1),
				subject: pick(commitSubjects, monthsAgo * 5 + n * 3 + k),
				committedAt: new Date(
					Date.UTC(2026, 9 - monthsAgo, 28 - k * 2 - n, 14)
				).toISOString()
			}))
		}));
	};
	const pick = <T,>(list: T[], seed: number) => list[seed % list.length];
	const shape = [
		{ commits: 341, repos: 2, issues: 4, pulls: 9 },
		{ commits: 187, repos: 0, issues: 2, pulls: 5 },
		{ commits: 412, repos: 1, issues: 6, pulls: 11 },
		{ commits: 96, repos: 0, issues: 1, pulls: 3 },
		{ commits: 268, repos: 3, issues: 5, pulls: 7 },
		{ commits: 523, repos: 1, issues: 3, pulls: 14 }
	];
	const activity: ProfileActivityData = {
		months: shape.map((month, index) => {
			const monthsAgo = 5 - index;
			return {
				monthsAgo,
				commits: month.commits,
				commitRepos: commitRepos(monthsAgo, month.commits),
				repos: Array.from({ length: month.repos }, (_, n) => {
					const name = pick(newRepos, monthsAgo + n);
					return {
						repoDid: `did:plc:new-${monthsAgo}-${n}`,
						...(n % 2 === 1 ? owners.oppili : owners.alice),
						name,
						forked: n % 2 === 1,
						...(n % 2 === 1
							? {
									forkedFrom: {
										repoDid: `did:plc:upstream-${monthsAgo}-${n}`,
										...owners.tangled,
										name
									}
								}
							: {}),
						createdAt: activityDate(monthsAgo, n)
					};
				}),
				issues: Array.from({ length: month.issues }, (_, n) => ({
					uri: `at://did:plc:alice/sh.tangled.repo.issue/${monthsAgo * 100 + n + 1}`,
					rkey: `${monthsAgo * 100 + n + 1}`,
					title: pick(issueTitles, monthsAgo * 3 + n),
					state: n % 3 === 2 ? ("closed" as const) : ("open" as const),
					repo: pick(repos, monthsAgo + n * 2),
					createdAt: activityDate(monthsAgo, n + 1)
				})),
				pulls: Array.from({ length: month.pulls }, (_, n) => ({
					uri: `at://did:plc:alice/sh.tangled.repo.pull/${monthsAgo * 100 + n + 1}`,
					rkey: `${monthsAgo * 100 + n + 1}`,
					title: pick(pullTitles, monthsAgo * 2 + n),
					state:
						n % 5 === 4
							? ("closed" as const)
							: n % 3 === 1
								? ("open" as const)
								: ("merged" as const),
					repo: pick(repos, (n * n + monthsAgo) % 4),
					createdAt: activityDate(monthsAgo, n + 2)
				}))
			};
		}),
		truncated: false
	};

	const showAllTickets = async (region: HTMLElement, kind: string) => {
		const body = region.querySelector<HTMLElement>(`[id$="-${kind}"]`)!;
		for (const more of within(body).queryAllByRole("button", { name: /^Show \d+ more$/ })) {
			await userEvent.click(more);
		}
	};

	const { Story } = defineMeta({
		title: "Profile/ProfileActivityChart",
		component: ProfileActivityChart,
		tags: ["autodocs"],
		args: { activity },
		parameters: ticketPreviewPage,
		beforeEach: () => installFetch(ticketPreview)
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		await expect(canvasElement.querySelectorAll("[data-line]")).toHaveLength(4);
	}}
/>

<Story
	name="Month details"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const [first] = canvas.getAllByRole("button", { pressed: false });
		await userEvent.click(first);
		await expect(first).toHaveAttribute("aria-pressed", "true");
		const region = canvas.getByRole("region");
		await expect(region).not.toHaveAttribute("inert");
		await userEvent.click(within(region).getByRole("button", { name: /pull requests/ }));
		await showAllTickets(region, "pulls");
		await expect(region.querySelectorAll(`[id$="-pulls"] a[href*="/pulls/"]`)).toHaveLength(
			activity.months[0].pulls.length
		);
	}}
/>

<Story
	name="Data point opens its section"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const point = canvasElement.querySelector('[data-metric="commits"][data-month="0"]');
		await userEvent.click(point!.querySelector("span.pointer-events-auto")!);
		const region = canvas.getByRole("region");
		await expect(region).not.toHaveAttribute("inert");
		await expect(region.querySelector('[aria-controls$="-commits"]')).toHaveAttribute(
			"aria-expanded",
			"true"
		);
		await expect(region.querySelectorAll('[id$="-commits"] a')).toHaveLength(
			activity.months[0].commitRepos.length
		);
		await expect(within(region).getByRole("button", { name: /pull requests/ })).toHaveAttribute(
			"aria-expanded",
			"false"
		);
	}}
/>

<Story
	name="Worst case"
	args={{ activity: worstCaseActivity }}
	play={async ({ canvasElement }) => {
		await expect(canvasElement.querySelectorAll("[data-line]")).toHaveLength(4);
		const columns = canvasElement.querySelectorAll<HTMLElement>("button[aria-pressed]");
		await userEvent.click(columns[columns.length - 1]);
		const region = canvasElement.querySelector<HTMLElement>('[role="region"]')!;
		await expect(region).not.toHaveAttribute("inert");
		const pullsToggle = region.querySelector<HTMLElement>('[aria-controls$="-pulls"]')!;
		await userEvent.click(pullsToggle);
		await expect(pullsToggle).toHaveAttribute("aria-expanded", "true");
		await showAllTickets(region, "pulls");
		await expect(region.querySelectorAll(`[id$="-pulls"] a[href*="/pulls/"]`)).toHaveLength(
			worstCaseActivity.months.at(-1)!.pulls.length
		);
	}}
/>
