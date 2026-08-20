<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PullList from "./PullList.svelte";
	import type { PullSummary } from "$lib/components/repo/types";

	const pulls: PullSummary[] = Array.from({ length: 50 }, (_, index) => ({
		uri: `at://did:plc:author/sh.tangled.repo.pull/3pull${index}`,
		rkey: `3pull${index}`,
		title: [
			"Generate skeletons from real pull request cards",
			"Preserve responsive card geometry",
			"Remove handwritten loading placeholders"
		][index % 3],
		state: index % 5 === 0 ? "merged" : index % 7 === 0 ? "closed" : "open",
		authorDid: `did:plc:author${index % 4}`,
		authorHandle: ["dawn.tngl.sh", "alice.example", "bob.example", "carol.example"][index % 4],
		createdAt: "2026-08-19T12:00:00Z",
		commentCount: index % 9
	}));
	const { Story } = defineMeta({
		title: "Repo/Pulls/PullList",
		component: PullList,
		args: { ownerHandle: "tangled.org", repoName: "core", pulls }
	});
</script>

<Story name="Skeleton fixture" />
