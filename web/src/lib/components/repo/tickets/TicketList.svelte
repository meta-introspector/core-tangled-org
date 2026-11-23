<script lang="ts">
	import Inbox from "$icon/inbox";
	import GitPullRequest from "$icon/git-pull-request";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import { listRows } from "#lib/components/ui/ListPanel.svelte";
	import TicketCard from "#lib/components/repo/tickets/TicketCard.svelte";
	import type { IssueSummary, PipelineSummary, PullSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		tickets: (IssueSummary | PullSummary)[];
		isPull?: boolean;
		/** true if a search filters the list */
		filtered?: boolean;
		pipelines?: Record<string, PipelineSummary>;
	}

	let {
		ownerHandle,
		repoName,
		tickets,
		isPull = false,
		filtered = false,
		pipelines
	}: Props = $props();

	const emptyMessage = $derived(
		filtered
			? `No ${isPull ? "PRs" : "issues"} match this search.`
			: isPull
				? "No PRs yet."
				: "No issues yet."
	);
</script>

{#if tickets.length === 0}
	<EmptyState message={emptyMessage} icon={isPull ? GitPullRequest : Inbox} border={false} />
{:else}
	<div class={listRows}>
		{#each tickets as ticket (ticket.rkey)}
			<TicketCard
				{ownerHandle}
				{repoName}
				{ticket}
				{isPull}
				pipeline={pipelines?.[ticket.rkey]}
				rounded={false}
				border={false}
				background={false}
			/>
		{/each}
	</div>
{/if}
