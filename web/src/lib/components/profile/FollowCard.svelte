<script lang="ts">
	import Card, { type CardVariants } from "$lib/components/ui/Card.svelte";
	import FollowCardContent from "./FollowCardContent.svelte";
	import type { FollowChange, PersonData } from "./types";

	let {
		person,
		border = false,
		shadow = false,
		background = false,
		followButton = true,
		onFollow
	}: {
		person: PersonData;
		onFollow?: (change: FollowChange) => void;
		border?: CardVariants["border"];
		shadow?: CardVariants["shadow"];
		background?: CardVariants["background"];
		followButton?: boolean;
	} = $props();
</script>

<Card {border} {shadow} {background} padding={border || background ? "regular" : "none"}>
	<FollowCardContent {person} {followButton} {onFollow} />
</Card>
