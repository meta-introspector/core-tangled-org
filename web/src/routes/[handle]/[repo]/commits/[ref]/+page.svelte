<script lang="ts">
	import { goto } from "$app/navigation";
	import { routePath } from "$lib/routes";
	import { commitStatuses } from "$lib/api/commitStatuses";
	import CommitLogView from "$lib/components/repo/CommitLogView.svelte";

	let { data } = $props();

	const pipelineStatuses = $derived(
		commitStatuses(
			data.repo.spindle,
			data.repo.ownerHandle,
			data.repo.name,
			data.commits.map((commit) => commit.hash)
		)
	);

	const pageHref = (page: number) =>
		routePath(
			`/${data.repo.ownerHandle}/${data.repo.name}/commits/${encodeURIComponent(data.ref)}${page > 1 ? `?page=${page}` : ""}`
		);
	const changePage = (page: number) => void goto(pageHref(page));
</script>

<CommitLogView
	ownerHandle={data.repo.ownerHandle}
	repoName={data.repo.name}
	ref={data.ref}
	commits={data.commits}
	tagsByCommit={data.tagsByCommit}
	{pipelineStatuses}
	page={data.page}
	pageCount={data.pageCount}
	onPageChange={changePage}
/>
