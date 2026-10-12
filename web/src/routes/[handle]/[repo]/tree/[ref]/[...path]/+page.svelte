<script lang="ts">
	import FileTree from "$lib/components/repo/FileTree.svelte";
	import LastCommitPanel from "$lib/components/repo/LastCommitPanel.svelte";
	import Readme from "$lib/components/repo/Readme.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoReadmeRenderedSanitizedHtml from "$lib/bones/repo-readme--rendered-sanitized-html.bones.json";
	import bonesTreeviewSkeletonFixture from "$lib/bones/bones-treeview--skeleton-fixture.bones.json";
	import TreeHeader from "$lib/components/repo/TreeHeader.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Card from "$lib/components/ui/Card.svelte";

	let { data } = $props();
</script>

<!-- shared boundary avoids reserving a skeleton card for directories without a readme -->
<Pending>
	{#snippet skeleton()}
		<Bones capture={bonesTreeviewSkeletonFixture} />
	{/snippet}

	{@const repo = await data.repo}
	{@const tree = await data.tree}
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
		<Pending>
			{#snippet skeleton()}
				<Bones capture={repoReadmeRenderedSanitizedHtml} />
			{/snippet}

			{@const body = await data.readmeBody}
			<Readme filename={tree.readme.filename} contents={body.contents} html={body.html} />
		</Pending>
	{/if}
</Pending>
