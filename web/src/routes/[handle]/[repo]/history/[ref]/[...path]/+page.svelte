<script lang="ts">
	import Bones from "#lib/components/ui/Bones.svelte";
	import repoFilehistoryviewSkeletonFixture from "#lib/bones/repo-filehistoryview--skeleton-fixture.bones.json";
	import FileHistoryView from "#lib/components/repo/FileHistoryView.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import { gotoPage } from "#lib/pagination.svelte.ts";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoFilehistoryviewSkeletonFixture} />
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
