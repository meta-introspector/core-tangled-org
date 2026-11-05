<script lang="ts">
	import { Skeleton } from "skullet/svelte";
	import { skeletonHistoryCommits } from "#lib/components/repo/FileHistoryView.samples.ts";
	import FileHistoryView from "#lib/components/repo/FileHistoryView.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import { gotoPage } from "#lib/pagination.svelte.ts";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Skeleton loading>
			<FileHistoryView
				ownerHandle="alice"
				repoName="tangled"
				ref={data.ref}
				path={data.path}
				commits={skeletonHistoryCommits}
				page={1}
				pageCount={1}
				onPageChange={() => {}}
			/>
		</Skeleton>
	{/snippet}
	{@const repo = await data.repo}
	<FileHistoryView
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		ref={data.ref}
		path={data.path}
		commits={await data.commits}
		page={data.page}
		pageCount={await data.pageCount}
		onPageChange={gotoPage}
	/>
</Pending>
