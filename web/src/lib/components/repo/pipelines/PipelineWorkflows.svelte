<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const pipelineWorkflows = tv({
		slots: {
			waiting: "inline-flex items-center gap-1",
			trigger: "flex items-center gap-1 text-foreground-muted hover:underline",
			icon: "size-3 shrink-0",
			symbol: "",
			// Button hugs its children, so stretch that span to get a two-column row
			item: "[&>span]:w-full",
			row: "flex w-full items-center justify-between gap-2",
			name: "flex min-w-0 items-center gap-1.5",
			label: "truncate",
			outcome: "shrink-0 text-foreground-muted",
			status: "mt-0.5"
		},
		variants: {
			variant: {
				// "2/3 workflows" with a chevron, for a card that has room to spell it out
				count: { waiting: "italic", symbol: "size-3" },
				// the appview's pipelineSymbol: a status ring plus a bare tally
				symbol: { trigger: "gap-1.5" }
			}
		},
		defaultVariants: {
			variant: "count"
		}
	});

	export type PipelineWorkflowsVariants = VariantProps<typeof pipelineWorkflows>;
</script>

<script lang="ts">
	import ChevronDown from "$icon/chevron-down";
	import Dropdown from "$lib/components/ui/Dropdown.svelte";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import { formatDuration } from "$lib/format";
	import type { PipelineSummary } from "$lib/components/repo/types";
	import { finishedCount, longSummary, shortSummary, STATUS_LABELS } from "./pipeline";
	import PipelineStatusIcon from "./PipelineStatusIcon.svelte";
	import PipelineSymbol from "./PipelineSymbol.svelte";
	import ShimmerText from "$lib/components/ui/ShimmerText.svelte";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pipeline: PipelineSummary;
		/** how the trigger reads: a workflow count, or a status ring plus a tally */
		variant?: PipelineWorkflowsVariants["variant"];
		/** symbol variant only: "2/3" against the full "2/3 passed, 1/3 failed" breakdown */
		summary?: "short" | "long";
	}

	let { ownerHandle, repoName, pipeline, variant = "count", summary = "short" }: Props = $props();

	const count = $derived(pipeline.workflows.length);
	const finished = $derived(finishedCount(pipeline));
	const noun = $derived(count === 1 ? "workflow" : "workflows");
	// show the ratio only while something is still running
	const label = $derived(finished === count ? `${count} ${noun}` : `${finished}/${count} ${noun}`);

	const classes = $derived(pipelineWorkflows({ variant }));
</script>

{#if count === 0}
	<!-- no workflows yet, so nothing to open -->
	<ShimmerText color="inherit" duration={3} delay={0}>
		<span
			class={classes.waiting()}
			title={variant === "symbol" ? "Waiting for a spindle" : undefined}
		>
			<PipelineSymbol {pipeline} class={classes.symbol()} />
			{#if variant === "count"}
				<span class={classes.status()}>Waiting for a spindle…</span>
			{/if}
		</span>
	</ShimmerText>
{:else}
	<Dropdown
		group="pipeline-workflows"
		align="left"
		menuClass="w-72"
		label={longSummary(pipeline)}
		xOffset={-8.5}
	>
		{#snippet trigger()}
			<span class={classes.trigger()}>
				{#if variant === "symbol"}
					<PipelineSymbol {pipeline} class={classes.symbol()} />
					<span class={classes.status()}>
						{summary === "long" ? longSummary(pipeline) : shortSummary(pipeline)}
					</span>
				{:else}
					<span class={classes.status()}>
						{label}
					</span>
					<ChevronDown class={classes.icon()} aria-hidden="true" />
				{/if}
			</span>
		{/snippet}

		{#each pipeline.workflows as workflow (workflow.name)}
			<!-- TODO: the workflow log route does not exist in the svelte app yet -->
			<DropdownItem
				href={`/${ownerHandle}/${repoName}/pipelines/${pipeline.id}/workflow/${workflow.name}`}
				class={classes.item()}
			>
				<span class={classes.row()}>
					<span class={classes.name()}>
						<PipelineStatusIcon status={workflow.status} colored />
						<span class={classes.label()}>{workflow.name}</span>
					</span>
					<span class={classes.outcome()}>
						{workflow.duration > 0
							? formatDuration(workflow.duration)
							: STATUS_LABELS[workflow.status]}
					</span>
				</span>
			</DropdownItem>
		{/each}
	</Dropdown>
{/if}
