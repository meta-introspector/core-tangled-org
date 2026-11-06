<script lang="ts">
	import CommitCard from "#lib/components/repo/CommitCard.svelte";
	import type { CommitSummary } from "#lib/components/repo/types.ts";
	import type { CommitStatuses } from "#lib/api/commitStatuses.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		commits: CommitSummary[];
		tagsByCommit?: Record<string, string[]>;
		pipelineStatuses?: Promise<CommitStatuses | undefined>;
	}

	let { ownerHandle, repoName, commits, tagsByCommit, pipelineStatuses }: Props = $props();

	const changeIds = $derived(commits.flatMap(({ changeId }) => (changeId ? [changeId] : [])));
</script>

<div class="flex flex-col gap-sm">
	{#each commits as commit (commit.hash)}
		<CommitCard
			{ownerHandle}
			{repoName}
			{commit}
			{changeIds}
			{tagsByCommit}
			{pipelineStatuses}
		/>
	{/each}
</div>
