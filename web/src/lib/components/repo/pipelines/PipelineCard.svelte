<script lang="ts">
	import Card, { type CardVariants } from "#lib/components/ui/Card.svelte";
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
</script>

<Card
	{rounded}
	{border}
	{background}
	padding="small"
	class="px-md md:flex md:flex-row md:items-center md:justify-between"
>
	<PipelineCardContent {ownerHandle} {repoName} {pipeline} {forkLabels} />
</Card>
