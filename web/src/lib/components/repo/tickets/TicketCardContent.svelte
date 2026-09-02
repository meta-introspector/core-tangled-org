<script lang="ts">
	import { resolve } from "$app/paths";
	import type { ResolvedPathname } from "$app/types";
	import User from "$lib/components/ui/User.svelte";
	import ProfilePopover from "$lib/components/profile/ProfilePopover.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import TicketStatePill from "$lib/components/repo/tickets/TicketStatePill.svelte";
	import type { IssueSummary, PullSummary } from "$lib/components/repo/types";
	import Separator from "$lib/components/ui/Separator.svelte";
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

<div class="flex flex-wrap items-center gap-x-1 gap-y-1.5 text-foreground-muted">
	<TicketStatePill {isPull} state={ticket.state} />

	<span class="ml-1 flex items-center gap-1">
		<ProfilePopover did={ticket.authorDid}>
			<User handle={ticket.authorHandle} did={ticket.authorDid} link />
		</ProfilePopover>
	</span>

	<Separator variant="dot" />

	<TimeAgo value={ticket.createdAt} />

	<Separator variant="dot" />

	<a {href} class="text-foreground-muted no-underline hover:underline">
		{formatCount(ticket.commentCount)}
		{ticket.commentCount === 1 ? "comment" : "comments"}
	</a>
</div>
