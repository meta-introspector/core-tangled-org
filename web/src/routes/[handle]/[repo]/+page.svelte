<script lang="ts">
	import { liveCommitStatuses } from "$lib/api/liveCommitStatuses.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoRepoindexviewSkeletonFixture from "$lib/bones/repo-repoindexview--skeleton-fixture.bones.json";
	import RepoIndexView from "$lib/components/repo/RepoIndexView.svelte";
	import ImportStatusBanner from "$lib/components/repo/ImportStatusBanner.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();

	const pipelineStatuses = liveCommitStatuses(() =>
		Promise.all([data.content, data.repo]).then(([content, repo]) => ({
			repo,
			shas: content.commits.map((commit) => commit.hash)
		}))
	);
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoRepoindexviewSkeletonFixture} />
	{/snippet}
	{@const repo = await data.repo}
	{#await data.importStatus then status}
		{#if status}
			<div class="mb-4">
				<ImportStatusBanner {repo} {status} bobbinUrl={data.publicConfig.bobbinUrl} />
			</div>
		{/if}
	{/await}
	<RepoIndexView {repo} {data} bobbinUrl={data.publicConfig.bobbinUrl} {pipelineStatuses} />
</Pending>
