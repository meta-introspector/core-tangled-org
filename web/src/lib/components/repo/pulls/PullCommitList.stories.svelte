<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PullCommitList from "./PullCommitList.svelte";
	import type { ResolvedPathname } from "$app/types";

	const href = (path: string) => path as ResolvedPathname;

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullCommitList",
		component: PullCommitList,
		tags: ["autodocs"],
		args: {
			hrefFor: (commit) => href(`/tangled.org/core/pulls/at%3A%2F%2Fpull/1/${commit.shortHash}`),
			seeAllHref: href("/tangled.org/core/pulls/at%3A%2F%2Fpull/1"),
			seeAll: true,
			activeCommitId: "",
			commits: [
				{
					hash: "9a925efef6a0e6dfcd2d4317b4a1eee8752928b8",
					shortHash: "9a925efe",
					parent: "01117fddd3502c57bc20a65a75a66a4900d5d67d",
					subject: "pulls: log the range between base and head",
					body: "The lexicon walks back from a single ref, so the range is cut\nclient side.",
					authorName: "alice",
					authorEmail: "alice@example.com",
					when: "2025-09-22T10:43:35Z",
					changeId: "kmzwvxqouwxnvzsnvtwyprxlpuoymqrt"
				},
				{
					hash: "01117fddd3502c57bc20a65a75a66a4900d5d67d",
					shortHash: "01117fdd",
					subject: "pulls: version cards",
					body: "",
					authorName: "alice",
					authorEmail: "alice@example.com",
					when: "2025-09-22T10:42:35Z"
				}
			]
		}
	});
</script>

<Story name="SeeAll" />
<Story name="CommitSelected" args={{ seeAll: false, activeCommitId: "9a925efef6a0e6dfcd2d43" }} />
<Story name="Empty" args={{ commits: [] }} />
