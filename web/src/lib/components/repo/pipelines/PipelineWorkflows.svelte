<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const pipelineWorkflows = tv({
		slots: {
			waitingWrap: "inline-flex",
			waiting: "pl-2.5",
			waitingSymbol: "animate-spin-step",
			trigger: "flex items-center gap-2",
			icon: "size-3 shrink-0",
			symbol: "",
			// Button hugs its children, so stretch that span to get a two-column row
			item: "[&>span]:w-full",
			row: "flex w-full items-center justify-between gap-2",
			name: "flex min-w-0 items-center gap-1.5",
			label: "truncate",
			outcome: "shrink-0 text-foreground-muted",
			status: ""
		},
		variants: {
			variant: {
				// "2/3 workflows" with a chevron, for a card that has room to spell it out
				count: { symbol: "size-3" },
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
	import Button, { type ButtonVariants } from "$lib/components/ui/Button.svelte";
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pipeline: PipelineSummary;
		/** how the trigger reads: a workflow count, or a status ring plus a tally */
		variant?: PipelineWorkflowsVariants["variant"];
		/**
		 * symbol variant only: "2/3" against the full "2/3 passed, 1/3 failed" breakdown, or
		 * "none" for a bare symbol where the column is too narrow to spell anything out
		 */
		summary?: "short" | "long" | "none";
		icon?: Component<SvelteHTMLElements["svg"]>;
		iconClass?: string;
		size?: ButtonVariants["size"];
	}

	let {
		ownerHandle,
		repoName,
		pipeline,
		variant = "count",
		summary = "short",
		icon,
		iconClass,
		size = "regular"
	}: Props = $props();

	const count = $derived(pipeline.workflows.length);
	const finished = $derived(finishedCount(pipeline));
	const noun = $derived(count === 1 ? "workflow" : "workflows");
	// show the ratio only while something is still running
	const label = $derived(finished === count ? `${count} ${noun}` : `${finished}/${count} ${noun}`);
	const Icon = $derived(icon);

	const classes = $derived(pipelineWorkflows({ variant }));
</script>

{#if count === 0}
	<!-- no workflows yet, so nothing to open -->
	<ShimmerText color="inherit" duration={3} delay={0} class={classes.waitingWrap()}>
		<Button
			variant="ghost"
			disabled
			class={classes.waiting()}
			title={variant === "symbol" ? "Waiting for a spindle" : undefined}
			{size}
		>
			<PipelineSymbol {pipeline} class={classes.waitingSymbol()} />
			{#if variant === "count"}
				<span class={classes.status()}>Waiting…</span>
			{/if}
		</Button>
	</ShimmerText>
{:else}
	<!-- the ghost button is Dropdown's own trigger: a Button inside the trigger
	     snippet nests a <button> in a <button>, which the parser unnests, leaving
	     the visible content outside the element that carries popovertarget -->
	<Dropdown
		group="pipeline-workflows"
		variant="button"
		buttonVariant="ghost"
		{size}
		align="right"
		menuClass="w-72"
		label={longSummary(pipeline)}
	>
		{#snippet trigger()}
			<span class={classes.trigger()}>
				{#if Icon}
					<Icon class="size-3 {iconClass}" aria-hidden="true" />
				{/if}
				<PipelineSymbol {pipeline} class={classes.symbol()} />
				{#if summary !== "none"}
					<span class={classes.status()}>
						{summary === "long" ? longSummary(pipeline) : shortSummary(pipeline)}
					</span>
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
