<script lang="ts">
	import { page } from "$app/state";
	import type { RepoInfo } from "$lib/components/repo/types";
	import FileTree from "$lib/components/repo/FileTree.svelte";
	import LastCommitPanel from "$lib/components/repo/LastCommitPanel.svelte";
	import Readme from "$lib/components/repo/Readme.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoReadmeRenderedSanitizedHtml from "$lib/bones/repo-readme--rendered-sanitized-html.bones.json";
	import bonesTreeviewSkeletonFixture from "$lib/bones/bones-treeview--skeleton-fixture.bones.json";
	import TreeHeader from "$lib/components/repo/TreeHeader.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import PageHead from "$lib/components/seo/PageHead.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();

	const synchronousRepo = $derived(data.repo instanceof Promise ? null : data.repo);
	let asyncRepo = $state<RepoInfo | null>(null);

	$effect(() => {
		let active = true;
		void Promise.resolve(data.repo).then((r) => {
			if (active) asyncRepo = r;
		});
		return () => {
			active = false;
		};
	});

	const resolvedRepo = $derived(asyncRepo ?? synchronousRepo);
	const repoName = $derived(resolvedRepo?.name ?? decodeURIComponent(page.params.repo ?? ""));
	const filePath = $derived(data.path);
	const treeTitle = $derived(`${filePath} · ${repoName} · Tangled`);
	const treeDesc = $derived(`Viewing ${filePath} in ${repoName} on Tangled.`);
</script>

<PageHead title={treeTitle} description={treeDesc} />

<!-- shared boundary avoids reserving a skeleton card for directories without a readme -->
<Pending>
	{#snippet skeleton()}
		<Bones capture={bonesTreeviewSkeletonFixture} />
	{/snippet}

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
			{#snippet skeleton()}
				<Bones capture={repoReadmeRenderedSanitizedHtml} />
			{/snippet}

			<Readme
				filename={tree.readme.filename}
				contents={tree.readme.contents}
				html={await data.readmeHtml}
			/>
		</Pending>
	{/if}
</Pending>
