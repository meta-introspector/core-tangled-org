<script lang="ts">
	import Inbox from "$icon/inbox";
	import GitPullRequest from "$icon/git-pull-request";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import TicketCard from "$lib/components/repo/tickets/TicketCard.svelte";
	import type { IssueSummary, PullSummary } from "$lib/components/repo/types";

	interface Props {
		ownerHandle: string;
		repoName: string;
		tickets: (IssueSummary | PullSummary)[];
		isPull?: boolean;
	}

	let { ownerHandle, repoName, tickets, isPull = false }: Props = $props();
</script>

{#if tickets.length === 0}
	<EmptyState
		message={isPull ? "No PRs yet." : "No issues yet."}
		icon={isPull ? GitPullRequest : Inbox}
		shadow
		background
	/>
{:else}
	<div class="flex flex-col gap-2">
		{#each tickets as ticket (ticket.rkey)}
			<TicketCard {ownerHandle} {repoName} {ticket} {isPull} />
		{/each}
	</div>
{/if}
