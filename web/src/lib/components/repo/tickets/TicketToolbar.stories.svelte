<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { PlayContext } from "#storybook/play.ts";
	import { expect } from "storybook/test";
	import TicketToolbar from "#lib/components/repo/tickets/TicketToolbar.svelte";

	const tab = (canvas: PlayContext["canvas"], name: RegExp) =>
		canvas.getByRole("link", { name }) as HTMLAnchorElement;

	const queryOf = (link: HTMLAnchorElement) => new URL(link.href).searchParams.get("q");

	const current = (canvas: PlayContext["canvas"]) =>
		canvas
			.queryAllByRole("link")
			.filter((link) => link.getAttribute("aria-current") === "page")
			.map((link) => link.textContent?.replace(/[\d,.k]+/g, "").trim());

	const tabsFollowTheQuery = async ({ canvas }: PlayContext) => {
		await expect(current(canvas)).toEqual(["Closed"]);
		const input = canvas.getByRole("combobox") as HTMLInputElement;
		await expect(input.value).toBe("is:closed label:bug kelp");
		await expect(queryOf(tab(canvas, /open/i))).toBe("is:open label:bug kelp");
		await expect(queryOf(tab(canvas, /closed/i))).toBe("is:closed label:bug kelp");
		await expect(tab(canvas, /open/i).pathname).toBe("/tangled.org/core/issues");
	};

	const noTabForSeveralStates = async ({ canvas }: PlayContext) => {
		await expect(current(canvas)).toEqual([]);
		await expect(queryOf(tab(canvas, /open/i))).toBe("is:open kelp");
	};

	const issuesSayCompleted = async ({ canvas }: PlayContext) => {
		await expect(current(canvas)).toEqual(["Completed"]);
		await expect(queryOf(tab(canvas, /completed/i))).toBe("is:completed label:bug kelp");
		await expect(tab(canvas, /completed/i).pathname).toBe("/tangled.org/core/issues");
	};

	const pullsSayMerged = async ({ canvas }: PlayContext) => {
		await expect(current(canvas)).toEqual(["Merged"]);
		await expect(queryOf(tab(canvas, /merged/i))).toBe("is:merged author:alice.tngl.sh");
		await expect(queryOf(tab(canvas, /closed/i))).toBe("is:closed author:alice.tngl.sh");
		await expect(tab(canvas, /merged/i).pathname).toBe("/tangled.org/core/pulls");
	};

	const countsResolve = async ({ canvas }: PlayContext) => {
		await expect(await canvas.findByText("285")).toBeVisible();
		await expect(await canvas.findByText("128")).toBeVisible();
	};

	const pullCounts = { openCount: 42, closedCount: 17, completedCount: 86 };

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketToolbar",
		component: TicketToolbar,
		tags: ["autodocs"],
		argTypes: {
			query: { control: "text" },
			openCount: { control: "number" },
			closedCount: { control: "number" },
			completedCount: { control: "number" }
		},
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			query: "is:open",
			labels: ["bug", "good first issue"],
			openCount: 285,
			closedCount: 128,
			completedCount: 9
		}
	});
</script>

<Story name="Issues Open" play={countsResolve} />
<Story name="Issues Closed" args={{ query: "is:closed" }} />
<Story
	name="Issues Completed"
	args={{ query: "is:completed label:bug kelp" }}
	play={issuesSayCompleted}
/>
<Story
	name="Tabs follow the query"
	args={{ query: "is:closed label:bug kelp" }}
	play={tabsFollowTheQuery}
/>
<Story
	name="No tab for several states"
	args={{ query: "is:open,closed kelp" }}
	play={noTabForSeveralStates}
/>
<Story name="Pulls Open" args={{ isPull: true, query: "is:open", ...pullCounts }} />
<Story
	name="Pulls Merged"
	args={{
		isPull: true,
		query: "is:merged author:alice.tngl.sh",
		...pullCounts
	}}
	play={pullsSayMerged}
/>
<Story name="Pulls Closed" args={{ isPull: true, query: "is:closed", ...pullCounts }} />
