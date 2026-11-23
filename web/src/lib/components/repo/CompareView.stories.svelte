<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import type { CompareData } from "#lib/api/repoCompare.ts";
	import CompareView from "#lib/components/repo/CompareView.svelte";
	import { repo } from "#fixtures/repo.ts";
	import {
		base,
		bobbinUrl,
		mockPullFetch,
		pullCommits,
		sourceBranch,
		targetBranch,
		targetHead,
		type PullFetchOptions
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

	const installFetchMock = ({ parameters }: { parameters: Record<string, unknown> }) => {
		const original = window.fetch;
		window.fetch = mockPullFetch((parameters.pullFetch ?? {}) as PullFetchOptions);
		return () => {
			window.fetch = original;
		};
	};

	const { Story } = defineMeta({
		title: "Repo/CompareView",
		component: CompareView,
		tags: ["autodocs"],
		args: { repo, bobbinUrl, compare },
		beforeEach: installFetchMock
	});
</script>

<Story
	name="Empty diff"
	parameters={{ pullFetch: { diff: "empty" } }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText("No change between two revisions.")).toBeVisible();
	}}
/>
