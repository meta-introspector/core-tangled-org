<script lang="ts">
	import FileWarning from "$icon/file-warning";
	import ShieldCheck from "$icon/shield-check";
	import TriangleAlert from "$icon/triangle-alert";
	import Workflow from "$icon/workflow";
	import X from "$icon/x";
	import { createAction } from "#lib/action.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";

	interface Props {
		changedWorkflows: string[];
		approve?: () => Promise<void>;
	}

	let { changedWorkflows, approve }: Props = $props();

	const dialogId = $props.id();
	let open = $state(false);
	let approved = $state(false);

	const run = createAction(async () => {
		if (!approve) return;
		await approve();
		approved = true;
	});

	const changed = $derived(changedWorkflows.length > 0);
</script>

{#if !approved}
	<Button
		icon={Workflow}
		title="Approve CI run from this pull request"
		command={approve ? undefined : "show-modal"}
		commandfor={approve ? undefined : dialogId}
		onclick={approve ? () => (open = true) : undefined}
	>
		Approve CI
	</Button>
{/if}

<Modal
	id={dialogId}
	eager={!approve}
	bind:open
	title={approved ? "CI approved" : "Approve CI"}
	titleIcon={approved ? ShieldCheck : TriangleAlert}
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
				icon={X}
				command={approve ? undefined : "close"}
				commandfor={approve ? undefined : dialogId}
				disabled={run.loading}
				onclick={() => (open = false)}
			>
				Cancel
			</Button>
			<Button
				variant="primary"
				class="flex-1"
				icon={ShieldCheck}
				loading={run.loading}
				disabled={!approve}
				onclick={() => run.run()}
			>
				Approve CI run
			</Button>
		{/if}
	{/snippet}
</Modal>
