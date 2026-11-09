<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import BranchTable from "#lib/components/repo/BranchTable.svelte";
	import type { BranchSummary } from "#lib/components/repo/types.ts";

	const branches: BranchSummary[] = [
		{
			name: "main",
			hash: "0123456789abcdef0123456789abcdef01234567",
			when: "2026-07-28T09:00:00Z",
			isDefault: true,
			message: "merge pull request #42\n\na longer body nobody reads"
		},
		{
			name: "feature/storybook",
			hash: "abcdef0123456789abcdef0123456789abcdef01",
			when: "2026-07-27T09:00:00Z",
			isDefault: false,
			message: "add stories for everything"
		}
	];
	const skeletonBranches: BranchSummary[] = Array.from({ length: 100 }, (_, index) => ({
		...branches[index % branches.length],
		name: index === 0 ? "main" : `feature/branch-${index}`,
		hash: `${String(index).padStart(8, "0")}abcdef0123456789abcdef0123456789`.slice(0, 40),
		isDefault: index === 0
	}));

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const rowsLinkOut = async ({ canvas }: PlayContext) => {
		const treeLinks = canvas.getAllByRole("link", { name: "main" });
		await expect(treeLinks[0]).toHaveAttribute("href", "/alice/tangled/tree/main");
		// the branch name is the row's one link, the hash is plain text
		await expect(canvas.queryByRole("link", { name: "01234567" })).toBeNull();
		await expect(canvas.getAllByText("01234567")[0]).toBeInTheDocument();
		await expect(canvas.getByText("merge pull request #42")).toBeInTheDocument();
		await expect(canvas.queryByText(/a longer body/)).toBeNull();
		await expect(canvas.getAllByText("Default")).toHaveLength(1);
		await expect(canvas.getByRole("heading", { name: "Branches" })).toBeVisible();
	};

	const empty = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("This repository has no branches.")).toBeVisible();
	};

	const { Story } = defineMeta({
		title: "Repo/BranchTable",
		component: BranchTable,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			branches
		}
	});
</script>

<Story name="Branches" play={rowsLinkOut} />
<Story name="Skeleton fixture" args={{ branches: skeletonBranches }} />
<Story name="Empty" args={{ branches: [] }} play={empty} />
