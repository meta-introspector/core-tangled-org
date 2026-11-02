<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import LastCommitPanel from "#lib/components/repo/LastCommitPanel.svelte";
	import { commit as baseCommit } from "#fixtures/commits.ts";

	const commit = { ...baseCommit, subject: "add the repository index", body: "" };

	const { Story } = defineMeta({
		title: "Repo/LastCommitPanel",
		component: LastCommitPanel,
		tags: ["autodocs"],
		args: { ownerHandle: "alice", repoName: "tangled", commit }
	});
</script>

<Story name="Author, subject, time, and hash" />
<Story
	name="Minimal commit metadata"
	args={{ commit: { ...commit, authorName: "", when: "", subject: "update files" } }}
/>
