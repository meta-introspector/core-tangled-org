<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import ProfileActivityPunchcard from "#lib/components/profile/ProfileActivityPunchcard.svelte";
	import type {
		ProfileActivityData,
		ProfileActivityDay,
		ProfileActivityMonth
	} from "#lib/components/profile/types.ts";
	import { activityDays, developerDays, type ActivityTotals } from "#fixtures/profileActivity.ts";

	const now = new Date("2026-10-15T12:00:00Z");

	const month = (
		monthsAgo: number,
		totals: ActivityTotals,
		days: ProfileActivityDay[] = activityDays(totals, monthsAgo, now)
	): ProfileActivityMonth => ({
		monthsAgo,
		commits: totals.commits,
		repos: Array.from({ length: totals.repos }, (_, index) => ({
			repoDid: `did:plc:repo-${monthsAgo}-${index}`,
			ownerHandle: "alice.tngl.sh",
			name: `repo-${monthsAgo}${index}`,
			forked: false
		})),
		issues: Array.from({ length: totals.issues }, (_, index) => ({
			uri: `at://did:plc:alice/sh.tangled.repo.issue/3mi${monthsAgo}${index}`,
			rkey: `3mi${monthsAgo}${index}`,
			title: "Knot mirror drops refs after a force push",
			state: "open" as const,
			repo: { repoDid: "did:plc:core", ownerHandle: "tangled.org", name: "core" }
		})),
		pulls: Array.from({ length: totals.pulls }, (_, index) => ({
			uri: `at://did:plc:alice/sh.tangled.repo.pull/3mp${monthsAgo}${index}`,
			rkey: `3mp${monthsAgo}${index}`,
			title: "Derive activity geometry from the measured width",
			state: "merged" as const,
			repo: { repoDid: "did:plc:core", ownerHandle: "tangled.org", name: "core" }
		})),
		days
	});

	const busy: ProfileActivityData = {
		months: [
			{ commits: 140, repos: 1, issues: 0, pulls: 54 },
			{ commits: 72, repos: 0, issues: 0, pulls: 25 },
			{ commits: 148, repos: 5, issues: 3, pulls: 44 },
			{ commits: 75, repos: 6, issues: 0, pulls: 0 },
			{ commits: 178, repos: 2, issues: 0, pulls: 0 },
			{ commits: 365, repos: 7, issues: 4, pulls: 0 }
		].map((totals, index) => month(5 - index, totals)),
		truncated: false
	};

	const developer: ProfileActivityData = {
		months: Array.from({ length: 6 }, (_, index) => {
			const days = developerDays(5 - index, now);
			const total = (key: keyof ActivityTotals) =>
				days.reduce((sum, day) => sum + day[key], 0);
			return month(
				5 - index,
				{
					commits: total("commits"),
					repos: total("repos"),
					issues: total("issues"),
					pulls: total("pulls")
				},
				days
			);
		}),
		truncated: false
	};

	const sparse: ProfileActivityData = {
		months: [
			month(3, { commits: 4, repos: 1, issues: 0, pulls: 0 }),
			month(0, { commits: 12, repos: 0, issues: 1, pulls: 2 }, [
				{ day: 3, commits: 12, repos: 0, issues: 0, pulls: 2 },
				{ day: 9, commits: 0, repos: 0, issues: 1, pulls: 0 }
			])
		],
		truncated: false
	};

	const openBubble = () => document.querySelector<HTMLElement>(".tooltip-bubble:popover-open");

	const { Story } = defineMeta({
		title: "Profile/ProfileActivityPunchcard",
		component: ProfileActivityPunchcard,
		tags: ["autodocs"],
		args: { activity: busy, now }
	});
</script>

<Story
	name="Busy"
	play={async ({ canvasElement }) => {
		const months = canvasElement.querySelectorAll("ul.sr-only li");
		await expect([...months].map((each) => each.textContent)).toEqual([
			"May: 140 commits, 54 pull requests, 1 new repository",
			"June: 72 commits, 25 pull requests",
			"July: 148 commits, 44 pull requests, 3 issues, 5 new repositories",
			"August: 75 commits, 6 new repositories",
			"September: 178 commits, 2 new repositories",
			"October: 365 commits, 4 issues, 7 new repositories"
		]);
		await expect(
			canvasElement.querySelector("[aria-hidden='true'].border")!.getBoundingClientRect()
				.height
		).toBe(258);
		for (const column of canvasElement.querySelectorAll<HTMLElement>("[data-month]")) {
			const label = column.querySelector("span")!;
			const text =
				label.getBoundingClientRect().left +
				Number.parseFloat(getComputedStyle(label).paddingLeft) +
				Number.parseFloat(getComputedStyle(label).borderLeftWidth);
			await expect(
				text - column.getBoundingClientRect().left - (column.dataset.month === "5" ? 1 : 0)
			).toBeCloseTo(16);
		}
		await expect(canvasElement.querySelectorAll("circle[data-day]")).toHaveLength(
			31 + 30 + 31 + 31 + 30 + 31
		);
	}}
/>

<Story name="Developer" args={{ activity: developer }} />

<Story
	name="Day tooltips"
	args={{ activity: sparse }}
	play={async ({ canvasElement }) => {
		const target = (day: string) =>
			canvasElement.querySelector<HTMLElement>(`span[data-day="${day}"]`)!;
		const dot = (day: string) =>
			canvasElement.querySelector<SVGCircleElement>(`circle[data-day="${day}"]`)!;

		await expect(dot("2026-10-03").getAttribute("fill")).toContain("success");
		await expect(dot("2026-10-02").getAttribute("fill")).not.toContain("success");
		await expect(dot("2026-10-20").getAttribute("fill-opacity")).toBe("0.1");
		for (const day of ["2026-10-20", "2026-10-02", "2026-10-15"]) {
			await expect(canvasElement.querySelector(`span[data-day="${day}"]`)).toBeNull();
		}

		await userEvent.hover(target("2026-10-03"));
		await waitFor(() => expect(openBubble()).toHaveTextContent("Saturday 3rd"));
		await expect(openBubble()).toHaveTextContent("12");
		await expect(openBubble()).toHaveTextContent("2");
		await expect(dot("2026-10-03")).toHaveClass("hovered");

		const glide = performance.now();
		await userEvent.hover(target("2026-10-09"));
		await waitFor(() => expect(openBubble()).toHaveTextContent(/Friday 9th\s*1/));
		await expect(performance.now() - glide).toBeLessThan(300);
		await expect(document.querySelectorAll(".tooltip-bubble:popover-open")).toHaveLength(1);
	}}
/>

<Story
	name="Totals without daily counts"
	args={{
		activity: {
			months: [month(0, { commits: 30, repos: 0, issues: 0, pulls: 0 }, [])],
			truncated: false
		}
	}}
	play={async ({ canvasElement }) => {
		await expect(canvasElement.querySelector("ul.sr-only li:last-child")).toHaveTextContent(
			"October: 30 commits"
		);
		await expect(
			[...canvasElement.querySelectorAll("circle[data-day]")].some((dot) =>
				dot.getAttribute("fill")!.includes("success")
			)
		).toBe(false);
	}}
/>
