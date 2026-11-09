<script lang="ts">
	import { liveCommitStatuses } from "#lib/api/liveCommitStatuses.svelte.ts";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { chromeRepo } from "#lib/components/repo/RepoChrome.samples.ts";
	import { skeletonCommits } from "#lib/components/repo/CommitLogView.samples.ts";
	import CommitLogView from "#lib/components/repo/CommitLogView.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { joined } from "#lib/joined.ts";
	import { pageHref } from "#lib/pagination.svelte.ts";

	let { data } = $props();

	const log = $derived(joined(data.repo, data.commits, data.pageCount));

	const pipelineStatuses = liveCommitStatuses(() =>
		Promise.all([data.repo, data.commits]).then(([repo, commits]) => ({
			repo,
			shas: commits.map((commit) => commit.hash)
		}))
	);
</script>

<Skeleton
	data={log}
	sample={[chromeRepo, skeletonCommits, 5]}
	label="Loading commits"
	errorMessage={rethrow}
>
	{#snippet children([repo, commits, pageCount])}
		<CommitLogView
			ownerHandle={repo.ownerHandle}
			repoName={repo.name}
			ref={data.ref}
			{commits}
			tagsByCommit={data.tagsByCommit}
			{pipelineStatuses}
			hasCi={Boolean(repo.spindle)}
			page={data.page}
			{pageCount}
			{pageHref}
		/>
	{/snippet}
</Skeleton>
