<script lang="ts">
	import { invalidateAll } from "$app/navigation";
	import Layers2 from "$icon/layers-2";
	import Server from "$icon/server";
	import TriangleAlert from "$icon/triangle-alert";
	import RotateCcw from "$icon/rotate-ccw";
	import Button from "#lib/components/ui/Button.svelte";
	import { pipelineEmptyState } from "#lib/components/repo/pipelines/PipelineEmptyState.svelte";
	import type { SpindleIssue } from "#lib/components/repo/pipelines/pipeline.ts";

	interface Props {
		issue: SpindleIssue;
	}

	let { issue }: Props = $props();

	const classes = pipelineEmptyState();

	const content = $derived(
		{
			unindexed: {
				icon: Layers2,
				heading: "No pipelines have run yet.",
				body: `${issue.spindle} picks up this repository on its first push or pull request.`
			},
			unreachable: {
				icon: Server,
				heading: `Couldn't reach ${issue.spindle}.`,
				body: "Pipelines will show up here once the spindle is back online."
			},
			failed: {
				icon: TriangleAlert,
				heading: `${issue.spindle} couldn't list this repository's pipelines.`,
				body: "The spindle answered with an error. Try again in a moment."
			}
		}[issue.kind]
	);
	const Icon = $derived(content.icon);
	let retrying = $state(false);

	const retry = async () => {
		retrying = true;
		await invalidateAll().finally(() => (retrying = false));
	};
</script>

<div class={classes.root()}>
	<Icon class={classes.icon()} aria-hidden="true" />

	<div class={classes.intro()}>
		<p class={classes.heading()}>{content.heading}</p>
		<p class={classes.body()}>{content.body}</p>
	</div>

	{#if issue.kind !== "unindexed"}
		<Button size="small" icon={RotateCcw} loading={retrying} onclick={retry}>Try again</Button>
	{/if}
</div>
