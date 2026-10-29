<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import ProfileActivity from "#lib/components/profile/ProfileActivity.svelte";
	import { activityView } from "#lib/components/profile/activityView.svelte.ts";
	import type { ProfileActivityData } from "#lib/components/profile/types.ts";
	import { developerDays } from "#fixtures/profileActivity.ts";

	const now = new Date("2026-10-15T12:00:00Z");

	const activity: ProfileActivityData = {
		months: Array.from({ length: 6 }, (_, index) => {
			const monthsAgo = 5 - index;
			const days = developerDays(monthsAgo, now);
			return {
				monthsAgo,
				commits: days.reduce((sum, day) => sum + day.commits, 0),
				repos: [],
				issues: [],
				pulls: [],
				days
			};
		}),
		truncated: false
	};

	const { Story } = defineMeta({
		title: "Profile/ProfileActivity",
		component: ProfileActivity,
		tags: ["autodocs"],
		args: { activity, now },
		beforeEach: () => {
			localStorage.removeItem("tangled.activityView");
			activityView.current = "chart";
			activityView.animated = false;
		}
	});
</script>

<Story
	name="Switch views"
	play={async ({ canvas, canvasElement }) => {
		const punchcard = canvas.getByRole("radio", { name: "Punchcard" });
		const chart = canvas.getByRole("radio", { name: "Chart" });
		await expect(chart).toHaveAttribute("aria-checked", "true");
		await expect(canvasElement.querySelector("[data-metric]")).not.toBeNull();
		await expect(canvasElement.querySelector("circle[data-day]")).toBeNull();

		const thumb = canvas.getByRole("radiogroup", { name: "Activity view" }).firstElementChild!;
		await waitFor(() => expect(getComputedStyle(thumb).opacity).toBe("1"));
		const before = (thumb as HTMLElement).style.translate;

		await userEvent.click(punchcard);
		await expect(punchcard).toHaveAttribute("aria-checked", "true");
		await waitFor(() => expect((thumb as HTMLElement).style.translate).not.toBe(before));
		await expect(canvasElement.querySelector("[data-metric]")).not.toBeNull();
		await expect(canvasElement.querySelector("circle[data-day]")).not.toBeNull();
		await waitFor(() => expect(canvasElement.querySelector("[data-metric]")).toBeNull());
		await expect(localStorage.getItem("tangled.activityView")).toBe("punchcard");

		await userEvent.click(chart);
		await waitFor(() => expect(canvasElement.querySelector("circle[data-day]")).toBeNull());
		await expect(canvasElement.querySelector("[data-metric]")).not.toBeNull();
		await expect(localStorage.getItem("tangled.activityView")).toBeNull();
	}}
/>

<Story
	name="Remembered punchcard"
	beforeEach={() => {
		localStorage.setItem("tangled.activityView", "punchcard");
	}}
	play={async ({ canvas, canvasElement }) => {
		await waitFor(() =>
			expect(canvas.getByRole("radio", { name: "Punchcard" })).toHaveAttribute(
				"aria-checked",
				"true"
			)
		);
		await expect(canvasElement.querySelector("circle[data-day]")).not.toBeNull();
		await expect(canvasElement.querySelector("[data-metric]")).toBeNull();
	}}
/>

<Story
	name="Chart on a phone"
	play={async ({ canvas, canvasElement }) => {
		canvasElement.style.width = "380px";
		await expect(canvas.getByRole("radio", { name: "Chart" })).toHaveAttribute(
			"aria-checked",
			"true"
		);
		const scroller = await waitFor(() => {
			const node = canvasElement.querySelector<HTMLElement>(".overflow-x-auto");
			expect(node).not.toBeNull();
			return node!;
		});
		await waitFor(() => expect(scroller.scrollWidth).toBeGreaterThan(scroller.clientWidth));
		const revealedMonths = () =>
			[
				...new Set(
					[...canvasElement.querySelectorAll<HTMLElement>("[data-metric]")]
						.filter((item) => !item.querySelector(".opacity-0"))
						.map((item) => item.dataset.month)
				)
			].sort();
		await waitFor(() => expect(revealedMonths()).toEqual(["4", "5"]));

		const columns = [
			...canvasElement.querySelectorAll<HTMLElement>("[data-metric][data-month]")
		];
		const centre = (month: string) => {
			const item = columns.find((each) => each.dataset.month === month)!;
			return item.offsetLeft + 60;
		};
		for (const month of ["3", "2", "1"]) {
			scroller.scrollLeft = centre(month) - scroller.clientWidth / 2;
			await waitFor(() => expect(revealedMonths()).toEqual([month, "5"]));
		}

		scroller.scrollLeft = 20;
		await waitFor(() => expect(revealedMonths()).toEqual(["1", "5"]));
		scroller.scrollLeft = 0;
		await waitFor(() => expect(revealedMonths()).toEqual(["0", "5"]));
	}}
/>

<Story
	name="No activity"
	args={{ activity: { months: [], truncated: false } }}
	play={async ({ canvas }) => {
		await expect(canvas.getByText("This user does not have any activity yet.")).toBeVisible();
		await expect(canvas.getByTestId("emptyState").getBoundingClientRect().height).toBe(258);
		await expect(canvas.queryByRole("radiogroup")).toBeNull();
	}}
/>
