<script lang="ts">
	import { liveCommitStatuses } from "#lib/api/liveCommitStatuses.svelte.ts";
	import Bones from "#lib/components/ui/Bones.svelte";
	import repoCommitlogviewSkeletonFixture from "#lib/bones/repo-commitlogview--skeleton-fixture.bones.json";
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
		<Bones capture={repoCommitlogviewSkeletonFixture} />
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
