<script lang="ts">
	import FileWarning from "$icon/file-warning";
	import SealCheck from "$icon/seal-check";
	import TriangleAlert from "$icon/triangle-alert";
	import Workflow from "$icon/workflow";
	import Cross from "$icon/cross";
	import { createAction } from "#lib/action.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";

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
	titleIcon={approved ? SealCheck : TriangleAlert}
	description={approved
		? "The pipeline is starting. Its status shows on the pull's commits."
		: changed
			? "Workflow files changed in this round, so the patch under review is also the code about to run."
			: "This pull request needs approval to run CI."}
>
	{#if !approved}
		<p class="flex items-center gap-xs text-foreground-warning">
			<TriangleAlert class="size-3.5 shrink-0" />
			<span class="font-medium">
				{changed ? "Workflow files changed" : "Workflow needs approval"}
			</span>
		</p>
		{#if changed}
			<ul class="space-y-2xs overflow-x-auto">
				{#each changedWorkflows as path (path)}
					<li class="flex items-center gap-xs whitespace-nowrap">
						<FileWarning class="size-3.5 shrink-0 text-foreground-warning" />
						<span class="typography-monospace-small">{path}</span>
					</li>
				{/each}
			</ul>
		{/if}
		<ErrorAlert label={run.error} />
	{/if}

	{#snippet footer()}
		{#if approved}
			<Button class="flex-1" onclick={() => (open = false)}>Close</Button>
		{:else}
			<Button
				class="flex-1"
				icon={Cross}
				disabled={run.loading}
				onclick={() => (open = false)}
			>
				Cancel
			</Button>
			<Button
				variant="primary"
				class="flex-1"
				icon={SealCheck}
				loading={run.loading}
				onclick={() => run.run()}
			>
				Approve CI run
			</Button>
		{/if}
	{/snippet}
</Modal>
