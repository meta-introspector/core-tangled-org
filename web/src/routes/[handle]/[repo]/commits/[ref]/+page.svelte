<script lang="ts">
	import { liveCommitStatuses } from "#lib/api/liveCommitStatuses.svelte.ts";
	import { Skeleton } from "skullet/svelte";
	import { skeletonCommits } from "#lib/components/repo/CommitLogView.samples.ts";
	import CommitLogView from "#lib/components/repo/CommitLogView.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import { gotoPage } from "#lib/pagination.svelte.ts";

	let { data } = $props();

	const pipelineStatuses = liveCommitStatuses(() =>
		Promise.all([data.repo, data.commits]).then(([repo, commits]) => ({
			repo,
			shas: commits.map((commit) => commit.hash)
		}))
	);
</script>

<Pending>
	{#snippet skeleton()}
		<Skeleton loading>
			<CommitLogView
				ownerHandle=""
				repoName=""
				ref=""
				commits={skeletonCommits}
				page={1}
				pageCount={5}
			/>
		</Skeleton>
	{/snippet}
	{@const repo = await data.repo}
	{@const commits = await data.commits}
	<CommitLogView
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		ref={data.ref}
		{commits}
		tagsByCommit={data.tagsByCommit}
		{pipelineStatuses}
		hasCi={Boolean(repo.spindle)}
		page={data.page}
		pageCount={await data.pageCount}
		onPageChange={gotoPage}
	/>
</Pending>
