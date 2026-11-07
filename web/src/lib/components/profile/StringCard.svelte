<script lang="ts">
	import Card, { type CardVariants } from "#lib/components/ui/Card.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import StringCardContent from "#lib/components/profile/StringCardContent.svelte";
	import type { StringCardData } from "#lib/components/profile/types.ts";

	let {
		entry,
		layout = "card",
		rounded = true,
		border = true,
		background = true
	}: {
		entry: StringCardData;
		layout?: "card" | "row";
		rounded?: CardVariants["rounded"];
		border?: CardVariants["border"];
		background?: CardVariants["background"];
	} = $props();
</script>

<Card {rounded} {border} {background} class={clickableRow()} {@attach rowLink}>
	<StringCardContent {entry} {layout} />
</Card>
