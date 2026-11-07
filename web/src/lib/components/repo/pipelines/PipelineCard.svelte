<script lang="ts">
	import Card, { type CardVariants } from "#lib/components/ui/Card.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import PipelineCardContent from "#lib/components/repo/pipelines/PipelineCardContent.svelte";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pipeline: PipelineSummary;
		rounded?: CardVariants["rounded"];
		border?: CardVariants["border"];
		background?: CardVariants["background"];
		/** fork repo did -> `owner/name`, streams in behind the list */
		forkLabels?: Record<string, string> | Promise<Record<string, string>>;
	}

	let {
		ownerHandle,
		repoName,
		pipeline,
		rounded = true,
		border = true,
		background = true,
		forkLabels
	}: Props = $props();

	// a pipeline with no workflow yet has nowhere to go, so its row isn't clickable
	const clickable = $derived(pipeline.workflows.length > 0);
	const layout = "px-md md:flex md:flex-row md:items-center md:justify-between";
</script>

<Card
	{rounded}
	{border}
	{background}
	padding="small"
	class={clickable ? clickableRow({ class: layout }) : layout}
	{@attach clickable ? rowLink : undefined}
>
	<PipelineCardContent {ownerHandle} {repoName} {pipeline} {forkLabels} />
</Card>
