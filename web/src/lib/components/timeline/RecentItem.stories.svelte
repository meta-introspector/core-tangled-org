<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RecentItem from "#lib/components/timeline/RecentItem.svelte";
	import type { RecentItemData } from "#lib/components/timeline/types.ts";
	import { tangled } from "#fixtures/identities.ts";

	const visited = "2025-06-04T09:00:00Z";

	const repo: RecentItemData = {
		kind: "repo",
		visited,
		ownerHandle: tangled.handle,
		ownerDid: tangled.did,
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
		rkey: "412",
		open
	});

	const pull = (state: "open" | "completed" | "closed"): RecentItemData => ({
		kind: "pull",
		visited,
		ownerHandle: "alice.tngl.sh",
		repoName: "spindle",
		title: "Add a microvm engine to the pipeline runner",
		rkey: "77",
		state
	});
</script>

<Story name="Repo" />

<Story name="Issue open" args={{ item: issue(true) }} />

<Story name="Issue closed" args={{ item: issue(false) }} />

<Story name="Pull open" args={{ item: pull("open") }} />

<Story name="Pull merged" args={{ item: pull("completed") }} />

<Story name="Pull closed" args={{ item: pull("closed") }} />
