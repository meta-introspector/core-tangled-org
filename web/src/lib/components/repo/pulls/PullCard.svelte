<script lang="ts">
	import Card, { type CardVariants } from "$lib/components/ui/Card.svelte";
	import PullCardContent from "./PullCardContent.svelte";
	import type { PullSummary } from "$lib/components/repo/types";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pull: PullSummary;
		border?: CardVariants["border"];
		shadow?: CardVariants["shadow"];
		background?: CardVariants["background"];
	}

	let {
		ownerHandle,
		repoName,
		pull,
		border = true,
		shadow = false,
		background = true
	}: Props = $props();
</script>

<Card {border} {shadow} {background} padding="small">
	<PullCardContent {ownerHandle} {repoName} {pull} />
</Card>
