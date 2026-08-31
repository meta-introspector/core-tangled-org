<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoFilehistoryviewSkeletonFixture from "$lib/bones/repo-filehistoryview--skeleton-fixture.bones.json";
	import FileHistoryView from "$lib/components/repo/FileHistoryView.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import { encodePathSegments } from "$lib/components/repo/urls";

	let { data } = $props();

	const changePage = (page: number) => {
		void Promise.resolve(data.repo).then((repo) => {
			void goto(
				resolve(
					`/${repo.ownerHandle}/${repo.name}/history/${encodeURIComponent(data.ref)}/${encodePathSegments(data.path)}${page > 1 ? `?page=${page}` : ""}` as "/"
				)
			);
		});
	};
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
		onPageChange={changePage}
	/>
</Pending>
