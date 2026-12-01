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
	import Error from "#lib/components/ui/Error.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Play from "$icon/play";
	import RunWorkflowDialog from "#lib/components/repo/pipelines/RunWorkflowDialog.svelte";
	import { branches, gitTarget } from "#lib/api/gitclient.ts";
	import { branchSummaries } from "#lib/api/repo.ts";
	import { REF_LIMIT } from "#lib/api/repoIndex.ts";
	import { SPINDLE_IN_BROWSER } from "#lib/api/spindle.ts";
	import { invalidate } from "$app/navigation";
	import { onMount } from "svelte";

	let { data } = $props();

	onMount(() => {
		void Promise.resolve(data.spindleInBrowser).then(async (inBrowser) => {
			if (inBrowser) await invalidate(SPINDLE_IN_BROWSER);
		});
	});

	let running = $state(false);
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
				total={data.total}
			>
				{#snippet action()}
					<Pending>
						{@const access = await data.viewerAccess}
						{#if access.canPush && repo.spindle && repo.repoDid}
							<Button
								size="small"
								icon={Play}
								hideLabelOnMobile
								title="Run a workflow manually"
								onclick={() => (running = true)}
							>
								Run workflow
							</Button>
							<RunWorkflowDialog
								bind:open={running}
								ownerHandle={repo.ownerHandle}
								repoName={repo.name}
								{repo}
								spindle={repo.spindle}
								loadBranches={() =>
									branches(
										gitTarget(data.publicConfig, repo, fetch),
										REF_LIMIT
									).then(branchSummaries)}
							/>
						{/if}
					</Pending>
				{/snippet}
			</PipelineToolbar>
		{/snippet}

		<Pending key={page.url.search}>
			{#snippet skeleton()}
				<Bones capture={repoPipelinesPipelinelistDefault} repeat={5} class={listRows} />
			{/snippet}
			{@const spindleError = await data.spindleError}
			{#if await data.spindleInBrowser}
				<Bones capture={repoPipelinesPipelinelistDefault} repeat={5} class={listRows} />
			{:else if spindleError}
				<div class="p-md">
					<Error label={spindleError} />
				</div>
			{:else}
				<PipelineList
					ownerHandle={repo.ownerHandle}
					ownerDid={repo.ownerDid}
					repoName={repo.name}
					spindle={repo.spindle}
					repoDid={repo.repoDid}
					access={repo}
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
