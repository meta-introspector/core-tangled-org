<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, within } from "storybook/test";
	import ProfileActivityChart from "#lib/components/profile/ProfileActivityChart.svelte";
	import DatasetToggle from "#storybook/DatasetToggle.svelte";
	import {
		hugeActivity,
		oneActivity,
		worstActivity
	} from "#fixtures/profileActivityWorstCase.ts";
	import type { ActivityRepoRef, ProfileActivityData } from "#lib/components/profile/types.ts";

	const owners = {
		tangled: { ownerDid: "did:plc:tangled", ownerHandle: "tangled.org" },
		alice: { ownerDid: "did:plc:alice", ownerHandle: "alice.tngl.sh" },
		eti: { ownerDid: "did:plc:eti", ownerHandle: "eti.tf" },
		oppili: { ownerDid: "did:plc:oppili", ownerHandle: "oppi.li" }
	} satisfies Record<string, Pick<ActivityRepoRef, "ownerDid" | "ownerHandle">>;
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
		"Activity chart overflows on narrow screens"
	];
	const pullTitles = [
		"Add org profile page",
		"Derive activity geometry from the measured width",
		"Stream spindle logs over server-sent events"
	];
	const newRepos = ["dotfiles", "tangled-cli", "blog"];
	const descriptions: Record<string, string> = {
		dotfiles: "NixOS and home-manager configuration for every machine I use",
		"tangled-cli": "Command-line client for browsing repos, issues and pulls on Tangled"
	};
	const commitSubjects = [
		"Fix ref sync when the default branch is renamed",
		"Batch avatar lookups in the profile hovercard",
		"Handle force pushes in the mirror resync",
		"Normalize committer emails before counting"
	];
	const commitRepos = (monthsAgo: number, total: number) => {
		const counts = [Math.round(total * 0.62), Math.round(total * 0.27)];
		counts.push(Math.min(3, total - counts[0] - counts[1]));
		counts.push(total - counts.reduce((sum, count) => sum + count, 0));
		const shown = [8, 5, 3, 4];
		return counts
			.map((commits, n) => ({
				repo: pick(repos, monthsAgo + n),
				commits,
				recent: Array.from({ length: Math.min(commits, shown[n]) }, (_, k) => ({
					sha: `${monthsAgo}${n}${k}`.padEnd(40, "a"),
					subject: pick(commitSubjects, monthsAgo * 5 + n * 3 + k)
				}))
			}))
			.filter((entry) => entry.commits > 0);
	};
	const pick = <T,>(list: T[], seed: number) => list[seed % list.length];

	type MonthShape = { commits: number; repos: number; issues: number; pulls: number };
	const quiet: MonthShape = { commits: 0, repos: 0, issues: 0, pulls: 0 };
	const activityFrom = (shape: MonthShape[]): ProfileActivityData => ({
		months: shape.map((month, index) => {
			const monthsAgo = 5 - index;
			const committed = commitRepos(monthsAgo, month.commits);
			return {
				monthsAgo,
				commits: month.commits,
				commitRepoCount: committed.length,
				commitRepos: committed,
				repos: Array.from({ length: month.repos }, (_, n) => {
					const name = pick(newRepos, monthsAgo + n);
					return {
						repoDid: `did:plc:new-${monthsAgo}-${n}`,
						...(n % 2 === 1 ? owners.oppili : owners.alice),
						name,
						forked: n % 2 === 1,
						description: descriptions[name]
					};
				}),
				issues: Array.from({ length: month.issues }, (_, n) => ({
					uri: `at://did:plc:alice/sh.tangled.repo.issue/3mi${monthsAgo}${n}`,
					rkey: `3mi${monthsAgo}${n}`,
					title: pick(issueTitles, monthsAgo * 3 + n),
					state: n % 3 === 2 ? ("closed" as const) : ("open" as const),
					repo: pick(repos, monthsAgo + n * 2),
					commentCount: (monthsAgo * 7 + n * 5) % 13,
					createdAt: new Date(
						Date.UTC(2026, 9 - monthsAgo, 26 - ((n * 3) % 24), 9 + (n % 8))
					).toISOString()
				})),
				pulls: Array.from({ length: month.pulls }, (_, n) => ({
					uri: `at://did:plc:alice/sh.tangled.repo.pull/3mp${monthsAgo}${n}`,
					rkey: `3mp${monthsAgo}${n}`,
					title: pick(pullTitles, monthsAgo * 2 + n),
					state:
						n % 5 === 4
							? ("closed" as const)
							: n % 3 === 1
								? ("open" as const)
								: ("completed" as const),
					repo: pick(repos, (n * n + monthsAgo) % 4),
					commentCount: (monthsAgo * 3 + n * n) % 17,
					createdAt: new Date(
						Date.UTC(2026, 9 - monthsAgo, 27 - ((n * 2) % 25), 11 + (n % 9))
					).toISOString()
				}))
			};
		}),
		truncated: false
	});

	const activity = activityFrom([
		{ commits: 341, repos: 2, issues: 4, pulls: 9 },
		{ commits: 187, repos: 0, issues: 2, pulls: 5 },
		{ commits: 412, repos: 1, issues: 6, pulls: 11 },
		{ commits: 96, repos: 0, issues: 1, pulls: 3 },
		{ commits: 268, repos: 3, issues: 5, pulls: 7 },
		{ commits: 523, repos: 1, issues: 3, pulls: 14 }
	]);
	const veryActive = activityFrom([
		{ commits: 2184, repos: 6, issues: 31, pulls: 48 },
		{ commits: 2730, repos: 4, issues: 27, pulls: 62 },
		{ commits: 1912, repos: 9, issues: 44, pulls: 39 },
		{ commits: 3105, repos: 5, issues: 38, pulls: 71 },
		{ commits: 2467, repos: 7, issues: 29, pulls: 55 },
		{ commits: 2893, repos: 8, issues: 47, pulls: 66 }
	]);
	const onlyCommits = activityFrom(
		[214, 388, 176, 451, 302, 367].map((commits) => ({ ...quiet, commits }))
	);
	const inactive = activityFrom(Array.from({ length: 6 }, () => quiet));
	const sparse = {
		...activity,
		months: activity.months.filter((month) => month.monthsAgo === 4 || month.monthsAgo === 1)
	};

	const twoMonthsAgo = (() => {
		const now = new Date();
		return new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() - 2, 1))
			.toISOString()
			.slice(0, 7);
	})();

	const datasets = {
		demo: activity,
		worst: worstActivity,
		one: oneActivity,
		huge: hugeActivity,
		empty: { months: [], truncated: false }
	} satisfies Record<string, ProfileActivityData>;
	type DatasetName = keyof typeof datasets;
	const datasetOptions: { value: DatasetName; label: string }[] = [
		{ value: "demo", label: "Demo data" },
		{ value: "worst", label: "Worst case" },
		{ value: "one", label: "One" },
		{ value: "huge", label: "Huge" },
		{ value: "empty", label: "Empty" }
	];

	const { Story } = defineMeta({
		title: "Profile/ProfileActivityChart",
		component: ProfileActivityChart,
		tags: ["autodocs"],
		args: { activity }
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		await expect(canvasElement.querySelectorAll("[data-line]")).toHaveLength(4);
	}}
