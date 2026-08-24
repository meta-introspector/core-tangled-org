<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { liveCommitStatuses } from "$lib/api/liveCommitStatuses.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoCommitlogviewSkeletonFixture from "$lib/bones/repo-commitlogview--skeleton-fixture.bones.json";
	import CommitLogView from "$lib/components/repo/CommitLogView.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();

	const changePage = (page: number) => {
		void Promise.resolve(data.repo).then((repo) => {
			void goto(
				resolve(
					`/${repo.ownerHandle}/${repo.name}/commits/${encodeURIComponent(data.ref)}${page > 1 ? `?page=${page}` : ""}` as "/"
				)
			);
		});
	};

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
		page={data.page}
		pageCount={await data.pageCount}
		onPageChange={changePage}
	/>
</Pending>
