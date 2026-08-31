<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent } from "storybook/test";
	import FileHistoryView from "./FileHistoryView.svelte";
	import type { CommitSummary } from "./types";

	const commit = (index: number, when: string): CommitSummary => ({
		hash: `${String(index).padStart(8, "0")}56789abcdef0123456789abcdef01234567`.slice(0, 40),
		shortHash: String(index).padStart(8, "0"),
		subject: `commit number ${index}`,
		body: index === 1 ? "a longer explanation hidden behind the disclosure." : "",
		authorName: "dawn",
		authorEmail: "dawn@tangled.org",
		when
	});

	// two months so the grouping shows, newest first like the log itself
	const commits = [
		commit(1, "2026-08-29T09:00:00Z"),
		commit(2, "2026-08-22T09:00:00Z"),
		commit(3, "2026-07-30T09:00:00Z"),
		commit(4, "2026-07-14T09:00:00Z"),
		commit(5, "2026-07-02T09:00:00Z")
	];
	const skeletonCommits = Array.from({ length: 10 }, (_, index) =>
		commit(index + 1, "2026-08-28T09:00:00Z")
	);
	const onPageChange = fn();
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const grouped = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("heading", { name: /Version history of/ })).toBeVisible();
		await expect(canvas.getByRole("heading", { name: "August 2026" })).toBeVisible();
		await expect(canvas.getByRole("heading", { name: "July 2026" })).toBeVisible();

		const path = canvas.getByRole("link", { name: "src/lib/index.ts" });
		await expect(path).toHaveAttribute("href", "/dawn/tangled/blob/main/src/lib/index.ts");

		// desktop and mobile rows each render the sha cluster
		await expect(canvas.getAllByTitle("Copy SHA")).toHaveLength(commits.length * 2);
		const chip = canvas.getAllByRole("link", { name: commits[0].shortHash })[0];
		await expect(chip).toHaveAttribute("href", `/dawn/tangled/commit/${commits[0].hash}`);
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
			ownerHandle: "dawn",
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
<Story name="Skeleton fixture" args={{ commits: skeletonCommits }} />
<Story name="Paginated" args={{ pageCount: 4 }} play={paged} />
<Story name="Expandable body" play={bodyExpand} />
<Story name="Empty history" args={{ commits: [] }} play={emptyHistory} />
