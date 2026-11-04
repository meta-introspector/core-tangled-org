<script lang="ts">
	import { Skeleton } from "skullet/svelte";
	import FileTree from "#lib/components/repo/FileTree.svelte";
	import LastCommitPanel from "#lib/components/repo/LastCommitPanel.svelte";
	import Readme from "#lib/components/repo/Readme.svelte";
	import TreeHeader from "#lib/components/repo/TreeHeader.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { joined } from "#lib/joined.ts";
	import { chromeRepo } from "#lib/components/repo/RepoChrome.samples.ts";
	import { repoMarkupContext } from "#lib/markup/pageContext.ts";
	import { skeletonTree } from "#lib/components/repo/TreeSkeleton.samples.ts";

	let { data } = $props();

	const listed = $derived(joined(data.repo, data.tree));
</script>

<Skeleton
	data={listed}
	sample={[chromeRepo, skeletonTree]}
	label="Loading files"
	errorMessage={rethrow}
>
	{#snippet children([repo, tree])}
		<Card padding="none" class="relative mx-auto w-full p-md">
			<TreeHeader
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				ref={data.ref}
				path={data.path}
				entries={tree.files}
			/>

			{#if tree.lastCommit}
				<LastCommitPanel
					ownerHandle={repo.ownerHandle}
					repoName={repo.name}
					commit={tree.lastCommit}
				/>
			{/if}

			<FileTree
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				ref={data.ref}
				entries={tree.files}
				path={data.path}
				withMessage
			/>
		</Card>

		{#if tree.readme}
			<Readme
				filename={tree.readme.filename}
				contents={tree.readme.contents}
				markup={repoMarkupContext(`${repo.ownerHandle}/${repo.name}`, data.ref, data.path)}
			/>
		{/if}
	{/snippet}
</Skeleton>
