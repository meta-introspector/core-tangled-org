<script lang="ts">
	import Card, { type CardVariants } from "$lib/components/ui/Card.svelte";
	import PipelineCardContent from "./PipelineCardContent.svelte";
	import type { PipelineSummary } from "$lib/components/repo/types";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pipeline: PipelineSummary;
		border?: CardVariants["border"];
		shadow?: CardVariants["shadow"];
		background?: CardVariants["background"];
		/** fork repo did -> `owner/name`, streams in behind the list */
		forkLabels?: Promise<Record<string, string>>;
	}

	let {
		ownerHandle,
		repoName,
		pipeline,
		border = false,
		shadow = false,
		background = false,
		forkLabels
	}: Props = $props();
</script>

<Card
	{border}
	{shadow}
	{background}
	padding="none"
	class="rounded-none pt-5.5 pr-4 pb-4 pl-2 md:flex md:flex-row md:items-center md:justify-between"
>
	<PipelineCardContent {ownerHandle} {repoName} {pipeline} {forkLabels} />
</Card>
