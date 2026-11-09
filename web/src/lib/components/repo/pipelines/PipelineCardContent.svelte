<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const pipelineCardContent = tv({
		slots: {
			header: "flex min-w-0 items-start justify-between gap-sm pb-xs md:gap-0 md:pb-none",
			trigger: "flex min-w-0 flex-wrap items-center gap-y-2xs",
			// the margin spaces the title from the buttons after it as far as their own
			// padding spaces them from each other
			triggerRow:
				"mr-xs flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-2xs text-foreground-default",
			triggerIcon: "size-3.5 shrink-0 text-foreground-muted",
			triggerVerb: "text-foreground-muted",
			triggerRef: "min-w-0 font-semibold wrap-anywhere",
			triggerArrow: "size-3.5 shrink-0 text-foreground-muted",
			sha: "shrink-0 self-center typography-monospace-small! text-foreground-default",
			meta: "flex flex-wrap items-center justify-between text-foreground-muted",
			metaSub: "mr-xs flex flex-wrap items-center gap-xs",
			workflows: "",
			duration: "inline-flex items-center gap-2xs",
			durationIcon: "size-3.5 shrink-0"
		}
	});

	export type PipelineCardContentVariants = VariantProps<typeof pipelineCardContent>;
</script>

<script lang="ts">
	import { resolve } from "$app/paths";
	import ArrowLeft from "$icon/arrow-left";
	import CirclePlay from "$icon/circle-play";
	import Clock from "$icon/clock";
	import GitCommitHorizontal from "$icon/git-commit-horizontal";
	import GitPullRequest from "$icon/git-pull-request";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import { formatDuration } from "#lib/format.ts";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";
	import { longSummary, totalDuration } from "#lib/components/repo/pipelines/pipeline.ts";
	import PipelineWorkflows from "#lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import bonesLoadingprimitivesShortText from "#lib/bones/bones-loadingprimitives--short-text.bones.json";
	import Button from "#lib/components/ui/Button.svelte";
	import type { Snippet } from "svelte";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pipeline: PipelineSummary;
		/** fork repo did -> `owner/name`, streams in behind the list */
		forkLabels?: Record<string, string> | Promise<Record<string, string>>;
		/** the workflow page's header: the title is plain text there, not the row's link */
		link?: boolean;
		actions?: Snippet;
	}

	let { ownerHandle, repoName, pipeline, forkLabels, link = false, actions }: Props = $props();

	const duration = $derived(totalDuration(pipeline));

	const href = $derived(
		!link && pipeline.workflows.length > 0
			? resolve(
					`/${ownerHandle}/${repoName}/pipelines/${pipeline.id}/workflow/${pipeline.workflows[0].name}` as "/"
				)
			: undefined
	);
	const commitHref = $derived(
		resolve(`/${ownerHandle}/${repoName}/commit/${pipeline.sha}` as "/")
	);

	const classes = pipelineCardContent();
</script>

{#snippet triggerLabel()}
	{#if pipeline.trigger.kind === "push"}
		<GitCommitHorizontal class={classes.triggerIcon()} aria-hidden="true" />
		<span class={classes.triggerVerb()}>Push to</span>
		<span class={classes.triggerRef()}>{pipeline.trigger.targetRef}</span>
	{:else if pipeline.trigger.kind === "pull_request"}
		<GitPullRequest class={classes.triggerIcon()} aria-hidden="true" />
		<span class={classes.triggerVerb()}>Pull request</span>
		<span class={classes.triggerRef()}>{pipeline.trigger.targetRef}</span>
		<!-- the spindle leaves the source branch off fork pulls and pushes to an open pull,
		     and an arrow to nothing reads as broken -->
		{#if pipeline.trigger.sourceLabel || pipeline.trigger.sourceRepo}
			<ArrowLeft class={classes.triggerArrow()} aria-hidden="true" />
		{/if}
		{#if pipeline.trigger.sourceRepo && forkLabels}
			{@const sourceRepo = pipeline.trigger.sourceRepo}
			{@const sourceLabel = pipeline.trigger.sourceLabel}
			<Pending>
				{#snippet skeleton()}
					<Bones capture={bonesLoadingprimitivesShortText} class="w-28" />
				{/snippet}
				{#snippet failed()}
					<span class={classes.triggerRef()}>{sourceLabel}</span>
				{/snippet}
				{@const fork = (await forkLabels)[sourceRepo]}
				<span class={classes.triggerRef()}>
					{fork && sourceLabel ? `${fork}:${sourceLabel}` : fork || sourceLabel}
				</span>
			</Pending>
		{:else if pipeline.trigger.sourceLabel}
			<span class={classes.triggerRef()}>{pipeline.trigger.sourceLabel}</span>
		{/if}
	{:else}
		<CirclePlay class={classes.triggerIcon()} aria-hidden="true" />
		<span class={classes.triggerVerb()}>Manual dispatch</span>
	{/if}
{/snippet}

<div class={classes.header()}>
	<div class={classes.trigger()}>
		{#if href}
			<RowLink {href} class={classes.triggerRow()}>
				{@render triggerLabel()}
			</RowLink>
		{:else}
			<span class={classes.triggerRow()}>
				{@render triggerLabel()}
			</span>
		{/if}

		{#if pipeline.trigger.kind === "pull_request" && pipeline.trigger.pullPath}
			<Button
				href={resolve(pipeline.trigger.pullPath as "/")}
				icon={GitPullRequest}
				size="small"
				variant="ghost">Open PR</Button
			>
		{/if}
		{@render actions?.()}
	</div>

	{#if pipeline.sha}
		<!-- the same button as open pr beside it -->
		<Button href={commitHref} size="small" variant="ghost" class={classes.sha()}>
			{pipeline.sha.slice(0, 8)}
		</Button>
	{/if}
</div>

<div class={classes.meta()}>
	<span class={classes.metaSub()}>
		<span class={classes.workflows()} title={longSummary(pipeline) || undefined}>
			<PipelineWorkflows {ownerHandle} {repoName} {pipeline} {link} />
		</span>
	</span>

	<span class={classes.metaSub()}>
		{#if duration > 0}
			<span class={classes.duration()}>
				<Clock class={classes.durationIcon()} aria-hidden="true" />
				{formatDuration(duration)}
			</span>
			<Separator variant="dot" />
		{/if}

		<TimeAgo value={pipeline.createdAt} />
	</span>
</div>
