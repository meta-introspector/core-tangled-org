<script lang="ts">
	import FileTree from "$lib/components/repo/FileTree.svelte";
	import LastCommitPanel from "$lib/components/repo/LastCommitPanel.svelte";
	import Readme from "$lib/components/repo/Readme.svelte";
	import TreeHeader from "$lib/components/repo/TreeHeader.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();
</script>

<!-- shared boundary avoids reserving a skeleton card for directories without a readme -->
<Pending>
	{@const repo = await data.repo}
	{@const tree = await data.tree}
	<TabPanel padded={false} class="relative mx-auto w-full p-4">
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
	</TabPanel>

	{#if tree.readme}
		<Pending>
			<Readme
				filename={tree.readme.filename}
				contents={tree.readme.contents}
				html={await data.readmeHtml}
			/>
		</Pending>
	{/if}
</Pending>
