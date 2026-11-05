<script lang="ts">
	import { liveCommitStatuses } from "#lib/api/liveCommitStatuses.svelte.ts";
	import RepoIndexSkeleton from "#lib/components/repo/RepoIndexSkeleton.svelte";
	import RepoIndexView from "#lib/components/repo/RepoIndexView.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();

	const pipelineStatuses = liveCommitStatuses(() =>
		Promise.all([data.content, data.repo]).then(([content, repo]) => ({
			repo,
			shas: content?.commits.map((commit) => commit.hash) ?? []
		}))
	);
</script>

<Pending>
	{#snippet skeleton()}
		<RepoIndexSkeleton />
	{/snippet}
	{@const repo = await data.repo}
	<RepoIndexView {repo} {data} bobbinUrl={data.publicConfig.bobbinUrl} {pipelineStatuses} />
</Pending>
