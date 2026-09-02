<script lang="ts">
	import Card, { type CardVariants } from "$lib/components/ui/Card.svelte";
	import StringCardContent from "$lib/components/profile/StringCardContent.svelte";
	import type { StringCardData } from "$lib/components/profile/types";

	let {
		entry,
		border = true,
		shadow = false,
		background = true
	}: {
		entry: StringCardData;
		border?: CardVariants["border"];
		shadow?: CardVariants["shadow"];
		background?: CardVariants["background"];
	} = $props();
</script>

<Card {border} {shadow} {background}>
	<StringCardContent {entry} />
</Card>
