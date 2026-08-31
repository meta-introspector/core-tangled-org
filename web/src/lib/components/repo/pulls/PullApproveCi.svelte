<script module lang="ts">
	/**
	 * What the approval needs from outside this component. Nothing fills it in yet, so the
	 * approval never shows in the app — only the stories drive it.
	 *
	 * Whoever picks this up: the first two are reachable with code already in the repo.
	 * hasPipeline is queryPipelines from $lib/api/spindle, called the way PipelineList
	 * already calls it, narrowed to the round's head. changedWorkflows is the round's diff
	 * from $lib/api/pullDiff, keeping the paths under .tangled/workflows. approve is the
	 * only new piece: sh.tangled.ci.triggerPipeline is a procedure, so it wants an
	 * authenticated spindle client, and every spindle call here so far has been a read.
	 */
	export interface PullCiApproval {
		/** a pipeline already exists for the round's head, so there is nothing to approve */
		hasPipeline: boolean;
		/** workflow files this round changed; a non-empty list makes the warning loud */
		changedWorkflows: string[];
		/** dispatch the pipeline for this round. hasPipeline is stale until the caller
		    invalidates the load, so the button only retires for this component's lifetime */
		approve: () => Promise<void>;
	}
</script>

<script lang="ts">
	import FileWarning from "$icon/file-warning";
	import ShieldCheck from "$icon/shield-check";
	import TriangleAlert from "$icon/triangle-alert";
	import Workflow from "$icon/workflow";
	import X from "$icon/x";
	import { createAction } from "$lib/action.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";

	interface Props {
		changedWorkflows: string[];
		approve: () => Promise<void>;
	}

	let { changedWorkflows, approve }: Props = $props();

	let open = $state(false);
	let approved = $state(false);

	const run = createAction(async () => {
		await approve();
		approved = true;
	});

	// a round that edits its own workflows is the case worth reading twice: the patch
	// under review is also the code about to run
	const changed = $derived(changedWorkflows.length > 0);
</script>

{#if !approved}
	<Button
		icon={Workflow}
		title="Approve CI run from this pull request"
		onclick={() => (open = true)}
	>
		Approve CI
	</Button>
{/if}

<Modal
	bind:open
	title={approved ? "CI approved" : "Approve CI"}
	titleIcon={approved ? ShieldCheck : TriangleAlert}
	description={approved
		? "The pipeline is queued. It shows up under the repository's pipelines once the spindle picks it up."
		: changed
			? "Workflow files changed in this round, so the patch under review is also the code about to run."
			: "This fork-based pull request needs approval to run CI."}
>
	{#if !approved}
		<p class="flex items-center gap-2 text-foreground-warning">
			<TriangleAlert class="size-4 shrink-0" />
			<span class="font-medium">
				{changed ? "Workflow files changed" : "Workflow needs approval"}
			</span>
		</p>
		{#if changed}
			<ul class="space-y-1 overflow-x-auto">
				{#each changedWorkflows as path (path)}
					<li class="flex items-center gap-1.5 whitespace-nowrap">
						<FileWarning class="size-4 shrink-0 text-foreground-warning" />
						<span class="typography-monospace-small">{path}</span>
					</li>
				{/each}
			</ul>
		{/if}
		<ErrorAlert label={run.error} />
	{/if}

	{#snippet footer()}
		{#if approved}
			<Button class="flex-1" icon={ShieldCheck} onclick={() => (open = false)}>Done</Button>
		{:else}
			<Button class="flex-1" icon={X} disabled={run.loading} onclick={() => (open = false)}>
				Cancel
			</Button>
			<Button
				variant="primary"
				class="flex-1"
				icon={ShieldCheck}
				loading={run.loading}
				onclick={() => run.run()}
			>
				Approve
			</Button>
		{/if}
	{/snippet}
</Modal>
