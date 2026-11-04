<script lang="ts">
	import { liveCommitStatuses } from "#lib/api/liveCommitStatuses.svelte.ts";
	import RepoIndexView from "#lib/components/repo/RepoIndexView.svelte";

	let { data } = $props();

	const pipelineStatuses = liveCommitStatuses(() =>
		Promise.all([data.content, data.repo]).then(([content, repo]) => ({
			repo,
			shas: content?.commits.map((commit) => commit.hash) ?? []
		}))
	);
</script>

<RepoIndexView repo={data.repo} {data} bobbinUrl={data.publicConfig.bobbinUrl} {pipelineStatuses} />