/>

<Story
	name="Month from the URL"
	parameters={{
		sveltekit_experimental: {
			state: {
				page: { url: new URL(`http://localhost/?month=${twoMonthsAgo}&section=pulls`) }
			}
		}
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const months = canvas.getAllByRole("button", { name: / activity$/ });
		await expect(months[3]).toHaveAttribute("aria-pressed", "true");
		const region = canvas.getByRole("region");
		await expect(region).not.toHaveAttribute("inert");
		await expect(
			within(region).getByRole("button", { name: /pull requests in/ })
		).toHaveAttribute("aria-expanded", "true");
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
		const month = activity.months[0];
		const sections = [...region.querySelectorAll("ol > li")];
		const points = [
			...canvasElement.querySelectorAll<HTMLElement>('[data-metric][data-month="0"]')
		].toSorted((a, b) => parseFloat(a.style.top) - parseFloat(b.style.top));
		await expect(sections.map((section) => section.id.split("-").at(-2))).toEqual(
			points.map((point) => point.dataset.metric)
		);
		const pulls = within(region).getByRole("button", { name: /pull requests in/ });
		await expect(pulls).toHaveAttribute("aria-expanded", "false");
		await userEvent.click(pulls);
		await expect(pulls).toHaveAttribute("aria-expanded", "true");
		await expect(region.querySelectorAll(`[id$="-pulls"] a[href*="/pulls/"]`)).toHaveLength(
			month.pulls.length
		);
		await userEvent.click(within(region).getByRole("button", { name: /commits in/ }));
		await expect(region.querySelectorAll('[id$="-commits"] a[href*="/commit/"]')).toHaveLength(
			month.commitRepos.reduce((sum, entry) => sum + entry.recent.length, 0)
		);
	}}
/>

<Story
	name="Data point opens its section"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(
			canvasElement.querySelector('[data-metric="issues"][data-month="0"]')!
		);
		const region = canvas.getByRole("region");
		await expect(region).not.toHaveAttribute("inert");
		await expect(within(region).getByRole("button", { name: /issues in/ })).toHaveAttribute(
			"aria-expanded",
			"true"
		);
		await expect(within(region).getByRole("button", { name: /commits in/ })).toHaveAttribute(
			"aria-expanded",
			"false"
		);
		await userEvent.click(
			canvasElement.querySelector('[data-metric="issues"][data-month="0"]')!
		);
		await expect(within(region).getByRole("button", { name: /issues in/ })).toHaveAttribute(
			"aria-expanded",
			"false"
		);
	}}
