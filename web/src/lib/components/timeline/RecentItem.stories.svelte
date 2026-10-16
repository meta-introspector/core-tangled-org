<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RecentItem from "#lib/components/timeline/RecentItem.svelte";
	import type { RecentItemData } from "#lib/components/timeline/types.ts";

	const visited = "2025-06-04T09:00:00Z";

	const repo: RecentItemData = {
		kind: "repo",
		visited,
		ownerHandle: "tangled.org",
		ownerDid: "did:plc:3p7ejjxnufohsygt5vbyxb2i",
		name: "core"
	};

	const { Story } = defineMeta({
		title: "Timeline/RecentItem",
		component: RecentItem,
		tags: ["autodocs"],
		args: { item: repo }
	});

	const issue = (open: boolean): RecentItemData => ({
		kind: "issue",
		visited,
		ownerHandle: "tangled.org",
		repoName: "core",
		title: "Knot fails to announce itself after a cold restart",
		issueId: 412,
		open
	});

	const pull = (state: "open" | "completed" | "closed"): RecentItemData => ({
		kind: "pull",
		visited,
		ownerHandle: "alice.tngl.sh",
		repoName: "spindle",
		title: "Add a microvm engine to the pipeline runner",
		pullId: 77,
		state
	});
</script>

<Story name="Repo" />

<Story name="IssueOpen" args={{ item: issue(true) }} />

<Story name="IssueClosed" args={{ item: issue(false) }} />

<Story name="PullOpen" args={{ item: pull("open") }} />

<Story name="PullMerged" args={{ item: pull("completed") }} />

<Story name="PullClosed" args={{ item: pull("closed") }} />
