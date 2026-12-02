<script lang="ts">
	import { liveCommitStatuses } from "#lib/api/liveCommitStatuses.svelte.ts";
	import Bones from "#lib/components/ui/Bones.svelte";
	import repoRepoindexviewSkeletonFixture from "#lib/bones/repo-repoindexview--skeleton-fixture.bones.json";
	import RepoIndexView from "#lib/components/repo/RepoIndexView.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();

	const pipelineStatuses = liveCommitStatuses(() =>
		Promise.all([data.content, data.repo]).then(([content, repo]) => ({
			repo,
			shas:
				content?.commits.status === "loaded"
					? content.commits.value.map((commit) => commit.hash)
					: []
		}))
	);
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoRepoindexviewSkeletonFixture} />
	{/snippet}
	{@const repo = await data.repo}
	<RepoIndexView
		{repo}
		{data}
		bobbinUrl={data.publicConfig.bobbinUrl}
		{pipelineStatuses}
		retrySetup
	/>
</Pending>
