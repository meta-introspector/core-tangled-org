<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import type { CompareData } from "#lib/api/repoCompare.ts";
	import CompareView from "#lib/components/repo/CompareView.svelte";
	import { repo } from "#fixtures/repo.ts";
	import {
		base,
		bobbinUrl,
		installPullFetchMock,
		pullCommits,
		sourceBranch,
		targetBranch,
		targetHead
	} from "#fixtures/pull.ts";

	const compare: CompareData = {
		branches: [
			{ name: targetBranch, hash: targetHead, isDefault: true },
			{ name: sourceBranch, hash: pullCommits[0]!.hash, isDefault: false }
		],
		tags: [],
		base: targetBranch,
		head: sourceBranch,
		baseHead: targetHead,
		headHead: pullCommits[0]!.hash,
		mergeBase: base,
		commits: pullCommits.slice(0, 3),
		error: ""
	};

	const { Story } = defineMeta({
		title: "Repo/CompareView",
		component: CompareView,
		tags: ["autodocs"],
		args: { repo, bobbinUrl, compare },
		beforeEach: installPullFetchMock
	});
</script>

<Story
	name="Empty diff"
	parameters={{ pullFetch: { diff: "empty" } }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText("No change between two revisions.")).toBeVisible();
	}}
/>
