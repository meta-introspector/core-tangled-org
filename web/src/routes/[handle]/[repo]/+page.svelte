<script lang="ts">
	import { commitStatuses } from "$lib/api/commitStatuses";
	import RepoIndexView from "$lib/components/repo/RepoIndexView.svelte";

	let { data } = $props();

	const pipelineStatuses = $derived(
		commitStatuses(
			data.repo.spindle,
			data.repo.ownerHandle,
			data.repo.name,
			data.commits.map((commit) => commit.hash)
		)
	);
</script>

<RepoIndexView repo={data.repo} {data} bobbinUrl={data.publicConfig.bobbinUrl} {pipelineStatuses} />
