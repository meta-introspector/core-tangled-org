<script lang="ts">
	import { commitStatuses } from "$lib/api/commitStatuses";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoRepoindexviewSkeletonFixture from "$lib/bones/repo-repoindexview--skeleton-fixture.bones.json";
	import RepoIndexView from "$lib/components/repo/RepoIndexView.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();

	const pipelineStatuses = $derived(
		Promise.all([data.content, data.repo]).then(([content, repo]) =>
			commitStatuses(
				repo.spindle,
				repo.ownerHandle,
				repo.name,
				content.commits.map((commit) => commit.hash)
			)
		)
	);
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoRepoindexviewSkeletonFixture} />
	{/snippet}
	{@const repo = await data.repo}
	<RepoIndexView {repo} {data} bobbinUrl={data.publicConfig.bobbinUrl} {pipelineStatuses} />
</Pending>
