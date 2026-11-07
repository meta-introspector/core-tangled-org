<script lang="ts">
	import { resolve } from "$app/paths";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import TicketInfoBar from "#lib/components/repo/tickets/TicketInfoBar.svelte";
	import type { IssueSummary, PullSummary } from "#lib/components/repo/types.ts";
	import MessageSquare from "$icon/message-square";
	import { formatCount, plural } from "#lib/format.ts";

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
	<RowLink {href} class="wrap-anywhere">
		{#if ticket.title.trim()}
			<span>{ticket.title}</span>
		{:else}
			<span class="text-foreground-subtle italic">No title supplied</span>
		{/if}
		<span class="text-foreground-muted">#{ticket.rkey}</span>
	</RowLink>
</div>

<TicketInfoBar
	{isPull}
	state={ticket.state}
	authorHandle={ticket.authorHandle}
	authorDid={ticket.authorDid}
	createdAt={ticket.createdAt}
	labels={ticket.labels}
	compact
>
	{#snippet extraInfo()}
		<span
			data-testid="commentCount"
			data-count={ticket.commentCount}
			class="flex shrink-0 items-center gap-2xs whitespace-nowrap text-foreground-muted"
		>
			<MessageSquare class="size-3.5 sm:hidden" aria-hidden="true" />
			{formatCount(ticket.commentCount)}<span class="max-sm:sr-only"
				>{` ${plural(ticket.commentCount, "comment", "comments")}`}</span
			>
		</span>
	{/snippet}
</TicketInfoBar>
