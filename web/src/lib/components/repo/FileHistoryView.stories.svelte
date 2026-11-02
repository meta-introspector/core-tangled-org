<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent } from "storybook/test";
	import FileHistoryView from "#lib/components/repo/FileHistoryView.svelte";
	import {
		historyCommit,
		skeletonHistoryCommits
	} from "#lib/components/repo/FileHistoryView.samples.ts";

	const commits = [
		historyCommit(1, "2026-08-29T09:00:00Z"),
		historyCommit(2, "2026-08-22T09:00:00Z"),
		historyCommit(3, "2026-07-30T09:00:00Z"),
		historyCommit(4, "2026-07-14T09:00:00Z"),
		historyCommit(5, "2026-07-02T09:00:00Z")
	];
	const onPageChange = fn();
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const grouped = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("heading", { name: /Version history of/ })).toBeVisible();
		await expect(canvas.getByRole("heading", { name: "August 2026" })).toBeVisible();
		await expect(canvas.getByRole("heading", { name: "July 2026" })).toBeVisible();

		await expect(canvas.getByTitle("src/lib/index.ts")).toBeVisible();
		const view = canvas.getByRole("link", { name: "View file" });
		await expect(view).toHaveAttribute("href", "/alice/tangled/blob/main/src/lib/index.ts");

		await expect(canvas.getAllByRole("button", { name: /^Copy SHA / })).toHaveLength(
			commits.length
		);
	};

	const paged = async ({ canvas }: PlayContext) => {
		const next = canvas.getByRole("button", { name: "Next page" });
		await userEvent.click(next);
		await expect(onPageChange).toHaveBeenCalledWith(2);
	};

	const bodyExpand = async ({ canvas }: PlayContext) => {
		const toggle = canvas.getAllByRole("button", { name: "Toggle commit body" })[0];
		await expect(canvas.queryByText(/a longer explanation/)).toBeNull();
		await userEvent.click(toggle);
		await expect(toggle).toHaveAttribute("aria-expanded", "true");
		await expect(canvas.getAllByText(/a longer explanation/).length).toBeGreaterThan(0);
	};

	const emptyHistory = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("No commits touch this file at main.")).toBeVisible();
		await expect(canvas.queryByRole("navigation", { name: "Pagination" })).toBeNull();
	};

	const { Story } = defineMeta({
		title: "Repo/FileHistoryView",
		component: FileHistoryView,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			ref: "main",
			path: "src/lib/index.ts",
			commits,
			page: 1,
			pageCount: 1,
			onPageChange
		}
	});
</script>

<Story name="Grouped by month" play={grouped} />
<Story name="Skeleton fixture" args={{ commits: skeletonHistoryCommits }} />
<Story name="Paginated" args={{ pageCount: 4 }} play={paged} />
<Story name="Expandable body" play={bodyExpand} />
<Story name="Empty history" args={{ commits: [] }} play={emptyHistory} />
