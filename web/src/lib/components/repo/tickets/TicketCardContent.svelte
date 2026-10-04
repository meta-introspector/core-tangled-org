<script lang="ts">
	import { resolve } from "$app/paths";
	import TicketInfoBar from "$lib/components/repo/tickets/TicketInfoBar.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import type { IssueSummary, PullSummary } from "$lib/components/repo/types";
	import { formatCount } from "$lib/format";

	interface Props {
		ownerHandle: string;
		repoName: string;
		ticket: IssueSummary | PullSummary;
		isPull?: boolean;
	}

	let { ownerHandle, repoName, ticket, isPull = false }: Props = $props();

	const href = $derived(
		isPull
			? resolve(`/${ownerHandle}/${repoName}/pulls/${ticket.rkey}/latest` as "/")
			: resolve(`/${ownerHandle}/${repoName}/issues/${ticket.rkey}` as "/")
	);
</script>

<div class="pb-xs">
	<a {href} class="text-foreground-default hover:underline">
		<span>{ticket.title}</span>
		<span class="text-foreground-muted">#{ticket.rkey}</span>
	</a>
</div>

<TicketInfoBar
	{isPull}
	state={ticket.state}
	authorHandle={ticket.authorHandle}
	authorDid={ticket.authorDid}
	createdAt={ticket.createdAt}
>
	{#snippet extraInfo()}
		<Separator variant="dot" />
		<span class="text-foreground-muted">
			{formatCount(ticket.commentCount)}
			{ticket.commentCount === 1 ? "comment" : "comments"}
		</span>
	{/snippet}
</TicketInfoBar>
