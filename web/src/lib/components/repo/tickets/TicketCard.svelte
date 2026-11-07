<script lang="ts">
	import Card, { type CardVariants } from "#lib/components/ui/Card.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import TicketCardContent from "#lib/components/repo/tickets/TicketCardContent.svelte";
	import ModerationNotice from "#lib/components/moderation/ModerationNotice.svelte";
	import { createAuthorGate } from "#lib/components/moderation/gate.svelte.ts";
	import type { IssueSummary, PullSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		ticket: IssueSummary | PullSummary;
		isPull?: boolean;
		rounded?: CardVariants["rounded"];
		border?: CardVariants["border"];
		background?: CardVariants["background"];
	}

	let {
		ownerHandle,
		repoName,
		ticket,
		isPull = false,
		rounded = true,
		border = true,
		background = true
	}: Props = $props();

	const gate = createAuthorGate(
		() => ticket.moderation,
		() => ticket.authorDid,
		() => ticket.uri
	);
</script>

<!-- the title is the row's one link; a click on the rest of the row follows it -->
<Card
	data-testid="ticketRow"
	data-rkey={ticket.rkey}
	{rounded}
	{border}
	{background}
	class={gate.masked ? "@container" : clickableRow({ class: "@container" })}
	{@attach gate.masked ? undefined : rowLink}
>
	{#if gate.masked}
		<ModerationNotice {gate} size="regular" />
	{:else}
		<TicketCardContent {ownerHandle} {repoName} {ticket} {isPull} />
	{/if}
</Card>
