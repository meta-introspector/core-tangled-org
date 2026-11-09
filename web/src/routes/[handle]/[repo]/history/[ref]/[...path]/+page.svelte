<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { chromeRepo } from "#lib/components/repo/RepoChrome.samples.ts";
	import { skeletonHistoryCommits } from "#lib/components/repo/FileHistoryView.samples.ts";
	import FileHistoryView from "#lib/components/repo/FileHistoryView.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { joined } from "#lib/joined.ts";
	import { pageHref } from "#lib/pagination.svelte.ts";

	let { data } = $props();

	const history = $derived(joined(data.repo, data.commits, data.pageCount));
</script>

<Skeleton
	data={history}
	sample={[chromeRepo, skeletonHistoryCommits, 1]}
	label="Loading history"
	errorMessage={rethrow}
>
	{#snippet children([repo, commits, pageCount])}
		<FileHistoryView
			ownerHandle={repo.ownerHandle}
			repoName={repo.name}
			ref={data.ref}
			path={data.path}
			{commits}
			page={data.page}
			{pageCount}
			{pageHref}
		/>
	{/snippet}
</Skeleton>
