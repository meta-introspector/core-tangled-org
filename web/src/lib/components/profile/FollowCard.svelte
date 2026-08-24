<script lang="ts">
	import Card, { type CardVariants } from "$lib/components/ui/Card.svelte";
	import FollowCardContent from "./FollowCardContent.svelte";
	import type { FollowChange, PersonData } from "./types";

	let {
		person,
		border = false,
		shadow = false,
		background = false,
		onFollow
	}: {
		person: PersonData;
		onFollow?: (change: FollowChange) => void;
		border?: CardVariants["border"];
		shadow?: CardVariants["shadow"];
		background?: CardVariants["background"];
	} = $props();
</script>

<Card {border} {shadow} {background} padding={border || background ? "regular" : "none"}>
	<FollowCardContent {person} {onFollow} />
</Card>
