<script lang="ts">
	import { page } from "$app/state";
	import PipelineList from "#lib/components/repo/pipelines/PipelineList.svelte";
	import PipelineToolbar from "#lib/components/repo/pipelines/PipelineToolbar.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import repoPipelinesPipelinelistDefault from "#lib/bones/repo-pipelines-pipelinelist--default.bones.json";
	import repoPipelinesPipelinetoolbarAll from "#lib/bones/repo-pipelines-pipelinetoolbar--all.bones.json";
	import ListPanel, { listRows } from "#lib/components/ui/ListPanel.svelte";
	import SpindleIssueState from "#lib/components/repo/pipelines/SpindleIssueState.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<ListPanel>
			{#snippet toolbar()}
				<Bones capture={repoPipelinesPipelinetoolbarAll} />
			{/snippet}
			<Bones capture={repoPipelinesPipelinelistDefault} repeat={5} class={listRows} />
		</ListPanel>
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	<ListPanel>
		{#snippet toolbar()}
			<PipelineToolbar
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				filter={data.filter}
			/>
		{/snippet}

		<Pending key={page.url.search}>
			{#snippet skeleton()}
				<Bones capture={repoPipelinesPipelinelistDefault} repeat={5} class={listRows} />
			{/snippet}
			{@const spindleIssue = await data.spindleIssue}
			{#if spindleIssue}
				<SpindleIssueState issue={spindleIssue} />
			{:else}
				<PipelineList
					ownerHandle={repo.ownerHandle}
					ownerDid={repo.ownerDid}
					repoName={repo.name}
					spindle={repo.spindle}
					repoDid={repo.repoDid}
					filter={data.filter}
					pipelines={await data.pipelines}
					filtered={await data.filtered}
					forkLabels={data.forkLabels}
				/>
				<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
			{/if}
		</Pending>
	</ListPanel>
</Pending>
