<script lang="ts">
	import ChevronDown from "$icon/chevron-down";
	import RotateCcw from "$icon/rotate-ccw";
	import TriangleAlert from "$icon/triangle-alert";
	import Button, { buttonIcon } from "#lib/components/ui/Button.svelte";
	import ButtonGroup from "#lib/components/ui/ButtonGroup.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import { ClientResponseError } from "#lib/api/client.ts";
	import { repoAccessErrorMessage } from "#lib/api/load.ts";
	import { resetFailureSoon } from "#lib/optimistic.svelte.ts";

	interface Props {
		workflowName: string;
		pipelineDisabled?: boolean;
		retry: (workflowName?: string) => Promise<void>;
	}

	let { workflowName, pipelineDisabled = false, retry }: Props = $props();

	let retrying = $state(false);
	let failure = $state<string>();
	resetFailureSoon(
		() => failure !== undefined,
		() => (failure = undefined)
	);

	const run = async (onlyWorkflow?: string) => {
		if (retrying) return;
		retrying = true;
		failure = undefined;
		try {
			await retry(onlyWorkflow);
		} catch (cause) {
			failure =
				repoAccessErrorMessage(cause) ??
				(cause instanceof ClientResponseError && cause.status === 404
					? "Pipeline not found."
					: "Something went wrong. Try again.");
		} finally {
			retrying = false;
		}
	};
</script>

<Tooltip content={failure ?? ""} disabled={!failure}>
	<ButtonGroup>
		<Button
			data-testid="retryPipeline"
			variant={failure ? "danger" : "default"}
			icon={failure ? TriangleAlert : RotateCcw}
			disabled={pipelineDisabled}
			loading={retrying}
			onclick={() => run()}
		>
			Retry
		</Button>
		<Dropdown
			variant="button"
			square
			align="right"
			width="fit"
			label="Retry options"
			disabled={retrying}
		>
			{#snippet trigger()}
				<ChevronDown class={buttonIcon()} aria-hidden="true" />
			{/snippet}
			<DropdownItem icon={RotateCcw} disabled={retrying} onclick={() => run(workflowName)}>
				<span class="wrap-anywhere">Retry {workflowName}</span>
			</DropdownItem>
		</Dropdown>
	</ButtonGroup>
</Tooltip>
<span role="status" class="sr-only">{failure ?? ""}</span>
