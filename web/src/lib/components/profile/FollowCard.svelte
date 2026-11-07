<script lang="ts">
	import Card, { type CardVariants } from "#lib/components/ui/Card.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import FollowCardContent from "#lib/components/profile/FollowCardContent.svelte";
	import type { FollowChange, PersonData } from "#lib/components/profile/types.ts";

	let {
		person,
		rounded = true,
		border = false,
		background = false,
		followButton = true,
		onFollow
	}: {
		person: PersonData;
		onFollow?: (change: FollowChange) => void;
		rounded?: CardVariants["rounded"];
		border?: CardVariants["border"];
		background?: CardVariants["background"];
		followButton?: boolean;
	} = $props();
</script>

<!-- the content picks its layout from the card's width so it still fits when the card is half the page.
     a click anywhere on it opens the profile through the handle link -->
<Card
	{rounded}
	{border}
	{background}
	padding={border || background ? "regular" : "none"}
	class={clickableRow({ class: "@container" })}
	{@attach rowLink}
>
	<FollowCardContent {person} {followButton} {onFollow} />
</Card>
