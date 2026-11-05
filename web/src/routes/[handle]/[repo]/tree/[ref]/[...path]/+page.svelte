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
	import { skeletonReadmeBody } from "#lib/components/repo/RepoIndexPanel.samples.ts";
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
			{@const readme = tree.readme}
			<Skeleton
				data={data.readmeBody}
				sample={skeletonReadmeBody}
				label="Loading readme"
				errorMessage={rethrow}
			>
				{#snippet children(body)}
					<Readme filename={readme.filename} contents={body.contents} html={body.html} />
				{/snippet}
			</Skeleton>
		{/if}
	{/snippet}
</Skeleton>
