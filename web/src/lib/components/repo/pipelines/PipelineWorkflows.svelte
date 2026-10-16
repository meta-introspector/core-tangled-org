<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const pipelineWorkflows = tv({
		slots: {
			waitingWrap: "inline-flex",
			waiting: "",
			waitingSymbol: "animate-spin-step",
			trigger: "flex items-center",
			item: "[&>span]:w-full",
			row: "flex w-full items-center justify-between gap-3xs",
			name: "flex min-w-0 items-center gap-1.5",
			label: "truncate",
			outcome: "shrink-0 text-foreground-muted",
			status: ""
		},
		variants: {
			variant: {
				count: { trigger: "gap-xs", waiting: "pl-2.5" },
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
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import { formatDuration } from "#lib/format.ts";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";
	import {
		longSummary,
		shortSummary,
		STATUS_LABELS
	} from "#lib/components/repo/pipelines/pipeline.ts";
	import PipelineStatusIcon from "#lib/components/repo/pipelines/PipelineStatusIcon.svelte";
	import PipelineSymbol from "#lib/components/repo/pipelines/PipelineSymbol.svelte";
	import ShimmerText from "#lib/components/ui/ShimmerText.svelte";
	import Button, { buttonIcon, type ButtonVariants } from "#lib/components/ui/Button.svelte";
	import Link from "#lib/components/ui/Link.svelte";
	import { resolve } from "$app/paths";
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pipeline: PipelineSummary;
		variant?: PipelineWorkflowsVariants["variant"];
		summary?: "short" | "long" | "none";
		icon?: Component<SvelteHTMLElements["svg"]>;
		iconClass?: string;
		size?: ButtonVariants["size"];
		link?: boolean;
	}

	let {
		ownerHandle,
		repoName,
		pipeline,
		variant = "count",
		summary = "short",
		icon: Icon,
		iconClass,
		size = "regular",
		link = false
	}: Props = $props();

	const count = $derived(pipeline.workflows.length);

	const classes = $derived(pipelineWorkflows({ variant }));

	const workflowPath = (name: string) =>
		`/${ownerHandle}/${repoName}/pipelines/${pipeline.id}/workflow/${name}`;
</script>

{#snippet body()}
	{#if Icon}
		<Icon class={buttonIcon({ size, class: iconClass })} aria-hidden="true" />
	{/if}
	<PipelineSymbol {pipeline} {size} />
	{#if summary !== "none"}
		<span class={classes.status()}>
			{summary === "long" ? longSummary(pipeline) : shortSummary(pipeline)}
		</span>
	{/if}
{/snippet}

{#if count === 0}
	<ShimmerText color="inherit" duration={3} delay={0} class={classes.waitingWrap()}>
		{#if link}
			<span
				class={classes.trigger()}
				title={variant === "symbol" ? "Waiting for a spindle" : undefined}
			>
				<PipelineSymbol {pipeline} {size} class={classes.waitingSymbol()} />
				{#if variant === "count"}
					<span class={classes.status()}>Waiting…</span>
				{/if}
			</span>
		{:else}
			<Button
				variant="ghost"
				disabled
				square={variant === "symbol"}
				class={classes.waiting()}
				title={variant === "symbol" ? "Waiting for a spindle" : undefined}
				{size}
			>
				<PipelineSymbol {pipeline} {size} class={classes.waitingSymbol()} />
				{#if variant === "count"}
					<span class={classes.status()}>Waiting…</span>
				{/if}
			</Button>
		{/if}
	</ShimmerText>
{:else if link}
	<Link
		variant="inherit"
		href={resolve(workflowPath(pipeline.workflows[0].name) as "/")}
		class={classes.trigger()}
		title={summary === "none" ? longSummary(pipeline) : undefined}
	>
		{@render body()}
	</Link>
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
				{@render body()}
			</span>
		{/snippet}

		{#each pipeline.workflows as workflow (workflow.name)}
			<DropdownItem href={resolve(workflowPath(workflow.name) as "/")} class={classes.item()}>
				<span class={classes.row()}>
					<span class={classes.name()}>
						<PipelineStatusIcon status={workflow.status} colored />
						<span
							data-testid="workflowName"
							data-name={workflow.name}
							data-status={workflow.status}
							class={classes.label()}>{workflow.name}</span
						>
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
