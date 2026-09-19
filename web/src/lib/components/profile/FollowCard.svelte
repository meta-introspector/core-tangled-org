<script lang="ts">
	import Card, { type CardVariants } from "$lib/components/ui/Card.svelte";
	import FollowCardContent from "$lib/components/profile/FollowCardContent.svelte";
	import type { FollowChange, PersonData } from "$lib/components/profile/types";

	let {
		person,
		border = false,
		background = false,
		followButton = true,
		onFollow
	}: {
		person: PersonData;
		onFollow?: (change: FollowChange) => void;
		border?: CardVariants["border"];
		background?: CardVariants["background"];
		followButton?: boolean;
	} = $props();
</script>

<Card {border} {background} padding={border || background ? "regular" : "none"}>
	<FollowCardContent {person} {followButton} {onFollow} />
</Card>