/>

<Story
	name="Quiet month"
	args={{
		activity: {
			...activity,
			months: activity.months.map((month, index) =>
				index === 0
					? {
							...month,
							commits: 0,
							commitRepoCount: 0,
							commitRepos: [],
							repos: [],
							issues: []
						}
					: month
			)
		}
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getAllByRole("button", { pressed: false })[0]);
		const region = canvas.getByRole("region");
		await expect(region.querySelectorAll("ol > li")).toHaveLength(1);
		await expect(region.querySelector('[id$="-pulls"]')).toBeInTheDocument();
	}}
/>

<Story
	name="Hovering a count highlights its line"
	play={async ({ canvasElement }) => {
		const line = (metric: string) => canvasElement.querySelector(`[data-line="${metric}"]`)!;
		for (const point of canvasElement.querySelectorAll("[data-metric]"))
			await expect(point).toHaveTextContent(/\d/);
		await expect(line("pulls")).toHaveAttribute("stroke-opacity", "0.25");
		const count = canvasElement.querySelector('[data-metric="pulls"][data-month="2"]')!;
		await userEvent.hover(count);
		await expect(line("pulls")).toHaveAttribute("stroke-opacity", "0.9");
		await expect(line("commits")).toHaveAttribute("stroke-opacity", "0.08");
		await expect(count).toHaveClass("text-foreground-default");
		await expect(
			canvasElement.querySelector('[data-metric="commits"][data-month="2"]')
		).toHaveClass("text-foreground-subtle");
		await userEvent.unhover(count);
		await expect(line("pulls")).toHaveAttribute("stroke-opacity", "0.25");
	}}
/>

<Story
	name="Older month takes the active look"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const months = canvas.getAllByRole("button", { name: / activity$/ });
		const current = months.at(-1)!;
		await expect(within(current).getByText(/./)).toHaveClass("text-foreground-default");
		await userEvent.click(months[0]);
		await expect(within(months[0]).getByText(/./)).toHaveClass("text-foreground-default");
		await expect(within(current).getByText(/./)).toHaveClass("text-foreground-muted");
		await expect(
			canvasElement.querySelector('[data-metric="commits"][data-month="5"]')
		).toHaveClass("text-foreground-default");
	}}
/>

<Story
	name="Very active"
	args={{ activity: veryActive }}
	play={async ({ canvasElement }) => {
		await expect(
			canvasElement.querySelector('[data-metric="pulls"][data-month="5"]')
		).toHaveTextContent("66 pull requests");
	}}
/>

<Story
	name="Only commits"
	args={{ activity: onlyCommits }}
	play={async ({ canvasElement }) => {
		for (const metric of ["pulls", "repos", "issues"])
			await expect(
				canvasElement.querySelector(`[data-metric="${metric}"][data-month="5"]`)
			).toHaveTextContent(/^0 /);
	}}
/>

<Story
	name="Inactive"
	args={{ activity: inactive }}
	play={async ({ canvasElement }) => {
		await expect(canvasElement.querySelectorAll("[data-line]")).toHaveLength(4);
		await expect(
			canvasElement.querySelector('[data-metric="commits"][data-month="5"]')
		).toHaveTextContent("0 commits");
	}}
/>

<Story
	name="Missing months"
	args={{ activity: sparse }}
	play={async ({ canvasElement }) => {
		await expect(
			canvasElement.querySelector('[data-metric="commits"][data-month="5"]')
		).toHaveTextContent("0 commits");
	}}
/>

<Story
	name="Empty"
	args={{ activity: { months: [], truncated: false } }}
	play={async ({ canvasElement }) => {
		await expect(
			within(canvasElement).getByText("This user does not have any activity yet.")
		).toBeVisible();
	}}
/>

<Story
	name="Truncated"
	args={{ activity: { ...activity, truncated: true } }}
	play={async ({ canvasElement }) => {
		await expect(
			within(canvasElement).getByText("Some older activity is not shown.")
		).toBeVisible();
	}}
/>

<Story
	name="Datasets"
	globals={{ a11y: { manual: true } }}
	args={{ dataset: "worst" } as never}
	argTypes={{
		dataset: { control: "inline-radio", options: datasetOptions.map(({ value }) => value) }
	} as never}
>
	{#snippet template(args, context)}
		{@const name = ((args as { dataset?: DatasetName }).dataset ?? "worst") as DatasetName}
		{#key name}
			<ProfileActivityChart activity={datasets[name]} />
		{/key}
		<DatasetToggle storyId={context.id} arg="dataset" value={name} options={datasetOptions} />
	{/snippet}
</Story>
