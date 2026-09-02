<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RepoToolbar from "$lib/components/repo/RepoToolbar.svelte";
	import type { RepoInfo } from "$lib/components/repo/types";

	const repo: RepoInfo = {
		uri: "at://did:plc:repo/sh.tangled.repo.repo/3jzrepo",
		rkey: "3jzrepo",
		name: "tangled",
		ownerDid: "did:plc:owner",
		ownerHandle: "dawn",
		repoDid: "did:plc:repo",
		knot: "knot1.tangled.sh",
		defaultBranch: Promise.resolve("main")
	};

	const { Story } = defineMeta({
		title: "Repo/RepoToolbar",
		component: RepoToolbar,
		tags: ["autodocs"],
		args: {
			repo,
			ref: "main",
			refs: { branches: ["main", "feature/storybook"], tags: ["v1.0.0"], capped: false },
			totalCommits: 42,
			totalBranches: 2,
			totalTags: 1,
			bobbinUrl: "https://bobbin.example.test"
		}
	});
</script>

<Story name="Branch and tag refs" />
<Story name="Detached commit ref" args={{ ref: "0123456789abcdef", totalCommits: 1 }} />
<Story
	name="Repository has no tags"
	args={{ refs: { branches: ["main"], tags: [], capped: false }, totalTags: 0 }}
/>
<Story
	name="Capped ref counts"
	args={{
		refs: { branches: ["main"], tags: ["v1.0.0"], capped: true },
		totalBranches: 100,
		totalTags: 100
	}}
/>
