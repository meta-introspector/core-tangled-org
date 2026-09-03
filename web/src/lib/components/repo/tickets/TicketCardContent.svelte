<script lang="ts">
	import { resolve } from "$app/paths";
	import type { ResolvedPathname } from "$app/types";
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
			? (`${resolve(`/${ownerHandle}/${repoName}/pulls` as "/")}/${ticket.uri}/latest` as ResolvedPathname)
			: (`${resolve(`/${ownerHandle}/${repoName}/issues` as "/")}/${ticket.uri}` as ResolvedPathname)
	);
</script>

<div class="pb-2">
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
		<a {href} class="text-foreground-muted no-underline hover:underline">
			{formatCount(ticket.commentCount)}
			{ticket.commentCount === 1 ? "comment" : "comments"}
		</a>
	{/snippet}
</TicketInfoBar>
