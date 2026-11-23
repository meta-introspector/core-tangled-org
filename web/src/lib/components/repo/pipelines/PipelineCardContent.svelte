<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const pipelineCardContent = tv({
		slots: {
			header: "flex min-w-0 items-center justify-between gap-sm pb-xs md:pb-none",
			trigger: "flex min-w-0 flex-wrap items-center gap-x-xs gap-y-2xs",
			triggerRow:
				"flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-2xs text-foreground-default",
			triggerIcon: "size-3.5 shrink-0 text-foreground-muted",
			triggerVerb: "text-foreground-muted",
			triggerRef: "min-w-0 font-semibold wrap-anywhere",
			triggerArrow: "size-3.5 shrink-0 text-foreground-muted",
			end: "flex shrink-0 items-center gap-xs",
			sha: "shrink-0 rounded-md bg-background-inset px-xs py-3xs typography-monospace-small text-foreground-default no-underline hover:underline",
			meta: "flex flex-wrap items-center justify-between gap-x-sm text-foreground-muted",
			metaSub: "flex flex-wrap items-center gap-sm",
			metaEnd: "flex flex-wrap items-center gap-sm md:mr-1.5",
			workflows: "",
			duration: "inline-flex items-center gap-2xs",
			durationIcon: "size-3.5 shrink-0"
		},
		variants: {
			linked: {
				true: { triggerRow: "no-underline hover:underline" },
				false: {}
			}
		},
		defaultVariants: {
			linked: false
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
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import { formatDuration } from "#lib/format.ts";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";
	import { longSummary, totalDuration } from "#lib/components/repo/pipelines/pipeline.ts";
	import PipelineWorkflows from "#lib/components/repo/pipelines/PipelineWorkflows.svelte";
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
		plain?: boolean;
		actions?: Snippet;
	}

	let { ownerHandle, repoName, pipeline, forkLabels, plain = false, actions }: Props = $props();

	const duration = $derived(totalDuration(pipeline));

	const href = $derived(
		pipeline.workflows.length > 0
			? resolve(
					`/${ownerHandle}/${repoName}/pipelines/${pipeline.id}/workflow/${pipeline.workflows[0].name}` as "/"
				)
			: undefined
	);
	const commitHref = $derived(
		resolve(`/${ownerHandle}/${repoName}/commit/${pipeline.sha}` as "/")
	);

	const classes = $derived(pipelineCardContent({ linked: href !== undefined }));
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
		<ArrowLeft class={classes.triggerArrow()} aria-hidden="true" />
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
					{fork ? `${fork}:${sourceLabel}` : sourceLabel}
				</span>
			</Pending>
		{:else}
			<span class={classes.triggerRef()}>{pipeline.trigger.sourceLabel}</span>
		{/if}
	{:else}
		<CirclePlay class={classes.triggerIcon()} aria-hidden="true" />
		<span class={classes.triggerVerb()}>
			Manual dispatch{#if pipeline.trigger.targetRef}&nbsp;on{/if}
		</span>
		{#if pipeline.trigger.targetRef}
			<span class={classes.triggerRef()}>{pipeline.trigger.targetRef}</span>
		{/if}
	{/if}
{/snippet}

<div class={classes.header()}>
	<div class={classes.trigger()}>
		{#if href}
			<a {href} class={classes.triggerRow()}>
				{@render triggerLabel()}
			</a>
		{:else}
			<span class={classes.triggerRow()}>
				{@render triggerLabel()}
			</span>
		{/if}

		{@render actions?.()}
	</div>

	<div class={classes.end()}>
		{#if pipeline.sha}
			<a href={commitHref} class={classes.sha()}>
				{pipeline.sha.slice(0, 8)}
			</a>
		{/if}
		{#if pipeline.trigger.kind === "pull_request" && pipeline.trigger.pullPath}
			<Button
				href={resolve(pipeline.trigger.pullPath as "/")}
				icon={GitPullRequest}
				size="small"
				variant="ghost">Open PR</Button
			>
		{/if}
	</div>
</div>

<div class={classes.meta()}>
	<span class={classes.metaSub()}>
		<span class={classes.workflows()} title={longSummary(pipeline) || undefined}>
			<PipelineWorkflows {ownerHandle} {repoName} {pipeline} {plain} />
		</span>
	</span>

	<span class={classes.metaEnd()}>
		{#if duration > 0}
			<span class={classes.duration()}>
				<Clock class={classes.durationIcon()} aria-hidden="true" />
				{formatDuration(duration)}
			</span>
		{/if}

		<TimeAgo value={pipeline.createdAt} />
	</span>
</div>
