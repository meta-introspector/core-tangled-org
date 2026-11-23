<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const pipelineTrigger = tv({
		slots: {
			row: "flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-2xs text-foreground-default",
			icon: "size-3.5 shrink-0 text-foreground-muted",
			verb: "text-foreground-muted",
			ref: "min-w-0 font-semibold wrap-anywhere",
			arrow: "size-3.5 shrink-0 text-foreground-muted"
		},
		variants: {
			linked: {
				true: { row: "no-underline hover:underline" },
				false: {}
			}
		},
		defaultVariants: {
			linked: false
		}
	});
</script>

<script lang="ts">
	import { resolve } from "$app/paths";
	import ArrowLeft from "$icon/arrow-left";
	import CirclePlay from "$icon/circle-play";
	import GitCommitHorizontal from "$icon/git-commit-horizontal";
	import GitPullRequest from "$icon/git-pull-request";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import bonesLoadingprimitivesShortText from "#lib/bones/bones-loadingprimitives--short-text.bones.json";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pipeline: PipelineSummary;
		/** fork repo did -> `owner/name`, streams in behind the list */
		forkLabels?: Record<string, string> | Promise<Record<string, string>>;
	}

	let { ownerHandle, repoName, pipeline, forkLabels }: Props = $props();

	const href = $derived(
		pipeline.workflows.length > 0
			? resolve(
					`/${ownerHandle}/${repoName}/pipelines/${pipeline.id}/workflow/${pipeline.workflows[0].name}` as "/"
				)
			: undefined
	);

	const classes = $derived(pipelineTrigger({ linked: href !== undefined }));
</script>

{#snippet label()}
	{#if pipeline.trigger.kind === "push"}
		<GitCommitHorizontal class={classes.icon()} aria-hidden="true" />
		<span class={classes.verb()}>Push to</span>
		<span class={classes.ref()}>{pipeline.trigger.targetRef}</span>
	{:else if pipeline.trigger.kind === "pull_request"}
		<GitPullRequest class={classes.icon()} aria-hidden="true" />
		<span class={classes.verb()}>Pull request</span>
		<span class={classes.ref()}>{pipeline.trigger.targetRef}</span>
		<ArrowLeft class={classes.arrow()} aria-hidden="true" />
		{#if pipeline.trigger.sourceRepo && forkLabels}
			{@const sourceRepo = pipeline.trigger.sourceRepo}
			{@const sourceLabel = pipeline.trigger.sourceLabel}
			<Pending>
				{#snippet skeleton()}
					<Bones capture={bonesLoadingprimitivesShortText} class="w-28" />
				{/snippet}
				{#snippet failed()}
					<span class={classes.ref()}>{sourceLabel}</span>
				{/snippet}
				{@const fork = (await forkLabels)[sourceRepo]}
				<span class={classes.ref()}>
					{fork ? `${fork}:${sourceLabel}` : sourceLabel}
				</span>
			</Pending>
		{:else}
			<span class={classes.ref()}>{pipeline.trigger.sourceLabel}</span>
		{/if}
	{:else}
		<CirclePlay class={classes.icon()} aria-hidden="true" />
		<span class={classes.verb()}>
			Manual dispatch{#if pipeline.trigger.targetRef}&nbsp;on{/if}
		</span>
		{#if pipeline.trigger.targetRef}
			<span class={classes.ref()}>{pipeline.trigger.targetRef}</span>
		{/if}
	{/if}
{/snippet}

{#if href}
	<a {href} class={classes.row()}>
		{@render label()}
	</a>
{:else}
	<span class={classes.row()}>
		{@render label()}
	</span>
{/if}
